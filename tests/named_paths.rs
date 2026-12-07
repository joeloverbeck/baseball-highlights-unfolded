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
