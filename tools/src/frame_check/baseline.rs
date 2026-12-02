//! `frame-check --baseline COMMIT`: grade the same captures with the check as built at
//! another commit, so a changed shared check shows which verdicts it changed (#162
//! retro). The baseline harness is built from an exported archive of `COMMIT` into its
//! own target directory, so the checkout, `.git`, and its build are never touched
//! (#197 retro).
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

/// The harness whose verdicts are the baseline, and the temporary export it was built
/// from, removed on drop.
pub struct Baseline {
    /// The commit, or the supplied harness, as the summary names it.
    pub name: String,
    harness: PathBuf,
    _checkout: Option<tempfile::TempDir>,
}

impl Baseline {
    /// Build `baseball-tools` as it was at `commit`.
    pub fn build(commit: &str) -> Result<Self> {
        let commit = git(&["rev-parse", "--verify", &format!("{commit}^{{commit}}")])?;
        let checkout = tempfile::Builder::new()
            .prefix("frame-check-baseline.")
            .tempdir()?;
        extract(&commit, checkout.path())?;
        let name = commit[..7].to_owned();
        eprintln!("Building the frame checks of {name}");
        let harness = build(checkout.path())?;
        Ok(Self {
            name,
            harness,
            _checkout: Some(checkout),
        })
    }

    /// An already built harness, as the tests supply one.
    pub fn supplied(harness: &Path) -> Self {
        Self {
            name: harness.display().to_string(),
            harness: harness.to_owned(),
            _checkout: None,
        }
    }

    /// The baseline's verdicts on every capture matched by `captures` that it grades.
    pub fn verdicts(
        &self,
        check: &str,
        captures: &[String],
        since: Option<&str>,
    ) -> Result<BTreeMap<PathBuf, Verdict>> {
        // Earlier harnesses always print every verdict and do not accept --verbose.
        // Newer ones advertise it and need it to supply successful accepts.
        let help = Command::new(&self.harness)
            .args(["frame-check", "--help"])
            .output()
            .with_context(|| format!("Cannot run {}", self.harness.display()))?;
        let mut command = Command::new(&self.harness);
        command.args(["frame-check", check]);
        if help.status.success()
            && String::from_utf8_lossy(&help.stdout)
                .lines()
                .any(|line| line.split_whitespace().next() == Some("--verbose"))
        {
            command.arg("--verbose");
        }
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

/// Export `commit` into `directory` via `git archive | tar`, without writing to `.git`.
fn extract(commit: &str, directory: &Path) -> Result<()> {
    let mut archive = Command::new("git")
        .args(["archive", commit])
        .current_dir(source::root())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Cannot run git archive")?;
    let tar_input = archive
        .stdout
        .take()
        .context("git archive stdout was not piped")?;
    let unpack = Command::new("tar")
        .arg("-x")
        .arg("-C")
        .arg(directory)
        .stdin(Stdio::from(tar_input))
        .output()
        .context("Cannot run tar")?;
    let archive = archive.wait_with_output()?;
    ensure!(
        archive.status.success(),
        "git archive {commit} failed: {}",
        String::from_utf8_lossy(&archive.stderr).trim()
    );
    ensure!(
        unpack.status.success(),
        "tar -x failed: {}",
        String::from_utf8_lossy(&unpack.stderr).trim()
    );
    Ok(())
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
