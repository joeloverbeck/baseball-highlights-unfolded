//! End-to-end tests for `baseball-tools check` and `scripts/check` selection + exact
//! pass accounting against real git repositories and real `cargo test` runs (#214).
mod common;

use baseball_tools::select::lint::{self, CLIPPY_ARGS};
use baseball_tools::select::{GitSources, Target, WorkspaceLayout, discover_tests};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "user.name=Checks",
            "-c",
            "user.email=checks@example.invalid",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, content).unwrap();
}

// Synthetic fixture paths used inside temporary test repositories (#214).
const FIXTURE_HELPERS: &str = "tests/support/helpers.rs";
const FIXTURE_GAME_RULES: &str = "tests/game_rules.rs";

/// Builds a tiny real Cargo + Git repository fixture with game logic, a shared helper,
/// and multiple tests (#214).
fn real_git_cargo_fixture() -> (tempfile::TempDir, String) {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();

    write_file(
        root,
        "Cargo.toml",
        r#"[package]
name = "mini-game"
version = "0.1.0"
edition = "2024"
"#,
    );
    write_file(
        root,
        "Cargo.lock",
        r#"version = 4

[[package]]
name = "mini-game"
version = "0.1.0"
"#,
    );
    write_file(
        root,
        "src/lib.rs",
        r#"pub fn runs_scored(hits: u8) -> u8 {
    hits
}

#[cfg(test)]
mod unit_tests {
    use super::runs_scored;

    #[test]
    fn unit_counts_hits() {
        assert_eq!(runs_scored(2), 2);
    }
}
"#,
    );
    write_file(
        root,
        FIXTURE_HELPERS,
        r#"pub fn leaf_expected() -> u8 {
    3
}

pub fn expected_runs() -> u8 {
    leaf_expected()
}
"#,
    );
    write_file(
        root,
        FIXTURE_GAME_RULES,
        r#"#[path = "support/helpers.rs"]
mod helpers;

use mini_game::runs_scored;

#[test]
fn three_hits_score_three() {
    assert_eq!(runs_scored(3), helpers::expected_runs());
}

#[test]
fn zero_hits_score_zero() {
    assert_eq!(runs_scored(0), 0);
}
"#,
    );

    git(root, &["init", "-q"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "base"]);
    let base_sha = git(root, &["rev-parse", "HEAD"]).trim().to_string();
    (scratch, base_sha)
}

fn run_check_cli(root: &Path, target_dir: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("check")
        .arg("--root")
        .arg(root)
        .args(args)
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
        .unwrap();
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn real_baseball_workspace_layout_discovers_all_targets_and_tests() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let layout = WorkspaceLayout::discover(repo_root).unwrap();
    let targets: Vec<&Target> = layout.targets.iter().map(|t| &t.target).collect();

    assert!(targets.contains(&&Target::Lib), "{targets:?}");
    assert!(
        targets.contains(&&Target::Test("buy_round".into())),
        "{targets:?}"
    );
    assert!(
        targets.contains(&&Target::Test("game_one".into())),
        "{targets:?}"
    );
    let claude_launch = Target::TabletopTest("claude_manager_launch".into());
    assert!(targets.contains(&&claude_launch), "{targets:?}");
    assert_eq!(
        claude_launch.cargo_args(&layout.tools_package),
        vec!["test", "--locked", "--test", "claude_manager_launch"]
    );
    assert!(
        targets.contains(&&Target::Example("required_card_fronts".into())),
        "{targets:?}"
    );
    assert!(
        targets.contains(&&Target::Bin("baseball-highlights-unfolded".into())),
        "{targets:?}"
    );
    assert!(targets.contains(&&Target::ToolsLib), "{targets:?}");
    assert!(
        targets.contains(&&Target::ToolsTest("select".into())),
        "{targets:?}"
    );

    let sources = GitSources::new(repo_root, "HEAD");
    let entries = discover_tests(&sources, &layout).unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e.target == Target::Test("buy_round".into())
                && e.name == "revenue_chooses_who_sets_purchase_order"
                && !e.ignored),
        "missing expected buy_round test"
    );
    assert!(
        entries.iter().any(
            |e| e.target == Target::Bin("baseball-highlights-unfolded".into())
                && e.name.contains("runner_tests::")
                && !e.ignored
        ),
        "missing expected tabletop runner_tests"
    );
    assert!(
        entries
            .iter()
            .any(|e| e.target == Target::ToolsLib && e.ignored),
        "expected ignored resize test in tools:lib"
    );
}

