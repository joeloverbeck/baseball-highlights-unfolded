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
