//! Repository inspection helpers for `baseball-tools check` (#214).
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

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