#[test]
fn changed_since_runs_affected_test_on_helper_change_and_fails_on_wrong_game_result() {
    let _guard = common::scripts();
    let (scratch, base) = real_git_cargo_fixture();
    let root = scratch.path();
    let target_dir = tempfile::tempdir().unwrap();

    // 1. Change transitive test helper -> selects ONLY three_hits_score_three (#214).
    write_file(
        root,
        FIXTURE_HELPERS,
        r#"pub fn leaf_expected() -> u8 {
    1 + 2
}

pub fn expected_runs() -> u8 {
    leaf_expected()
}
"#,
    );

    // Preview with --list first.
    let (code, stdout, stderr) = run_check_cli(
        root,
        target_dir.path(),
        &["--changed-since", &base, "--list"],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("three_hits_score_three"), "{stdout}");
    assert!(stdout.contains("leaf_expected"), "{stdout}");
    assert!(!stdout.contains("zero_hits_score_zero"), "{stdout}");
    assert!(stdout.contains("ONLY the named tests"), "{stdout}");

    // Execute selected test and check exact pass accounting.
    let (code, stdout, stderr) =
        run_check_cli(root, target_dir.path(), &["--changed-since", &base]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("Selection plan"), "{stdout}");
    assert!(stdout.contains("three_hits_score_three ... ok"), "{stdout}");
    assert!(
        stdout.contains("1 passed, 0 failed, 0 ignored, 0 missing (expected 1)"),
        "{stdout}"
    );
    assert!(!stdout.contains("zero_hits_score_zero"), "{stdout}");

    // 2. Introduce a known wrong game result in src/lib.rs (#214): selected test MUST fail!
    write_file(
        root,
        "src/lib.rs",
        r#"pub fn runs_scored(hits: u8) -> u8 {
    hits + 100
}

#[cfg(test)]
mod unit_tests {
    use super::runs_scored;

    #[test]
    fn unit_counts_hits() {
        assert_eq!(runs_scored(2), 2);
    }
}
"#,
    );
    let (code, stdout, stderr) =
        run_check_cli(root, target_dir.path(), &["--changed-since", &base]);
    assert_ne!(
        code, 0,
        "known wrong game result MUST fail!\nstdout: {stdout}"
    );
    assert!(
        stdout.contains("three_hits_score_three ... FAILED"),
        "expected FAILED in accounting:\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("src/lib.rs"),
        "expected non-test game code noted in plan:\n{stdout}"
    );
}

#[test]
fn changed_since_fails_on_a_clippy_lint_in_code_whose_tests_pass() {
    let _guard = common::scripts();
    let (scratch, base) = real_git_cargo_fixture();
    let root = scratch.path();
    let target_dir = tempfile::tempdir().unwrap();

    // The lint that reached delivery in #322: the test passes, Clippy refuses it.
    write_file(
        root,
        FIXTURE_GAME_RULES,
        r#"#[path = "support/helpers.rs"]
mod helpers;

use mini_game::runs_scored;

#[test]
fn three_hits_score_three() {
    assert_eq!(runs_scored(3), helpers::expected_runs());
}

#[test]
fn zero_hits_score_zero() {
    let hits = [0, 0];
    for index in 0..hits.len() {
        assert_eq!(runs_scored(hits[index]), 0);
    }
}
"#,
    );

    let (code, stdout, stderr) = run_check_cli(
        root,
        target_dir.path(),
        &["--changed-since", &base, "--list"],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("cargo clippy"), "{stdout}");

    let evidence = target_dir.path().join("focused.json");
    let (code, stdout, stderr) = run_check_cli(
        root,
        target_dir.path(),
        &[
            "--changed-since",
            &base,
            "--record-evidence",
            evidence.to_str().unwrap(),
        ],
    );
    assert!(stdout.contains("zero_hits_score_zero ... ok"), "{stdout}");
    assert_ne!(code, 0, "a Clippy lint MUST fail\nstdout: {stdout}");
    assert!(
        stderr.contains("needless_range_loop"),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    // The record agrees with the exit: passing tests don't make a failed lint pass.
    let record: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&evidence).unwrap()).unwrap();
    assert_eq!(record["verdict"], "failed", "{record}");
    assert_eq!(record["exit_code"], 1, "{record}");
    assert_eq!(record["job_status"], "failed", "{record}");
}

