//! End-to-end CLI tests for `baseball-tools check --delivery` against real Git
//! repositories and real executable invocations (#215).
mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "user.name=Delivery",
            "-c",
            "user.email=delivery@example.invalid",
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

fn write_exec(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

struct DeliveryFixture {
    scratch: tempfile::TempDir,
    root: PathBuf,
    base_sha: String,
    fake_bin: PathBuf,
    vulkan_icd: PathBuf,
    assets_dir: PathBuf,
    exec_log: PathBuf,
}

impl DeliveryFixture {
    // Creates a miniature real Git repository with scripts, embedded files, and fake tool shims (#215).
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("repo");
        fs::create_dir_all(&root).unwrap();

        write_file(
            &root,
            "Cargo.toml",
            "[package]\nname = \"baseball-highlights-unfolded\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        );
        write_file(
            &root,
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"baseball-highlights-unfolded\"\nversion = \"0.1.0\"\n",
        );
        write_file(
            &root,
            "src/lib.rs",
            "pub mod assets;\npub fn runs(n: u8) -> u8 { n + assets::ledger_len() as u8 }\n",
        );
        write_file(
            &root,
            "src/assets.rs",
            "const LEDGER: &str = include_str!(\"../docs/foundation/card-content.csv\");\npub fn ledger_len() -> usize { LEDGER.len() }\n",
        );
        write_file(&root, "src/main.rs", "fn main() {}\n");
        write_file(
            &root,
            "docs/foundation/card-content.csv",
            "identity,name\nST-001,Rookie\n",
        );
        write_file(&root, "docs/foundation/product.md", "# Product\n");
        write_file(&root, "assets/stadium/harbor-arcade.glb", "GLB");

        write_exec(
            &root.join("scripts/no-python"),
            "#!/bin/sh\nprintf 'script:no-python\\n' >> \"$DELIVERY_LOG\"\nexit 0\n",
        );
        write_exec(
            &root.join("scripts/lint-shell"),
            "#!/bin/sh\nprintf 'script:lint-shell\\n' >> \"$DELIVERY_LOG\"\nexit 0\n",
        );
        for route in ["buy-round", "glove", "stadium"] {
            write_exec(
                &root.join(format!("scripts/native-{route}")),
                &format!(
                    "#!/bin/sh\nprintf 'script:native-{route} %s\\n' \"$*\" >> \"$DELIVERY_LOG\"\nexit 0\n"
                ),
            );
        }
        write_exec(
            &root.join("scripts/native-routes"),
            "#!/bin/sh\nprintf 'script:native-routes %s\\n' \"$*\" >> \"$DELIVERY_LOG\"\nexit 0\n",
        );

        git(&root, &["init", "-q"]);
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-q", "-m", "base"]);
        let base_sha = git(&root, &["rev-parse", "HEAD"]).trim().to_string();

        // Fake equipped-machine environment outside git repo (#215).
        let fake_bin = scratch.path().join("fake-bin");
        fs::create_dir_all(&fake_bin).unwrap();
        let exec_log = scratch.path().join("exec.log");

        // Fake cargo prints valid libtest output for `cargo test` invocations.
        write_exec(
            &fake_bin.join("cargo"),
            r#"#!/bin/sh
printf 'cargo:%s\n' "$*" >> "$DELIVERY_LOG"
case " $* " in
*" desktop::resize_tests::resize_waits_for_the_client_to_paint_the_bottom_strip "*)
    printf 'running 1 test\ntest desktop::resize_tests::resize_waits_for_the_client_to_paint_the_bottom_strip ... ok\n\ntest result: ok. 1 passed; 0 failed;\n'
    ;;
*" test "*)
    printf 'running 1 test\ntest sample_ok ... ok\n\ntest result: ok. 1 passed; 0 failed;\n'
    ;;
esac
exit 0
"#,
        );
        write_exec(
            &fake_bin.join("xvfb-run"),
            "#!/bin/sh\nprintf 'xvfb-run:%s\\n' \"$*\" >> \"$DELIVERY_LOG\"\nshift\nexec \"$@\"\n",
        );
        for tool in ["Xvfb", "xauth", "xdotool"] {
            write_exec(&fake_bin.join(tool), "#!/bin/sh\nexit 0\n");
        }

        let vulkan_icd = scratch.path().join("mock_icd.json");
        fs::write(&vulkan_icd, "{}\n").unwrap();

        let assets_dir = scratch.path().join("audited-assets");
        fs::create_dir_all(&assets_dir).unwrap();
        fs::write(assets_dir.join("SHA256SUMS"), "0000  ST-001.png\n").unwrap();

        Self {
            scratch,
            root,
            base_sha,
            fake_bin,
            vulkan_icd,
            assets_dir,
            exec_log,
        }
    }

    fn equipped_command(&self, args: &[&str]) -> Command {
        let path_env = format!(
            "{}:{}",
            self.fake_bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut command = Command::new(env!("CARGO_BIN_EXE_baseball-tools"));
        command
            .args(["check", "--root"])
            .arg(&self.root)
            .args(args)
            .arg("--assets")
            .arg(&self.assets_dir)
            .env("PATH", path_env)
            .env("VK_DRIVER_FILES", &self.vulkan_icd)
            .env("DELIVERY_LOG", &self.exec_log);
        command
    }

    fn run_equipped(&self, args: &[&str]) -> (i32, String, String, String) {
        let _ = fs::remove_file(&self.exec_log);
        let output = self.equipped_command(args).output().unwrap();
        let log = fs::read_to_string(&self.exec_log).unwrap_or_default();
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            log,
        )
    }
}

