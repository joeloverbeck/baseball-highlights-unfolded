//! `scripts/check-shared-pins`, which `scripts/check` runs before Cargo, fails unless
//! every tracked `Cargo.toml` declaring a dependency or patch on `unfolded-tabletop`
//! uses one full 40-character hex `rev`.
use std::{fs, path::Path, process::Command};

const REV_A: &str = "5e4ca4d3a5d9e50db1b0864123e19d511278a3c0";
const REV_B: &str = "95ea0695bd787d85e90f3049b899f6bc47dae2b4";

fn guard(repository: &Path) -> (bool, String) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/check-shared-pins");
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
        let path = scratch.path().join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }
    git(&["add", "--all"]);
    scratch
}

#[test]
fn matching_pins_across_root_and_subcrate_pass_and_comments_are_ignored() {
    let repo = repository(&[
        (
            "Cargo.toml",
            format!(
                "# unfolded-tabletop = {{ git = \"https://github.com/joeloverbeck/unfolded-tabletop\", rev = \"{REV_B}\" }}\n\
                 unfolded-random = {{ git = \"https://github.com/joeloverbeck/unfolded-tabletop\", rev = \"{REV_A}\" }}\n\
                 wgpu-hal = {{ git = \"https://github.com/joeloverbeck/unfolded-tabletop\", rev = \"{REV_A}\" }}\n"
            ),
        ),
        (
            "tools/Cargo.toml",
            format!(
                "unfolded-dev-tools = {{ git = \"https://github.com/joeloverbeck/unfolded-tabletop\", rev = \"{REV_A}\" }}\n"
            ),
        ),
    ]);
    assert_eq!(guard(repo.path()), (true, String::new()));
}

#[test]
fn disagreeing_revisions_fail_and_name_every_manifest_line() {
    let repo = repository(&[
        (
            "Cargo.toml",
            format!(
                "unfolded-random = {{ git = \"https://github.com/joeloverbeck/unfolded-tabletop\", rev = \"{REV_A}\" }}\n"
            ),
        ),
        (
            "tools/Cargo.toml",
            format!(
                "unfolded-dev-tools = {{ git = \"https://github.com/joeloverbeck/unfolded-tabletop\", rev = \"{REV_B}\" }}\n"
            ),
        ),
    ]);
    let (passed, stderr) = guard(repo.path());
    assert!(!passed, "expected failure on disagreeing pins");
    assert!(stderr.contains("Cargo.toml:1"), "{stderr}");
    assert!(stderr.contains("tools/Cargo.toml:1"), "{stderr}");
    assert!(stderr.contains(REV_A), "{stderr}");
    assert!(stderr.contains(REV_B), "{stderr}");
}

#[test]
fn missing_or_short_rev_is_refused() {
    let repo = repository(&[(
        "Cargo.toml",
        "unfolded-random = { git = \"https://github.com/joeloverbeck/unfolded-tabletop\", rev = \"5e4ca4d3\" }\n"
            .into(),
    )]);
    let (passed, stderr) = guard(repo.path());
    assert!(!passed, "expected failure on short rev");
    assert!(stderr.contains("Cargo.toml:1"), "{stderr}");
}