#[test]
fn scripts_check_lints_with_the_focused_check_clippy_arguments() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let script = fs::read_to_string(repo_root.join("scripts/check")).unwrap();
    let command = format!("cargo {}", CLIPPY_ARGS.join(" "));
    let step = format!("step \"Lint and typecheck the Ubuntu app and the harness\" {command}");
    assert!(
        script.lines().any(|line| line == step),
        "scripts/check must have the line `{step}`"
    );
    assert!(lint::LINT_PLAN.contains(&command), "{}", lint::LINT_PLAN);
}

#[test]
fn cli_refuses_misspelled_selectors_and_zero_matching_changed_since() {
    let _guard = common::scripts();
    let (scratch, base) = real_git_cargo_fixture();
    let root = scratch.path();
    let target_dir = tempfile::tempdir().unwrap();

    // Misspelled selector fails before running anything.
    let (code, _stdout, stderr) = run_check_cli(
        root,
        target_dir.path(),
        &["--select", "three_hits_score_three", "not_a_real_test"],
    );
    assert_ne!(code, 0);
    assert!(stderr.contains("not_a_real_test"), "{stderr}");

    // --changed-since with zero test changes: --list exits 0, execution fails!
    let (code, stdout, stderr) = run_check_cli(
        root,
        target_dir.path(),
        &["--changed-since", &base, "--list"],
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("0 runnable tests"), "{stdout}");

    let (code, _stdout, stderr) =
        run_check_cli(root, target_dir.path(), &["--changed-since", &base]);
    assert_ne!(code, 0, "zero-test execution MUST fail");
    assert!(stderr.contains("zero"), "{stderr}");

    // Focused --select --exact passes with exact accounting.
    let (code, stdout, stderr) = run_check_cli(
        root,
        target_dir.path(),
        &["--select", "zero_hits_score_zero", "--exact"],
    );
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("zero_hits_score_zero ... ok"), "{stdout}");
    assert!(
        stdout.contains("1 passed, 0 failed, 0 ignored, 0 missing (expected 1)"),
        "{stdout}"
    );
}

#[test]
fn underlying_test_process_exiting_zero_with_zero_tests_surfaces_as_cli_failure() {
    let _guard = common::scripts();
    let (scratch, _base) = real_git_cargo_fixture();
    let root = scratch.path();
    let fake_bin = scratch.path().join("fake-bin");
    fs::create_dir_all(&fake_bin).unwrap();
    let fake_cargo = fake_bin.join("cargo");
    fs::write(
        &fake_cargo,
        "#!/bin/sh\nprintf 'running 0 tests\\n\\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 2 filtered out; finished in 0.00s\\n'\nexit 0\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&fake_cargo).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&fake_cargo, perms).unwrap();

    let path_env = format!(
        "{}:{}",
        fake_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["check", "--root"])
        .arg(root)
        .args(["--select", "zero_hits_score_zero", "--exact"])
        .env("PATH", path_env)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "underlying exit 0 with 0 executed tests MUST fail!\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("0 tests") && stdout.contains("MISSING"),
        "expected exact accounting failure:\nstdout: {stdout}\nstderr: {stderr}"
    );
}