#[test]
fn cli_unrelated_doc_change_skips_native_runs_hosted_and_explains_both() {
    let _guard = common::scripts();
    let fx = DeliveryFixture::new();

    // Unrelated doc edit in docs/foundation/product.md (#215).
    write_file(
        &fx.root,
        "docs/foundation/product.md",
        "# Product\nClarified wording.\n",
    );
    git(&fx.root, &["add", "docs/foundation/product.md"]);
    git(&fx.root, &["commit", "-q", "-m", "docs"]);

    let (code, stdout, stderr, log) = fx.run_equipped(&["--delivery", "--base", &fx.base_sha]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("UNRELATED"), "{stdout}");
    assert!(stdout.contains("tests/named_paths.rs"), "{stdout}");
    let catalog = baseball_tools::delivery::ObligationCatalog::baseball();
    assert!(
        stdout.contains(&format!(
            "Explained unrelated skips ({})",
            catalog.native_count()
        )),
        "{stdout}"
    );
    assert!(stdout.contains("Delivery verdict (PASSED)"), "{stdout}");
    assert!(stdout.contains("Optional route catalog"), "{stdout}");

    // Hosted checks ran; native scripts did NOT run.
    assert!(log.contains("script:no-python"), "{log}");
    assert!(log.contains("xvfb-run:"), "{log}");
    assert!(!log.contains("script:native-buy-round"), "{log}");
    assert!(!log.contains("script:native-glove"), "{log}");
    assert!(!log.contains("script:native-stadium"), "{log}");
}

#[test]
fn cli_embedded_file_runtime_asset_shader_and_shared_pin_trigger_full_delivery_suite() {
    let _guard = common::scripts();

    // 1. Embedded docs/foundation/card-content.csv (included by src/assets.rs) (#215).
    let fx = DeliveryFixture::new();
    write_file(
        &fx.root,
        "docs/foundation/card-content.csv",
        "identity,name\nST-001,Veteran\n",
    );
    let (code, stdout, stderr, log) = fx.run_equipped(&["--delivery", "--base", &fx.base_sha]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("NATIVE-IMPACTING"), "{stdout}");
    assert!(
        stdout.contains("docs/foundation/card-content.csv"),
        "{stdout}"
    );
    assert!(stdout.contains("src/assets.rs"), "{stdout}");
    assert!(log.contains("script:native-buy-round"), "{log}");
    assert!(log.contains("script:native-glove"), "{log}");
    assert!(log.contains("script:native-stadium"), "{log}");

    // 2. Shader file + Cargo.lock shared pin (#215).
    let fx2 = DeliveryFixture::new();
    write_file(&fx2.root, "assets/shaders/ballpark.wgsl", "// shader\n");
    write_file(&fx2.root, "Cargo.lock", "version = 4\n# pin bumped\n");
    let (code, stdout, stderr, _log) =
        fx2.run_equipped(&["--delivery", "--base", &fx2.base_sha, "--list"]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("NATIVE-IMPACTING"), "{stdout}");
    assert!(stdout.contains("assets/shaders/ballpark.wgsl"), "{stdout}");
    assert!(stdout.contains("Cargo.lock"), "{stdout}");
    assert!(
        stdout.contains("[RUN]         native:buy-round"),
        "{stdout}"
    );
}

