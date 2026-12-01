//! `scripts/no-python`, which `scripts/check` runs first, refuses a repository that
//! tracks Python by name in any case or by a python shebang, and names each file.
//! The names and shebangs are built here at run time, so nothing in this checkout is
//! Python.
use std::{fs, path::Path, process::Command};

fn guard(repository: &Path) -> (bool, String) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/no-python");
    let output = Command::new(script)
        .current_dir(repository)
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn repository(files: &[(&str, String)]) -> tempfile::TempDir {
    let scratch = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .args(args)
            .current_dir(scratch.path())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    for (name, contents) in files {
        fs::write(scratch.path().join(name), contents).unwrap();
    }
    git(&["add", "--all"]);
    scratch
}

#[test]
fn a_repository_without_python_passes() {
    let clean = repository(&[("tool", "#!/bin/sh\nexit 0\n".into())]);
    assert_eq!(guard(clean.path()), (true, String::new()));
}

#[test]
fn every_tracked_python_file_is_named() {
    let py = ["p", "y"].concat();
    let shebang = format!("#!/usr/bin/env {py}thon3\nprint(1)\n");
    let named = [
        format!("A.{}", py.to_uppercase()),
        format!("stubs.{py}i"),
        "extensionless".to_owned(),
        "tool.v2".to_owned(),
    ];
    let files = [
        (named[0].as_str(), String::new()),
        (named[1].as_str(), String::new()),
        (named[2].as_str(), shebang.clone()),
        (named[3].as_str(), shebang),
        ("plain.txt", "#!/bin/sh\n".into()),
    ];
    let tracked = repository(&files);

    let (passed, refusal) = guard(tracked.path());

    assert!(!passed, "{refusal}");
    for name in &named {
        assert!(
            refusal.lines().any(|line| line == name),
            "{name}: {refusal}"
        );
    }
    assert!(!refusal.contains("plain.txt"), "{refusal}");
}
