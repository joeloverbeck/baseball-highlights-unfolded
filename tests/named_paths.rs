//! Every repository path that tracked text names must exist, unless its paragraph pins
//! it to history: a commit (`at ca9a65f`) or an issue (`#131`). A deleted or moved file
//! then fails here until each mention is updated or pinned, so docs, comments and the
//! card ledger cannot keep pointing at it.
use std::{path::Path, process::Command};

const PREFIXES: [&str; 7] = [
    "scripts/", "tools/", "src/", "tests/", "docs/", ".claude/", ".github/",
];

/// The paths each line names, cut at the first character a path can't hold. A token
/// that is only a prefix, or that continues into a glob or placeholder, names no file.
fn named(line: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for (start, _) in line.char_indices() {
        let before = line[..start].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || "_./-".contains(c)) {
            continue;
        }
        let rest = &line[start..];
        if !PREFIXES.iter().any(|prefix| rest.starts_with(prefix)) {
            continue;
        }
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || "_./-".contains(c)))
            .unwrap_or(rest.len());
        let path = rest[..end].trim_end_matches('.');
        let glob = rest[end..].starts_with(['*', '{', '<']);
        if !glob && !PREFIXES.contains(&path) {
            found.push(path);
        }
    }
    found
}

/// A commit SHA (seven or more hex digits, at least one a letter and one a digit) or an
/// issue number pins the line's paths to history.
fn pinned(line: &str) -> bool {
    let words = line.split(|c: char| !c.is_ascii_alphanumeric() && c != '#');
    words.into_iter().any(|word| {
        let issue = word
            .strip_prefix('#')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let commit = (7..=40).contains(&word.len())
            && word
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && word.bytes().any(|b| b.is_ascii_digit())
            && word.bytes().any(|b| b.is_ascii_alphabetic());
        issue || commit
    })
}

/// Numbered lines grouped into the paragraphs a pin covers: a sentence often names a
/// file on one line and its commit on the next. Blank lines, including bare comment
/// markers, end a paragraph. Each CSV row and Markdown table row stands alone.
fn paragraphs(text: &str, rows: bool) -> Vec<Vec<(usize, &str)>> {
    let mut groups = vec![Vec::new()];
    for (number, line) in text.lines().enumerate() {
        let body = line.trim_start();
        let body = ["//!", "///", "//", "#"]
            .iter()
            .find_map(|marker| body.strip_prefix(marker))
            .unwrap_or(body);
        if rows || body.trim_start().starts_with('|') {
            groups.push(vec![(number, line)]);
            groups.push(Vec::new());
        } else if body.trim().is_empty() {
            groups.push(Vec::new());
        } else {
            groups.last_mut().expect("a group").push((number, line));
        }
    }
    groups.retain(|group| !group.is_empty());
    groups
}

/// Tracked text, leaving out vendored skills (their paths are relative to the skill)
/// and the lockfile.
fn tracked() -> Vec<String> {
    let output = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--",
            ".",
            ":!.claude/skills",
            ":!Cargo.lock",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run git ls-files");
    assert!(output.status.success(), "git ls-files failed");
    output
        .stdout
        .split(|&b| b == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8(name.to_vec()).expect("a UTF-8 file name"))
        .collect()
}

