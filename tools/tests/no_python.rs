//! `scripts/no-python`, which `scripts/check` runs first, refuses a repository that
//! tracks Python by name in any case or by a python shebang, and names each file.
//! The names and shebangs are built here at run time, so nothing in this checkout is
//! Python.
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
    sync::Mutex,
};

static EXEC_SCRIPT_LOCK: Mutex<()> = Mutex::new(());

fn guard(repository: &Path) -> (bool, String) {
    let _exec_guard = EXEC_SCRIPT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

fn antigravity_hook(
    script: &str,
    target_override: Option<&Path>,
    payload: &str,
) -> serde_json::Value {
    let _exec_guard = EXEC_SCRIPT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let agents_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.agents");
    let mut cmd = Command::new(script);
    cmd.current_dir(&agents_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(target) = target_override {
        cmd.env("CLAUDE_HOOK_TARGET", target);
    }
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "hook exited {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn antigravity_hook_refuses_new_python_and_allows_other_files() {
    let scratch = tempfile::tempdir().unwrap();
    let cwd = scratch.path().to_str().unwrap();
    let ext = ["p", "y"].concat();

    let deny_write = antigravity_hook(
        "./hooks/no-new-python.sh",
        None,
        &serde_json::json!({
            "cwd": cwd,
            "toolCall": {
                "name": "write_file",
                "args": { "Path": format!("{cwd}/helper.{ext}") }
            }
        })
        .to_string(),
    );
    assert_eq!(deny_write["decision"], "deny");
    assert!(
        deny_write["reason"]
            .as_str()
            .unwrap()
            .contains(&format!("helper.{ext}")),
        "{deny_write}"
    );

    let deny_cmd = antigravity_hook(
        "./hooks/no-new-python.sh",
        None,
        &serde_json::json!({
            "cwd": cwd,
            "toolCall": {
                "name": "run_command",
                "args": { "CommandLine": format!("printf 'x' > scratch.{ext}") }
            }
        })
        .to_string(),
    );
    assert_eq!(deny_cmd["decision"], "deny");

    let allow_rs = antigravity_hook(
        "./hooks/no-new-python.sh",
        None,
        &serde_json::json!({
            "cwd": cwd,
            "toolCall": {
                "name": "write_file",
                "args": { "Path": format!("{cwd}/helper.rs") }
            }
        })
        .to_string(),
    );
    assert_eq!(allow_rs["decision"], "allow");
}

#[test]
fn antigravity_adapter_translates_edit_write_and_run_command_to_claude_payloads() {
    let scratch = tempfile::tempdir().unwrap();
    let stub = scratch.path().join("echo-deny.sh");
    {
        let _exec_guard = EXEC_SCRIPT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        fs::write(&stub, "#!/bin/sh\ncat >&2\nexit 2\n").unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let edit_res = antigravity_hook(
        "./hooks/no-edit-during-delivery.sh",
        Some(&stub),
        &serde_json::json!({
            "cwd": "/tmp/ws",
            "toolCall": {
                "name": "edit_file",
                "args": { "Path": "/tmp/ws/README.md" }
            }
        })
        .to_string(),
    );
    assert_eq!(edit_res["decision"], "deny");
    let forwarded_edit: serde_json::Value =
        serde_json::from_str(edit_res["reason"].as_str().unwrap()).unwrap();
    assert_eq!(forwarded_edit["cwd"], "/tmp/ws");
    assert_eq!(forwarded_edit["tool_name"], "Edit");
    assert_eq!(
        forwarded_edit["tool_input"]["file_path"],
        "/tmp/ws/README.md"
    );

    let read_res = antigravity_hook(
        "./hooks/no-edit-during-delivery.sh",
        Some(&stub),
        &serde_json::json!({
            "cwd": "/tmp/ws",
            "toolCall": {
                "name": "read_file",
                "args": { "Path": "/tmp/ws/README.md" }
            }
        })
        .to_string(),
    );
    assert_eq!(read_res["decision"], "allow");
}
