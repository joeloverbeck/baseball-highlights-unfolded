//! Verify that `baseball-tools check-bevy-version` checks Baseball Highlights' real
//! `Cargo.lock` via `unfolded_dev_tools::bevy_version`: one Bevy version and one wgpu
//! version, with `wgpu-hal` from unfolded-tabletop's patch (#352).
use std::{fs, path::Path, process::Command};

/// The version of the lockfile's one package named `name`.
fn version_of(lockfile: &str, name: &str) -> String {
    let entry = format!("[[package]]\nname = \"{name}\"\nversion = \"");
    let mut found = lockfile.match_indices(&entry).map(|(at, _)| {
        let rest = &lockfile[at + entry.len()..];
        rest[..rest.find('"').unwrap()].to_owned()
    });
    let version = found.next().unwrap_or_else(|| panic!("no {name} package"));
    assert_eq!(found.next(), None, "{name} is at more than one version");
    version
}

/// The lockfile with the one package named `name` at `to` instead of `from`.
fn move_package(lockfile: &str, name: &str, from: &str, to: &str) -> String {
    let entry = format!("[[package]]\nname = \"{name}\"\nversion = \"{from}\"");
    assert_eq!(lockfile.matches(&entry).count(), 1, "{name} {from}");
    lockfile.replace(
        &entry,
        &format!("[[package]]\nname = \"{name}\"\nversion = \"{to}\""),
    )
}

#[test]
fn check_bevy_version_holds_the_real_lockfile_and_names_a_package_left_behind() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let lockfile = fs::read_to_string(repo_root.join("Cargo.lock")).unwrap();
    let run = |text: &str| {
        fs::write(scratch.path().join("Cargo.lock"), text).unwrap();
        Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
            .args(["check-bevy-version", "Cargo.lock"])
            .current_dir(scratch.path())
            .output()
            .unwrap()
    };

    let bevy = version_of(&lockfile, "bevy");
    let wgpu = version_of(&lockfile, "wgpu-hal");
    let held = run(&lockfile);
    let stdout = String::from_utf8_lossy(&held.stdout);
    assert!(
        held.status.success(),
        "{}",
        String::from_utf8_lossy(&held.stderr)
    );
    assert!(stdout.contains(&format!("Bevy {bevy} in ")), "{stdout}");
    assert!(
        stdout.contains(&format!("wgpu {wgpu} in "))
            && stdout.contains("with wgpu-hal from github.com/joeloverbeck/unfolded-tabletop"),
        "{stdout}"
    );

    // One package at another patch release of the same Bevy, or of the same wgpu, as a
    // move that missed it leaves behind.
    let release = |version: &str| format!("{}.999", version.rsplit_once('.').unwrap().0);
    for (name, from, problem) in [
        ("bevy_ecs", &bevy, format!("not at bevy's {bevy}")),
        (
            "naga",
            &wgpu,
            "wgpu and naga packages are at 2 versions".to_owned(),
        ),
    ] {
        let left_behind = run(&move_package(&lockfile, name, from, &release(from)));
        let stderr = String::from_utf8_lossy(&left_behind.stderr);
        assert_eq!(left_behind.status.code(), Some(1), "{name}: {stderr}");
        assert!(
            stderr.contains(&problem) && stderr.contains(name),
            "{name}: {stderr}"
        );
    }
}