#[test]
fn cli_refuses_invalid_flag_combinations_and_missing_base_revision() {
    let _guard = common::scripts();
    let (scratch, base) = real_git_cargo_fixture();
    let root = scratch.path();
    let target_dir = tempfile::tempdir().unwrap();

    // Neither --changed-since nor --select -> exit 2.
    let (code, _stdout, stderr) = run_check_cli(root, target_dir.path(), &[]);
    assert_eq!(code, 2, "{stderr}");

    // --exact without --select -> exit 2.
    let (code, _stdout, stderr) = run_check_cli(root, target_dir.path(), &["--exact"]);
    assert_eq!(code, 2, "{stderr}");

    // Combining --changed-since and --select -> exit 2.
    let (code, _stdout, stderr) = run_check_cli(
        root,
        target_dir.path(),
        &["--changed-since", &base, "--select", "zero_hits_score_zero"],
    );
    assert_eq!(code, 2, "{stderr}");

    // Unknown revision -> non-zero exit naming the revision.
    let (code, _stdout, stderr) = run_check_cli(
        root,
        target_dir.path(),
        &["--changed-since", "no-such-revision-xyz"],
    );
    assert_ne!(code, 0);
    assert!(stderr.contains("no-such-revision-xyz"), "{stderr}");
}

#[test]
fn scripts_check_resolves_checkout_root_when_invoked_from_outside_directory() {
    let _guard = common::scripts();
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let check_script = repo_root.join("scripts/check");
    let outside_dir = tempfile::tempdir().unwrap();
    let fake_bin = tempfile::tempdir().unwrap();

    // Shim `cargo` so `scripts/harness.sh` immediately returns the already-built test binary (#214).
    let fake_cargo = fake_bin.path().join("cargo");
    let bin_exe = env!("CARGO_BIN_EXE_baseball-tools");
    fs::write(
        &fake_cargo,
        format!("#!/bin/sh\nprintf '{{\"executable\":\"{bin_exe}\"}}\\n'\nexit 0\n"),
    )
    .unwrap();
    let mut perms = fs::metadata(&fake_cargo).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&fake_cargo, perms).unwrap();

    let path_env = format!(
        "{}:{}",
        fake_bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );

    // 1. Focused `--select --list` from a temp directory outside any git repo (#214).
    let select_out = Command::new(&check_script)
        .current_dir(outside_dir.path())
        .args([
            "--select",
            "revenue_chooses_who_sets_purchase_order",
            "--exact",
            "--list",
        ])
        .env("PATH", &path_env)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&select_out.stdout);
    let stderr = String::from_utf8_lossy(&select_out.stderr);
    assert!(
        select_out.status.success(),
        "scripts/check --select from outside checkout failed!\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("revenue_chooses_who_sets_purchase_order"),
        "{stdout}"
    );

    // 2. `--delivery --base HEAD --list` from a temp directory outside any git repo (#215).
    let delivery_out = Command::new(&check_script)
        .current_dir(outside_dir.path())
        .args(["--delivery", "--base", "HEAD", "--list"])
        .env("PATH", &path_env)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&delivery_out.stdout);
    let stderr = String::from_utf8_lossy(&delivery_out.stderr);
    assert!(
        delivery_out.status.success(),
        "scripts/check --delivery from outside checkout failed!\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("Delivery verification plan"), "{stdout}");
    assert!(stdout.contains("hosted:core-tests"), "{stdout}");
}

#[test]
fn scripts_native_routes_list_works_from_outside_directory() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let routes_script = repo_root.join("scripts/native-routes");
    let outside_dir = tempfile::tempdir().unwrap();

    let out = Command::new(&routes_script)
        .current_dir(outside_dir.path())
        .arg("--list")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "scripts/native-routes --list failed from outside checkout!\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.lines().any(|line| line == "buy-round"), "{stdout}");
    assert!(stdout.lines().any(|line| line == "start-game"), "{stdout}");
}