#[test]
fn named_repository_paths_exist_or_are_pinned() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut missing = Vec::new();
    for file in tracked() {
        let Ok(text) = std::fs::read_to_string(root.join(&file)) else {
            continue; // binary or deleted from the work tree
        };
        let directory = Path::new(&file).parent().unwrap_or(Path::new(""));
        let rows = file.ends_with(".csv");
        for paragraph in paragraphs(&text, rows) {
            if paragraph.iter().any(|(_, line)| pinned(line)) {
                continue;
            }
            for (number, line) in paragraph {
                for path in named(line) {
                    let exists =
                        root.join(path).exists() || root.join(directory).join(path).exists();
                    if !exists {
                        missing.push(format!("{file}:{}: {path}", number + 1));
                    }
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "These lines name paths that don't exist. Update each one, or pin it to the \
         commit or issue where the file lived:\n{}",
        missing.join("\n")
    );
}

#[test]
fn named_paths_are_cut_at_their_ends() {
    assert_eq!(
        named("see `scripts/check`, tools/src/run.rs:42 and src/tabletop/."),
        ["scripts/check", "tools/src/run.rs", "src/tabletop/"]
    );
    assert!(named("scripts/native_*.py and docs/<page>.md and tests/").is_empty());
    assert!(named("art/x.png, unfolded-tabletop/src/lib.rs, my_tools/x").is_empty());
}

#[test]
fn a_pin_covers_its_paragraph_and_a_row_only_itself() {
    let text =
        "//! named in scripts/x.py,\n//! readable at commit `ca9a65f`.\n//!\n//! scripts/y.py";
    let groups = paragraphs(text, false);
    assert_eq!(groups.len(), 2);
    assert!(groups[0].iter().any(|(_, line)| pinned(line)));
    assert_eq!(groups[1], [(3, "//! scripts/y.py")]);
    assert_eq!(paragraphs("a,#1\nb,scripts/x.py", true).len(), 2);
}

#[test]
fn commits_and_issues_pin_a_line() {
    assert!(pinned(
        "Python's `scripts/x.py`, readable at commit `ca9a65f`"
    ));
    assert!(pinned("replaced scripts/x.py here (#119)"));
    assert!(!pinned("scripts/x.py defines the route"));
    assert!(!pinned("a deadline of 1234567 ms and the word deadbeef"));
}

#[test]
fn tabletop_integration_tests_are_wired_into_check_and_delivery() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let check_script = std::fs::read_to_string(root.join("scripts/check")).unwrap();
    let obligations =
        std::fs::read_to_string(root.join("tools/src/delivery/obligations.rs")).unwrap();

    let mut unwired = Vec::new();
    for entry in std::fs::read_dir(root.join("tests")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_str().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        if !text.contains("feature = \"tabletop\"") {
            continue;
        }
        let check_flag = format!("--test {stem}");
        let ob_flag = format!("\"--test\",\n                    \"{stem}\"");
        let ob_inline = format!("\"--test\", \"{stem}\"");
        if !check_script.contains(&check_flag) {
            unwired.push(format!(
                "tests/{stem}.rs missing `{check_flag}` in scripts/check"
            ));
        }
        if !obligations.contains(&ob_flag) && !obligations.contains(&ob_inline) {
            unwired.push(format!(
                "tests/{stem}.rs missing `--test {stem}` in tools/src/delivery/obligations.rs"
            ));
        }
    }
    assert!(
        unwired.is_empty(),
        "Tabletop-gated integration tests are skipped by `--no-default-features` and `--bin` unless wired:\n{}",
        unwired.join("\n")
    );
}

/// Extracts `(fn_name, line_number, body)` for every `#[test]` function in a Rust source file.
fn extract_test_functions(text: &str) -> Vec<(String, usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut results = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed == "#[test]" || trimmed.starts_with("#[test]") {
            let mut j = i + 1;
            while j < lines.len() && !lines[j].trim_start().starts_with("fn ") {
                j += 1;
            }
            if j >= lines.len() {
                break;
            }
            let fn_line = lines[j].trim_start();
            let name = fn_line
                .strip_prefix("fn ")
                .unwrap_or("")
                .split(['(', '<', ' '])
                .next()
                .unwrap_or("")
                .to_string();
            let start_line = j + 1;
            let mut body = String::new();
            let mut depth: i32 = 0;
            let mut started = false;
            let mut k = j;
            while k < lines.len() {
                let l = lines[k];
                body.push_str(l);
                body.push('\n');
                for ch in l.chars() {
                    if ch == '{' {
                        depth += 1;
                        started = true;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
                k += 1;
                if started && depth <= 0 {
                    break;
                }
            }
            results.push((name, start_line, body));
            i = k;
        } else {
            i += 1;
        }
    }
    results
}

#[test]
fn executable_installing_tests_hold_shared_exec_lock() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let writers = [
        "folders.install(",
        "write_executable_script(",
        "set_permissions(",
    ];
    let spawners = ["Command::new(", "run_shell_command(", "run_json_cli("];
    let locks = ["exec_install_lock(", "EXEC_SCRIPT_LOCK"];

    let mut missing = Vec::new();
    for file in tracked() {
        if !(file.starts_with("src/") || file.starts_with("tests/"))
            || !file.ends_with(".rs")
            || file == "tests/named_paths.rs"
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&file)) else {
            continue;
        };
        let tests = extract_test_functions(&text);
        let has_writer = tests
            .iter()
            .any(|(_, _, body)| writers.iter().any(|w| body.contains(w)));
        let has_spawner = tests
            .iter()
            .any(|(_, _, body)| spawners.iter().any(|s| body.contains(s)));
        if !(has_writer && has_spawner) {
            continue;
        }
        for (name, line, body) in tests {
            let touches_exec = writers.iter().any(|w| body.contains(w))
                || spawners.iter().any(|s| body.contains(s));
            let holds_lock = locks.iter().any(|l| body.contains(l));
            if touches_exec && !holds_lock {
                missing.push(format!("{file}:{line} `{name}`"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "Test binaries that both install/chmod executables and spawn subprocesses must hold a shared exec lock (`exec_install_lock()` or `EXEC_SCRIPT_LOCK`) in every writing or spawning test to avoid ETXTBSY:\n{}",
        missing.join("\n")
    );
}

fn claude_matcher_to_antigravity_tools(matcher: &str) -> Vec<&'static str> {
    let mut tools = Vec::new();
    for part in matcher.split('|').map(str::trim) {
        let mapped = match part {
            "Edit" => Some("edit_file"),
            "Write" => Some("write_file"),
            "Bash" => Some("run_command"),
            "NotebookEdit" => None,
            other => panic!("unmapped Claude PreToolUse matcher token `{other}`"),
        };
        if let Some(tool) = mapped
            && !tools.contains(&tool)
        {
            tools.push(tool);
        }
    }
    tools
}

/// The file name of the script a hook command runs, e.g. `no-new-python.sh`
/// for `"$CLAUDE_PROJECT_DIR"/.claude/hooks/no-new-python.sh`.
fn hook_script_name(command: &str) -> Option<&str> {
    command
        .split_whitespace()
        .next()
        .and_then(|tok| tok.rsplit('/').next())
        .map(|name| name.trim_matches('"'))
        .filter(|name| !name.is_empty())
}

fn antigravity_matcher_covers(matcher: &str, tool: &str) -> bool {
    let trimmed = matcher.trim();
    trimmed.is_empty()
        || trimmed == "*"
        || trimmed
            .split('|')
            .map(str::trim)
            .any(|candidate| candidate == tool)
}

fn check_agent_client_bridge(
    claude_settings: &serde_json::Value,
    agents_hooks: &serde_json::Value,
    agents_dir: &Path,
    mcp_json: Option<&str>,
    agents_mcp_json: Option<&str>,
) -> Vec<String> {
    use std::os::unix::fs::PermissionsExt;

    let mut problems = Vec::new();
    match (mcp_json, agents_mcp_json) {
        (Some(expected), Some(actual)) if expected != actual => {
            problems.push(".agents/mcp_config.json contents differ from .mcp.json".into());
        }
        (Some(_), None) => {
            problems.push(".mcp.json exists without a readable .agents/mcp_config.json".into());
        }
        _ => {}
    }

    let Some(claude_pre) = claude_settings
        .pointer("/hooks/PreToolUse")
        .and_then(|v| v.as_array())
    else {
        return problems;
    };
    let Some(agents_map) = agents_hooks.as_object() else {
        problems.push(".agents/hooks.json root must be a JSON object".into());
        return problems;
    };

    for group in claude_pre {
        let claude_matcher = group
            .get("matcher")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let required_tools = claude_matcher_to_antigravity_tools(claude_matcher);
        let Some(hooks) = group.get("hooks").and_then(|v| v.as_array()) else {
            continue;
        };
        for hook in hooks {
            let Some(cmd) = hook.get("command").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(script_name) = hook_script_name(cmd) else {
                continue;
            };

            let mut matched_command = false;
            let mut covered_tools: Vec<&str> = Vec::new();
            for (_hook_key, spec) in agents_map {
                if spec.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
                    continue;
                }
                let Some(ag_pre) = spec.get("PreToolUse").and_then(|v| v.as_array()) else {
                    continue;
                };
                for ag_group in ag_pre {
                    let ag_matcher = ag_group
                        .get("matcher")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    let Some(ag_hooks) = ag_group.get("hooks").and_then(|v| v.as_array()) else {
                        continue;
                    };
                    for ag_hook in ag_hooks {
                        let Some(ag_cmd) = ag_hook.get("command").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        if hook_script_name(ag_cmd) != Some(script_name) {
                            continue;
                        }
                        matched_command = true;
                        if let Some(rel_exec) = ag_cmd.split_whitespace().next() {
                            let exec_path = agents_dir.join(rel_exec);
                            match std::fs::metadata(&exec_path) {
                                Ok(meta) if meta.permissions().mode() & 0o111 != 0 => {}
                                Ok(_) => problems.push(format!(
                                    ".agents/hooks.json command `{rel_exec}` for `{script_name}` is not executable"
                                )),
                                Err(_) => problems.push(format!(
                                    ".agents/hooks.json command `{rel_exec}` for `{script_name}` does not exist under .agents/"
                                )),
                            }
                        }
                        for &req in &required_tools {
                            if antigravity_matcher_covers(ag_matcher, req)
                                && !covered_tools.contains(&req)
                            {
                                covered_tools.push(req);
                            }
                        }
                    }
                }
            }

            if !matched_command {
                problems.push(format!(
                    "Claude PreToolUse hook `{script_name}` is not wired in .agents/hooks.json"
                ));
            } else {
                for &req in &required_tools {
                    if !covered_tools.contains(&req) {
                        problems.push(format!(
                            ".agents/hooks.json entry for `{script_name}` does not match `{req}` (required by Claude matcher `{claude_matcher}`)"
                        ));
                    }
                }
            }
        }
    }
    problems
}

#[test]
fn agent_client_bridge_matches_claude_hooks_and_mcp() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let claude_settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(".claude/settings.json")).unwrap())
            .unwrap();
    let agents_hooks: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(".agents/hooks.json")).unwrap())
            .unwrap();
    let mcp_json = std::fs::read_to_string(root.join(".mcp.json")).ok();
    let agents_mcp_json = std::fs::read_to_string(root.join(".agents/mcp_config.json")).ok();

    let problems = check_agent_client_bridge(
        &claude_settings,
        &agents_hooks,
        &root.join(".agents"),
        mcp_json.as_deref(),
        agents_mcp_json.as_deref(),
    );
    assert!(
        problems.is_empty(),
        "Antigravity `.agents/` bridge is out of sync with `.claude/settings.json` or `.mcp.json`:\n{}",
        problems.join("\n")
    );
}

