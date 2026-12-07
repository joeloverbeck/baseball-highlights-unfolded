//! Verify that `baseball-tools check-shared-pins` checks Baseball Highlights' real
//! manifests (`Cargo.toml` and `tools/Cargo.toml`) via `unfolded_dev_tools::shared_pins`
//! (#273).
use std::{fs, path::Path, process::Command};

const OTHER_REVISION: &str = "3121c60b39744f8cd92e46ce3d634d7674897ebb";

fn drift_line(text: &str, name: &str, from: &str, to: &str) -> String {
    let mut moved = 0;
    let lines: Vec<_> = text
        .lines()
        .map(|line| {
            if line.starts_with(&format!("{name} = ")) && line.contains("unfolded-tabletop") {
                moved += 1;
                line.replace(from, to)
            } else {
                line.to_owned()
            }
        })
        .collect();
    assert_eq!(moved, 1, "{name}");
    lines.join("\n")
}

#[test]
fn check_shared_pins_validates_aligned_drifted_and_short_revisions_on_real_manifests() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    for rel in ["Cargo.toml", "tools/Cargo.toml"] {
        let dest = root.join(rel);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(repo_root.join(rel), dest).unwrap();
    }

    let run = || {
        Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
            .args(["check-shared-pins", "Cargo.toml", "tools/Cargo.toml"])
            .current_dir(root)
            .output()
            .unwrap()
    };

    let root_manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let tools_manifest = fs::read_to_string(root.join("tools/Cargo.toml")).unwrap();
    let revision = tools_manifest.split_once("rev = \"").unwrap().1[..40].to_owned();

    let aligned = run();
    let stdout = String::from_utf8_lossy(&aligned.stdout);
    assert!(
        aligned.status.success(),
        "{}",
        String::from_utf8_lossy(&aligned.stderr)
    );
    assert!(stdout.contains("All 10 declarations"), "{stdout}");
    assert!(stdout.contains(&revision), "{stdout}");
    assert!(
        stdout.contains("(Cargo.toml: 7, tools/Cargo.toml: 3)"),
        "{stdout}"
    );

    for (manifest, original, name) in [
        ("Cargo.toml", &root_manifest, "unfolded-random"),
        ("Cargo.toml", &root_manifest, "wgpu-hal"),
        ("tools/Cargo.toml", &tools_manifest, "unfolded-dev-tools"),
    ] {
        fs::write(
            root.join(manifest),
            drift_line(original, name, &revision, OTHER_REVISION),
        )
        .unwrap();
        let drifted = run();
        let stderr = String::from_utf8_lossy(&drifted.stderr);
        assert_eq!(drifted.status.code(), Some(1), "{name}: {stderr}");
        assert!(stderr.contains("name 2 revisions"), "{name}: {stderr}");
        assert!(
            stderr.contains(&format!("  {revision}\n"))
                && stderr.contains(&format!("  {OTHER_REVISION}\n")),
            "{name}: {stderr}"
        );
        fs::write(root.join(manifest), original).unwrap();
    }

    fs::write(
        root.join("tools/Cargo.toml"),
        drift_line(&tools_manifest, "unfolded-dev-tools", &revision, "0510364"),
    )
    .unwrap();
    let short = run();
    let stderr = String::from_utf8_lossy(&short.stderr);
    assert_eq!(short.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("40-character hexadecimal"), "{stderr}");
}
