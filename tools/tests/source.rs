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
    // A bare binary outside an evidence directory has no sibling source.txt, so
    // frame-check cannot trace its captures to a commit.
    let run = scratch.path().join("run");
    fs::create_dir(&run).unwrap();
    chosen.record(&run).unwrap();
    assert_eq!(source::built_from(&run.join("frame.png")), None);
}

/// `open.sh` hands the retained game its collection and a fresh save, or the save the
/// caller names, with the caller's arguments after them.
#[test]
fn the_opener_launches_the_retained_game_on_a_fresh_save() {
    let scratch = tempfile::tempdir().unwrap();
    let evidence = scratch.path().join("evidence");
    fs::create_dir(&evidence).unwrap();
    let game = evidence.join("baseball-highlights-unfolded");
    fs::write(&game, b"#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&game, fs::Permissions::from_mode(0o755)).unwrap();
    let assets = scratch.path().join("owner's assets");
    source::write_opener(&evidence, &assets).unwrap();
    let open = |args: &[&str]| {
        let output = std::process::Command::new(evidence.join("open.sh"))
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    let fresh = open(&["--seed", "2"]);
    let lines: Vec<&str> = fresh.lines().collect();
    let save = lines[0].strip_prefix("Save ").unwrap();
    assert!(
        save.starts_with(evidence.join("open.").to_str().unwrap()),
        "{save}"
    );
    assert!(save.ends_with("/game.json"), "{save}");
    assert!(std::path::Path::new(save).parent().unwrap().is_dir());
    assert_eq!(
        lines[1..],
        [
            "--assets",
            assets.to_str().unwrap(),
            "--save",
            save,
            "--seed",
            "2"
        ]
    );

    let named = open(&["--save", "/somewhere/game.json"]);
    assert_eq!(
        named.lines().collect::<Vec<_>>(),
        [
            "--assets",
            assets.to_str().unwrap(),
            "--save",
            "/somewhere/game.json"
        ]
    );
}

#[test]
fn retained_executables_share_an_inode_and_survive_source_replacement() {
    use std::os::unix::fs::MetadataExt;

    let scratch = tempfile::tempdir().unwrap();
    let built = scratch.path().join("cargo-output");
    let original_bytes = b"#!/bin/sh\necho original\n";
    fs::write(&built, original_bytes).unwrap();
    fs::set_permissions(&built, fs::Permissions::from_mode(0o755)).unwrap();

    let run1 = scratch.path().join("run-1");
    let run2 = scratch.path().join("run-2");
    fs::create_dir(&run1).unwrap();
    fs::create_dir(&run2).unwrap();

    let exe = Executable {
        path: built.clone(),
        origin: format!("commit {COMMIT}"),
    };
    let kept1 = exe.retain(&run1).unwrap();
    let kept2 = exe.retain(&run2).unwrap();

    let meta1 = fs::metadata(&kept1.path).unwrap();
    let meta2 = fs::metadata(&kept2.path).unwrap();
    assert_eq!(
        meta1.ino(),
        meta2.ino(),
        "identical binaries share one inode"
    );
    assert_eq!(meta1.permissions().mode() & 0o777, 0o755);

    // Overwriting Cargo's output in place must not alter retained runs.
    fs::write(&built, b"#!/bin/sh\necho rebuilt\n").unwrap();
    assert_eq!(fs::read(&kept1.path).unwrap(), original_bytes);
    assert_eq!(fs::read(&kept2.path).unwrap(), original_bytes);
}

/// Linked worktrees have no `local/`, so Game 1 native smoke routes that launch the
/// ordinary game must resolve the owner-local collection through
/// `source::game_collection` or `source::collection` rather than forwarding raw `None`.
#[test]
fn native_smoke_routes_resolve_assets_for_linked_worktrees() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tools crate sits inside repo root");
    for relative in [
        "tools/src/camera.rs",
        "tools/src/capture.rs",
        "tools/src/game_one.rs",
        "tools/src/pinch_hit.rs",
        "tools/src/runner_targets.rs",
    ] {
        let content = fs::read_to_string(root.join(relative)).unwrap();
        assert!(
            content.contains("game_collection(") || content.contains("collection("),
            "{relative} launches the game without resolving linked-worktree assets via source::game_collection or source::collection"
        );
    }
}

#[test]
fn a_mismatched_cache_entry_is_refused_before_it_can_be_retained() {
    // SHA-256 for the three bytes `abc`.
    const SELECTED: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("cargo-output");
    fs::write(&source, b"abc").unwrap();
    let cache = scratch.path().join(".baseball-retained-executables");
    fs::create_dir(&cache).unwrap();
    let cached = cache.join(SELECTED);
    fs::write(&cached, b"unexpected bytes").unwrap();
    let prior = scratch.path().join("prior-evidence");
    fs::hard_link(&cached, &prior).unwrap();
    let evidence = scratch.path().join("run");
    fs::create_dir(&evidence).unwrap();
    let executable = Executable {
        path: source,
        origin: format!("commit {COMMIT}"),
    };

    let error = executable
        .retain(&evidence)
        .expect_err("bad cache hit was accepted");

    assert!(format!("{error:#}").contains("digest does not match"));
    assert_eq!(fs::read(&cached).unwrap(), b"unexpected bytes");
    assert_eq!(fs::read(&prior).unwrap(), b"unexpected bytes");
    assert!(fs::read_dir(&evidence).unwrap().next().is_none());
}

#[test]
fn concurrent_retentions_share_one_verified_executable() {
    use std::{os::unix::fs::MetadataExt, sync::Barrier, thread};

    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("cargo-output");
    let bytes = vec![b'a'; 128 * 1024];
    fs::write(&source, &bytes).unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
    let executable = Executable {
        path: source,
        origin: format!("commit {COMMIT}"),
    };
    let ready = Barrier::new(4);
    let retained = thread::scope(|scope| {
        let writers: Vec<_> = (0..4)
            .map(|writer| {
                let evidence = scratch.path().join(format!("run-{writer}"));
                fs::create_dir(&evidence).unwrap();
                let (ready, executable) = (&ready, &executable);
                scope.spawn(move || {
                    ready.wait();
                    executable.retain(&evidence).unwrap().path
                })
            })
            .collect();
        writers
            .into_iter()
            .map(|writer| writer.join().unwrap())
            .collect::<Vec<_>>()
    });
    let inode = fs::metadata(&retained[0]).unwrap().ino();
    for path in retained {
        let metadata = fs::metadata(&path).unwrap();
        assert_eq!(metadata.ino(), inode);
        assert_eq!(metadata.permissions().mode() & 0o777, 0o755);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let cache = scratch.path().join(".baseball-retained-executables");
    assert_eq!(fs::read_dir(cache).unwrap().count(), 1);
}