#[test]
fn agent_client_bridge_catches_unwired_hooks_matchers_and_mcp_drift() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    // A fixed Claude configuration, so new real hooks do not change the counts below.
    let claude_settings = serde_json::json!({
        "hooks": { "PreToolUse": [
            {
                "matcher": "Write|Bash",
                "hooks": [{ "type": "command",
                    "command": "\"$CLAUDE_PROJECT_DIR\"/.claude/hooks/no-new-python.sh" }]
            },
            {
                "matcher": "Edit|Write|NotebookEdit|Bash",
                "hooks": [{ "type": "command",
                    "command": "\"$CLAUDE_PROJECT_DIR\"/.claude/hooks/no-edit-during-delivery.sh" }]
            }
        ] }
    });

    // Missing no-edit-during-delivery.sh (#327) and mismatched MCP config.
    let only_no_python = serde_json::json!({
        "no-new-python": {
            "PreToolUse": [{
                "matcher": "write_file|run_command",
                "hooks": [{ "type": "command", "command": "./hooks/no-new-python.sh" }]
            }]
        }
    });
    let problems = check_agent_client_bridge(
        &claude_settings,
        &only_no_python,
        &root.join(".agents"),
        Some("{\"mcpServers\":{\"a\":{}}}"),
        Some("{\"mcpServers\":{}}"),
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("no-edit-during-delivery.sh") && p.contains("not wired")),
        "{problems:?}"
    );
    assert!(
        problems.iter().any(|p| p.contains("mcp_config.json")),
        "{problems:?}"
    );

    // Wired hook that omits edit_file for Claude's Edit matcher.
    let missing_edit = serde_json::json!({
        "no-new-python": {
            "PreToolUse": [{
                "matcher": "write_file|run_command",
                "hooks": [{ "type": "command", "command": "./hooks/no-new-python.sh" }]
            }]
        },
        "no-edit-during-delivery": {
            "PreToolUse": [{
                "matcher": "write_file|run_command",
                "hooks": [{ "type": "command", "command": "./hooks/no-edit-during-delivery.sh" }]
            }]
        }
    });
    let matcher_problems = check_agent_client_bridge(
        &claude_settings,
        &missing_edit,
        &root.join(".agents"),
        None,
        None,
    );
    assert_eq!(
        matcher_problems.len(),
        1,
        "expected only missing edit_file problem: {matcher_problems:?}"
    );
    assert!(
        matcher_problems[0].contains("edit_file"),
        "{matcher_problems:?}"
    );

    // A script whose name merely contains the Claude hook's name does not wire it.
    let lookalike = serde_json::json!({
        "no-new-python": {
            "PreToolUse": [{
                "matcher": "write_file|run_command",
                "hooks": [{ "type": "command", "command": "./hooks/no-new-python.sh" }]
            }]
        },
        "lookalike": {
            "PreToolUse": [{
                "matcher": "edit_file|write_file|run_command",
                "hooks": [{ "type": "command", "command": "./hooks/old-no-edit-during-delivery.sh" }]
            }]
        }
    });
    let lookalike_problems = check_agent_client_bridge(
        &claude_settings,
        &lookalike,
        &root.join(".agents"),
        None,
        None,
    );
    assert!(
        lookalike_problems
            .iter()
            .any(|p| p.contains("no-edit-during-delivery.sh") && p.contains("not wired")),
        "{lookalike_problems:?}"
    );
}
