//! A run that reuses an earlier run's retained executable names it in `source.txt` as
//! `scripts/native_game_one.py --replay-from` did, and the grader traces that wording
//! back to the commit that built the executable.
//! That Python file is readable at commit `ca9a65f`.
use baseball_tools::source::{self, Executable};
use std::{fs, os::unix::fs::PermissionsExt};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn a_retained_executable_traces_to_the_commit_that_built_it() {
    let scratch = tempfile::tempdir().unwrap();
    let built = scratch.path().join("cargo-output");
    fs::write(&built, b"#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&built, fs::Permissions::from_mode(0o755)).unwrap();
    let earlier = scratch.path().join("earlier");
    fs::create_dir(&earlier).unwrap();
    let fresh = Executable {
        path: built.clone(),
        origin: format!("commit {COMMIT}"),
    };
    fresh.record(&earlier).unwrap();
    let kept = fresh.retain(&earlier).unwrap();
    assert_eq!(kept.path, earlier.join("baseball-highlights-unfolded"));

    let reused = Executable::select(None, Some(&earlier)).unwrap();
    let later = scratch.path().join("later");
    fs::create_dir_all(later.join("1080x720")).unwrap();
    reused.record(&later).unwrap();
    let launched = reused.retain(&later).unwrap();

    assert_eq!(
        fs::read_to_string(later.join("source.txt")).unwrap(),
        format!(
            "executable retained in {}\n",
            earlier.canonicalize().unwrap().display()
        )
    );
    assert_eq!(launched.path, later.join("baseball-highlights-unfolded"));
    assert_eq!(fs::read(&launched.path).unwrap(), fs::read(&built).unwrap());
    assert_eq!(
        fs::metadata(&launched.path).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(
        source::built_from(&later.join("1080x720/order.png")).as_deref(),
        Some(COMMIT)
    );
}

#[test]
fn a_supplied_executable_wins_over_a_retained_one() {
    let scratch = tempfile::tempdir().unwrap();
    let earlier = scratch.path().join("earlier");
    fs::create_dir(&earlier).unwrap();
    fs::write(earlier.join("baseball-highlights-unfolded"), b"retained").unwrap();
    let supplied = scratch.path().join("supplied");
    fs::write(&supplied, b"supplied").unwrap();

    let chosen = Executable::select(Some(&supplied), Some(&earlier)).unwrap();

    assert_eq!(
        chosen.origin,
        format!(
            "supplied executable {}",
            supplied.canonicalize().unwrap().display()
        )
    );
}