#[test]
fn cli_uncertain_changes_and_missing_comparison_base_prevent_skips_and_require_full_suite() {
    let _guard = common::scripts();

    // 1. Deleted file + non-literal include_str! (#215).
    let fx = DeliveryFixture::new();
    fs::remove_file(fx.root.join("docs/foundation/product.md")).unwrap();
    write_file(
        &fx.root,
        "src/assets.rs",
        "const LEDGER: &str = include_str!(concat!(env!(\"OUT_DIR\"), \"/cards.csv\"));\npub fn ledger_len() -> usize { LEDGER.len() }\n",
    );
    let (code, stdout, stderr, _log) =
        fx.run_equipped(&["--delivery", "--base", &fx.base_sha, "--list"]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("non-literal"), "{stdout}");
    assert!(stdout.contains("deleted"), "{stdout}");
    assert!(
        stdout.contains("[RUN]         native:buy-round"),
        "{stdout}"
    );

    // 2. Unresolvable --base revision prevents comparison-based skip (#215).
    let fx2 = DeliveryFixture::new();
    let (code, stdout, stderr, log) =
        fx2.run_equipped(&["--delivery", "--base", "does-not-exist-rev"]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("UNCERTAIN"), "{stdout}");
    assert!(stdout.contains("does-not-exist-rev"), "{stdout}");
    assert!(log.contains("script:native-buy-round"), "{log}");
    assert!(log.contains("script:native-glove"), "{log}");
    assert!(log.contains("script:native-stadium"), "{log}");

    // 3. Omitted --base (without --full) also prevents comparison-based skip (#215).
    let (code, stdout, stderr, log) = fx2.run_equipped(&["--delivery"]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(stdout.contains("UNCERTAIN"), "{stdout}");
    assert!(stdout.contains("no comparison base provided"), "{stdout}");
    assert!(log.contains("script:native-buy-round"), "{log}");
}

#[test]
fn cli_fresh_full_override_runs_complete_required_suite_and_keeps_optional_catalog_separate() {
    let _guard = common::scripts();
    let fx = DeliveryFixture::new();

    // Even with an unrelated doc edit, `--full` (and `--fresh-full`) runs all required checks fresh (#215).
    write_file(
        &fx.root,
        "docs/foundation/product.md",
        "# Product\nUnrelated prose.\n",
    );
    for flag in ["--full", "--fresh-full"] {
        let (code, stdout, stderr, log) =
            fx.run_equipped(&["--delivery", "--base", &fx.base_sha, flag]);
        assert_eq!(code, 0, "flag {flag}\nstderr: {stderr}\nstdout: {stdout}");
        assert!(
            stdout.contains("Fresh full-run override active"),
            "{stdout}"
        );
        assert!(stdout.contains("Delivery verdict (PASSED)"), "{stdout}");
        assert!(stdout.contains("Optional route catalog"), "{stdout}");
        assert!(log.contains("script:native-buy-round"), "{log}");
        assert!(log.contains("script:native-glove"), "{log}");
        assert!(log.contains("script:native-stadium"), "{log}");
        assert!(!log.contains("script:native-routes"), "{log}");
    }
}

#[test]
fn cli_missing_hardware_prerequisites_exits_nonzero_and_names_missing_prereqs_and_outstanding_checks()
 {
    let _guard = common::scripts();
    let fx = DeliveryFixture::new();

    // Native-impacting change (Cargo.lock) (#215).
    write_file(&fx.root, "Cargo.lock", "version = 4\n# updated\n");

    // Build an isolated PATH with `cargo` + standard `/usr/bin`/`/bin`? Even cleaner:
    // put only `cargo` + `git` symlink in a minimal bin dir so `Xvfb`, `xvfb-run`, `xauth`, `xdotool` are absent!
    let bare_bin = fx.scratch.path().join("bare-bin");
    fs::create_dir_all(&bare_bin).unwrap();
    fs::copy(fx.fake_bin.join("cargo"), bare_bin.join("cargo")).unwrap();
    // Locate real `git` and `sh` so git & scripts/no-python work, while Xvfb/xvfb-run/xdotool are missing.
    for needed in ["git", "sh"] {
        let which = Command::new("which").arg(needed).output().unwrap();
        assert!(which.status.success(), "missing host {needed}");
        let real = PathBuf::from(String::from_utf8(which.stdout).unwrap().trim());
        std::os::unix::fs::symlink(real, bare_bin.join(needed)).unwrap();
    }

    let missing_assets = fx.scratch.path().join("nonexistent-assets");
    let missing_icd = fx.scratch.path().join("no-such-icd.json");
    let _ = fs::remove_file(&fx.exec_log);

    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["check", "--root"])
        .arg(&fx.root)
        .args(["--delivery", "--base", &fx.base_sha, "--assets"])
        .arg(&missing_assets)
        .env("PATH", &bare_bin)
        .env("VK_DRIVER_FILES", &missing_icd)
        .env("DELIVERY_LOG", &fx.exec_log)
        .output()
        .unwrap();

    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_ne!(
        code, 0,
        "missing hardware prerequisites MUST exit non-zero!\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("INCOMPLETE"), "{stdout}");
    assert!(!stdout.contains("Delivery verdict (PASSED)"), "{stdout}");
    assert!(stdout.contains("xvfb-run"), "{stdout}");
    assert!(stdout.contains("xdotool"), "{stdout}");
    assert!(stdout.contains("nonexistent-assets"), "{stdout}");
    assert!(stdout.contains("Vulkan"), "{stdout}");
    assert!(stdout.contains("hosted:xvfb-resize"), "{stdout}");
    assert!(stdout.contains("native:buy-round"), "{stdout}");
    assert!(stdout.contains("native:glove"), "{stdout}");
    assert!(stdout.contains("native:stadium"), "{stdout}");
    assert!(stdout.contains("OS-delivered input"), "{stdout}");

    // Hosted CPU checks still ran and were accounted for!
    let log = fs::read_to_string(&fx.exec_log).unwrap_or_default();
    assert!(log.contains("script:no-python"), "{log}");
    assert!(!log.contains("script:native-buy-round"), "{log}");
}

#[test]
fn cli_full_without_base_records_uncertain_impact_never_unrelated() {
    let _guard = common::scripts();
    let fx = DeliveryFixture::new();

    // Dirty production edit in src/lib.rs with `--delivery --full` and NO `--base` (#215):
    // must NEVER fabricate a resolved HEAD base or report `UNRELATED`!
    write_file(
        &fx.root,
        "src/lib.rs",
        "pub mod assets;\npub fn runs(n: u8) -> u8 { n + 99 + assets::ledger_len() as u8 }\n",
    );
    let (code, stdout, stderr, log) = fx.run_equipped(&["--delivery", "--full"]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        stdout.contains("Impact classification: UNCERTAIN"),
        "expected UNCERTAIN impact when --base is omitted under --full:\n{stdout}"
    );
    assert!(
        !stdout.contains("Impact classification: UNRELATED"),
        "must NEVER claim UNRELATED when --base is omitted under --full:\n{stdout}"
    );
    assert!(stdout.contains("working tree modified"), "{stdout}");
    assert!(stdout.contains("Delivery verdict (PASSED)"), "{stdout}");
    assert!(log.contains("script:native-buy-round"), "{log}");
    assert!(log.contains("script:native-glove"), "{log}");
    assert!(log.contains("script:native-stadium"), "{log}");
}

#[test]
fn cli_refuses_invalid_delivery_flag_combinations_and_removed_native_route_flag() {
    let _guard = common::scripts();
    let fx = DeliveryFixture::new();

    for bad in [
        vec!["--full"],
        vec!["--base", "HEAD"],
        vec!["--delivery", "--changed-since", "HEAD"],
        vec!["--delivery", "--select", "foo"],
        vec!["--delivery", "--native-route", "camera"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
            .args(["check", "--root"])
            .arg(&fx.root)
            .args(&bad)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "expected clap exit 2 for {bad:?}, stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn cli_streams_both_outputs_before_a_native_check_exits_and_keeps_its_accounting() {
    let _guard = common::scripts();
    let fx = DeliveryFixture::new();
    let scratch = fx.scratch.path();
    let release = scratch.join("release");
    let stdout = scratch.join("stdout");
    let stderr = scratch.join("stderr");
    let evidence = scratch.join("evidence.json");
    write_exec(
        &fx.root.join("scripts/native-glove"),
        r#"#!/bin/sh
printf 'glove progress on stdout\n'
printf 'glove progress on stderr\n' >&2
attempt=0
while [ ! -e "$DELIVERY_RELEASE" ]; do
    attempt=$((attempt + 1))
    [ "$attempt" -lt 400 ] || exit 99
    sleep 0.02
done
printf 'Vulkan adapter (fixture) Streaming fixture\n'
printf 'glove fixture failure\n' >&2
exit 7
"#,
    );
    let mut child = fx
        .equipped_command(&[
            "--delivery",
            "--base",
            &fx.base_sha,
            "--record-evidence",
            evidence.to_str().unwrap(),
        ])
        .env("DELIVERY_RELEASE", &release)
        .stdout(fs::File::create(&stdout).unwrap())
        .stderr(fs::File::create(&stderr).unwrap())
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    let observed_before_exit = loop {
        let out = fs::read_to_string(&stdout).unwrap();
        let err = fs::read_to_string(&stderr).unwrap();
        if out.contains("glove progress on stdout") && err.contains("glove progress on stderr") {
            break child.try_wait().unwrap().is_none();
        }
        if Instant::now() >= deadline || child.try_wait().unwrap().is_some() {
            break false;
        }
        thread::sleep(Duration::from_millis(10));
    };
    fs::write(&release, "").unwrap();
    let status = child.wait().unwrap();
    let out = fs::read_to_string(stdout).unwrap();
    let err = fs::read_to_string(stderr).unwrap();

    assert!(
        observed_before_exit,
        "delivery output arrived after release"
    );
    assert_eq!(status.code(), Some(1));
    assert_eq!(out.matches("glove progress on stdout").count(), 1);
    assert_eq!(err.matches("glove progress on stderr").count(), 1);
    assert!(
        out.contains("failed with exit code 7: glove fixture failure"),
        "{out}"
    );
    let evidence: serde_json::Value = serde_json::from_slice(&fs::read(evidence).unwrap()).unwrap();
    assert_eq!(
        evidence["fingerprint"]["renderer_env"]["observed_adapter"],
        "Streaming fixture"
    );
    assert_eq!(evidence["exit_code"], 1);
}

#[test]
fn cli_delivery_omits_passing_test_lines_by_default_and_streams_them_with_verbose() {
    let _guard = common::scripts();
    let fx = DeliveryFixture::new();
    let evidence = fx.scratch.path().join("evidence.json");

    write_file(
        &fx.root,
        "docs/foundation/product.md",
        "# Product\nCompact live streaming check.\n",
    );
    git(&fx.root, &["add", "docs/foundation/product.md"]);
    git(&fx.root, &["commit", "-q", "-m", "docs"]);

    let (code, stdout, stderr, _) = fx.run_equipped(&[
        "--delivery",
        "--base",
        &fx.base_sha,
        "--record-evidence",
        evidence.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        !stdout.contains("test sample_ok ... ok"),
        "default delivery should omit individual passing test lines:\n{stdout}"
    );
    assert!(
        !stdout.contains("test result: ok. 1 passed; 0 failed;"),
        "default delivery should omit passing per-binary libtest summaries:\n{stdout}"
    );
    assert!(
        !stdout.contains("Pre-execution obligation accounting"),
        "default delivery should print the compact pre-execution header:\n{stdout}"
    );
    let catalog = baseball_tools::delivery::ObligationCatalog::baseball();
    assert!(
        stdout.contains(&format!(
            "Checks to execute now ({});",
            catalog.hosted_count()
        )),
        "default delivery should print the compact pre-execution counts line:\n{stdout}"
    );
    assert!(
        stdout.contains("hosted:core-tests      ok      (1 test(s) passed (ok)) ["),
        "delivery accounting should include per-check elapsed time:\n{stdout}"
    );
    let recorded: serde_json::Value =
        serde_json::from_slice(&fs::read(&evidence).unwrap()).unwrap();
    let core_duration = recorded["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "hosted:core-tests")
        .and_then(|c| c["duration_ms"].as_u64());
    assert!(
        core_duration.is_some(),
        "evidence must record duration_ms for executed checks: {recorded}"
    );
    let covered: Vec<&str> = recorded["covered_tests"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        covered.contains(&"sample_ok"),
        "evidence must still record exact passing test names: {covered:?}"
    );

    let (verbose_code, verbose_stdout, verbose_stderr, _) =
        fx.run_equipped(&["--delivery", "--verbose", "--base", &fx.base_sha]);
    assert_eq!(
        verbose_code, 0,
        "stderr: {verbose_stderr}\nstdout: {verbose_stdout}"
    );
    assert!(
        verbose_stdout.contains("Pre-execution obligation accounting"),
        "--verbose should print the full pre-execution plan:\n{verbose_stdout}"
    );
    assert!(
        verbose_stdout.contains("test sample_ok ... ok"),
        "--verbose should stream individual passing test lines:\n{verbose_stdout}"
    );
    assert!(
        verbose_stdout.contains("test result: ok. 1 passed; 0 failed;"),
        "--verbose should stream per-binary libtest summaries:\n{verbose_stdout}"
    );
    assert!(
        verbose_stdout.contains("passed tests (1): sample_ok"),
        "--verbose should list passing tests in the summary:\n{verbose_stdout}"
    );
}
