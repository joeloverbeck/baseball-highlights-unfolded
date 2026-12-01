//! `frame-check --baseline COMMIT`: grade the same captures with the check as built at
//! another commit, so a changed shared check shows which verdicts it changed (#162
//! retro). The baseline harness is built from a temporary worktree into its own
//! target directory, so the checkout and its build are never touched.
use crate::source;
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// A capture's verdict: `None` when the check accepts it, otherwise the first part it
/// failed.
pub type Verdict = Option<String>;

/// The harness whose verdicts are the baseline, and the temporary worktree it was
/// built from, removed on drop.
pub struct Baseline {
    /// The commit, or the supplied harness, as the summary names it.
    pub name: String,
    harness: PathBuf,
    worktree: Option<tempfile::TempDir>,
}

impl Baseline {
    /// Build `baseball-tools` as it was at `commit`.
    pub fn build(commit: &str) -> Result<Self> {
        let commit = git(&["rev-parse", "--verify", &format!("{commit}^{{commit}}")])?;
        let worktree = tempfile::Builder::new()
            .prefix("frame-check-baseline.")
            .tempdir()?;
        let directory = worktree.path().display().to_string();
        git(&[
            "worktree", "add", "--detach", "--quiet", &directory, &commit,
        ])?;
        let mut baseline = Self {
            name: commit[..7].to_owned(),
            harness: PathBuf::new(),
            worktree: Some(worktree),
        };
        eprintln!("Building the frame checks of {}", baseline.name);
        baseline.harness = build(Path::new(&directory))?;
        Ok(baseline)
    }

    /// An already built harness, as the tests supply one.
    pub fn supplied(harness: &Path) -> Self {
        Self {
            name: harness.display().to_string(),
            harness: harness.to_owned(),
            worktree: None,
        }
    }

    /// The baseline's verdicts on every capture matched by `captures` that it grades.
    pub fn verdicts(
        &self,
        check: &str,
        captures: &[String],
        since: Option<&str>,
    ) -> Result<BTreeMap<PathBuf, Verdict>> {
        let mut command = Command::new(&self.harness);
        command.args(["frame-check", check]);
        for pattern in captures {
            command.args(["--accept", pattern]);
        }
        if let Some(since) = since {
            command.args(["--since", since]);
        }
        let output = command
            .stderr(Stdio::inherit())
            .output()
            .with_context(|| format!("Cannot run {}", self.harness.display()))?;
        let text = String::from_utf8(output.stdout)?;
        let summary = format!(" for {check}.");
        ensure!(
            matches!(output.status.code(), Some(0 | 1))
                && text
                    .lines()
                    .last()
                    .is_some_and(|line| line.ends_with(&summary)),
            "The frame checks of {} cannot grade {check}",
            self.name
        );
        Ok(parse(&text))
    }
}

impl Drop for Baseline {
    fn drop(&mut self) {
        if let Some(worktree) = &self.worktree {
            let directory = worktree.path().display().to_string();
            let _ = git(&["worktree", "remove", "--force", &directory]);
        }
    }
}

/// The verdicts in `frame-check`'s lines: `ok       accept PATH` and
/// `WRONG    reject PATH (failed: PART)`, whichever was expected.
fn parse(text: &str) -> BTreeMap<PathBuf, Verdict> {
    text.lines()
        .filter_map(|line| {
            let graded = line
                .strip_prefix("ok       ")
                .or_else(|| line.strip_prefix("WRONG    "))?;
            match graded.split_once(' ')? {
                ("accept", path) => Some((PathBuf::from(path), None)),
                ("reject", rest) => {
                    let (path, part) = rest.strip_suffix(')')?.rsplit_once(" (failed: ")?;
                    Some((PathBuf::from(path), Some(part.to_owned())))
                }
                _ => None,
            }
        })
        .collect()
}

fn git(args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(source::root())
        .output()
        .context("Cannot run git")?;
    ensure!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

/// Build `baseball-tools` in `checkout` into a target directory kept for baselines,
/// so later baselines rebuild only what changed. Diagnostics go to standard error.
fn build(checkout: &Path) -> Result<PathBuf> {
    let manifest = checkout.join("Cargo.toml");
    let mut cargo = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--quiet",
            "--message-format=json-render-diagnostics",
        ])
        .arg("--manifest-path")
        .arg(&manifest)
        .args(["-p", "baseball-tools", "--bin", "baseball-tools"])
        .env(
            "CARGO_TARGET_DIR",
            source::root().join("target/frame-check-baseline"),
        )
        .stdout(Stdio::piped())
        .spawn()
        .context("Cannot run Cargo")?;
    let mut harness = None;
    for line in BufReader::new(cargo.stdout.take().expect("piped")).lines() {
        let message: Value = serde_json::from_str(&line?)?;
        match message["reason"].as_str() {
            Some("compiler-message") => {
                if let Some(rendered) = message["message"]["rendered"].as_str() {
                    eprint!("{rendered}");
                }
            }
            Some("compiler-artifact") if message["target"]["name"] == "baseball-tools" => {
                harness = message["executable"].as_str().map(PathBuf::from);
            }
            _ => {}
        }
    }
    match (cargo.wait()?.success(), harness) {
        (true, Some(harness)) => Ok(harness),
        _ => bail!("Cargo failed to build the baseline's baseball-tools"),
    }
}
