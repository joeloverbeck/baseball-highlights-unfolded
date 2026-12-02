//! Git-backed [`Sources`] and repository inspection for `baseball-tools check` (#214).
use super::analyse::Sources;
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Reads current files from the working tree and base files from a Git revision.
pub struct GitSources<'a> {
    pub root: &'a Path,
    pub revision: &'a str,
}

impl<'a> GitSources<'a> {
    pub fn new(root: &'a Path, revision: &'a str) -> Self {
        Self { root, revision }
    }

    fn git(&self) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(self.root);
        command
    }

    fn in_base(&self, path: &str) -> Result<bool> {
        let object = format!("{}:{path}", self.revision);
        Ok(self
            .git()
            .args(["cat-file", "-e", &object])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("running git cat-file")?
            .success())
    }
}

impl Sources for GitSources<'_> {
    fn current(&self, path: &str) -> Result<Option<String>> {
        match std::fs::read_to_string(self.root.join(path)) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("reading {path}")),
        }
    }

    fn base(&self, path: &str) -> Result<Option<String>> {
        if !self.in_base(path)? {
            return Ok(None);
        }
        let object = format!("{}:{path}", self.revision);
        let output = self
            .git()
            .args(["show", &object])
            .output()
            .context("running git show")?;
        if !output.status.success() {
            bail!(
                "git show {object} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(Some(
            String::from_utf8(output.stdout).with_context(|| format!("{object} is not UTF-8"))?,
        ))
    }

    fn present(&self, path: &str) -> Result<bool> {
        match std::fs::symlink_metadata(self.root.join(path)) {
            Ok(metadata) => Ok(!metadata.is_dir()),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(false)
            }
            Err(e) => Err(e).with_context(|| format!("checking whether {path} exists")),
        }
    }

    fn differs(&self, path: &str) -> Result<bool> {
        if !self.in_base(path)? {
            return self.present(path);
        }
        let status = self
            .git()
            .args(["diff", "--quiet", "--no-renames", self.revision, "--", path])
            .status()
            .context("running git diff")?;
        match status.code() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => bail!("git diff {} -- {path} failed", self.revision),
        }
    }
}

/// Resolves the repository root from `cwd` via `git rev-parse --show-toplevel`.
pub fn repo_root(cwd: &Path) -> Result<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .context("running git rev-parse --show-toplevel")?;
    if !output.status.success() {
        bail!(
            "Could not find git repository root from {}: {}",
            cwd.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let path = String::from_utf8(output.stdout)
        .context("git rev-parse output is not UTF-8")?
        .trim()
        .to_string();
    Ok(PathBuf::from(path))
}

/// Verifies `revision` resolves to a commit in `root` and returns its full SHA.
pub fn resolve_commit(root: &Path, revision: &str) -> Result<String> {
    let spec = format!("{revision}^{{commit}}");
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--verify", "--quiet", &spec])
        .output()
        .context("running git rev-parse")?;
    if !output.status.success() {
        bail!("Base revision '{revision}' could not be resolved to a commit.");
    }
    Ok(String::from_utf8(output.stdout)
        .context("commit SHA is not UTF-8")?
        .trim()
        .to_string())
}

/// Returns whether the working tree has staged, unstaged, or untracked changes.
pub fn working_tree_dirty(root: &Path) -> Result<bool> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain", "--untracked-files=normal"])
        .output()
        .context("running git status")?;
    if !output.status.success() {
        bail!(
            "git status failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(!output.stdout.is_empty())
}

/// Lists every repository-relative path that differs from `base_commit` (including
/// deleted files and untracked non-ignored files).
pub fn changed_paths_since(root: &Path, base_commit: &str) -> Result<Vec<String>> {
    let mut paths = BTreeSet::new();

    let diff = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["diff", "--name-only", "--no-renames", "-z", base_commit])
        .output()
        .context("running git diff --name-only")?;
    if !diff.status.success() {
        bail!(
            "git diff {base_commit} failed: {}",
            String::from_utf8_lossy(&diff.stderr).trim()
        );
    }
    for entry in diff.stdout.split(|&b| b == 0) {
        if !entry.is_empty() {
            paths.insert(
                String::from_utf8(entry.to_vec()).context("non-UTF-8 path in git diff output")?,
            );
        }
    }

    let untracked = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "--others", "--exclude-standard", "-z"])
        .output()
        .context("running git ls-files --others")?;
    if !untracked.status.success() {
        bail!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&untracked.stderr).trim()
        );
    }
    for entry in untracked.stdout.split(|&b| b == 0) {
        if !entry.is_empty() {
            paths.insert(
                String::from_utf8(entry.to_vec())
                    .context("non-UTF-8 path in git ls-files output")?,
            );
        }
    }

    Ok(paths.into_iter().collect())
}
