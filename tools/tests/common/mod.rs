//! What the frame-check tests share: evidence directories traced to a commit and
//! `baseball-tools frame-check` itself.
// Each test crate uses only some of these.
#![allow(dead_code)]
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// The commit a synthetic evidence directory was built from.
pub const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// Create the evidence directory `root`, with `source` as its `source.txt` line when
/// given, and return it.
pub fn traced(source: Option<&str>, root: &Path) -> PathBuf {
    fs::create_dir_all(root).unwrap();
    if let Some(text) = source {
        fs::write(root.join("source.txt"), format!("{text}\n")).unwrap();
    }
    root.to_owned()
}

/// A fresh evidence directory built from [`COMMIT`].
pub fn built() -> tempfile::TempDir {
    let scratch = tempfile::tempdir().unwrap();
    traced(Some(&format!("commit {COMMIT}")), scratch.path());
    scratch
}

/// Save `image` as `name` in the evidence directory `root` and return its path.
pub fn save(root: &Path, name: &str, image: &image::RgbImage) -> String {
    let path = root.join(name);
    image.save(&path).unwrap();
    path.display().to_string()
}

/// Run `baseball-tools frame-check` with `args`: its exit status, output and errors.
pub fn grade(args: &[&str]) -> (i32, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("frame-check")
        .args(args)
        .output()
        .unwrap();
    (
        status.code().unwrap(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}
