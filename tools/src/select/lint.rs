//! Clippy for `scripts/check --changed-since`: the same lint as `scripts/check` and
//! hosted CI, run when a Rust input changed, so a lint fails before commit rather than
//! in delivery (#322 retrospective).
use anyhow::{Context, Result};
use std::path::Path;
use std::process::Command;

/// The Cargo arguments delivery's hosted Clippy check runs. `scripts/check`, which hosted
/// CI runs, spells them out itself; `tools/tests/check_cli.rs` pins the two together.
pub const CLIPPY_ARGS: &[&str] = &[
    "clippy",
    "--locked",
    "--workspace",
    "--all-targets",
    "--",
    "-D",
    "warnings",
];

/// Whether any changed path is a Rust source or Cargo manifest, which Clippy reads.
pub fn lints_changed(changed: &[String]) -> bool {
    changed.iter().any(|path| {
        path.ends_with(".rs") || path.ends_with("Cargo.toml") || path.ends_with("Cargo.lock")
    })
}

/// The plan line printed when [`lints_changed`] holds.
pub const LINT_PLAN: &str = "Lint: `cargo clippy --locked --workspace --all-targets -- -D warnings` \
     runs after the tests, because Rust inputs changed.\n";

/// Run Clippy in `root`, streaming its output; true when it passes.
pub fn run_clippy(root: &Path) -> Result<bool> {
    println!("\n== cargo {}", CLIPPY_ARGS.join(" "));
    let status = Command::new("cargo")
        .current_dir(root)
        .args(CLIPPY_ARGS)
        .status()
        .context("running cargo clippy")?;
    Ok(status.success())
}
