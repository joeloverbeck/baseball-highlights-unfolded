//! Guardrail for migrated native smoke routes (#197 retro): every unguarded frame
//! or pixel wait in a migrated route module must carry an adjacent `// Exempt:`
//! comment stating why it needs no pre-input frame.
use std::{fs, path::Path};

/// Migrated route modules whose post-input waits are all guarded (#174, #197).
/// Add modules here as the remaining routes in #174 are migrated.
const MIGRATED_ROUTES: &[&str] = &[
    "tools/src/full_market.rs",
    "tools/src/game_one.rs",
    "tools/src/game_one/earned.rs",
    "tools/src/game_one/extra.rs",
    "tools/src/game_one/late.rs",
    "tools/src/game_one/opening.rs",
    "tools/src/game_one/save.rs",
    "tools/src/glove.rs",
    "tools/src/pinch_hit.rs",
    "tools/src/stadium.rs",
];

/// Call patterns that wait on frames or pixels without taking a `before` frame.
const UNGUARDED_CALLS: &[&str] = &[
    ".capture(",
    ".capture_until(",
    ".capture_running(",
    ".capture_settled(",
    ".settled_help(",
    "wait_checked(",
];

/// `window.take(...)` with arguments (as opposed to `Option::take()` or `Iterator::take(N)`).
fn is_window_take(trimmed: &str) -> bool {
    let Some((_, after)) = trimmed.split_once(".take(") else {
        return false;
    };
    if after.starts_with(')') {
        return false;
    }
    if let Some((arg, _)) = after.split_once(')')
        && !arg.is_empty()
        && arg.chars().all(|c| c.is_ascii_digit())
    {
        return false;
    }
    true
}

/// An unguarded `capture_when` / `try_capture_until` call passing `None` as `before`.
fn is_unguarded_capture_when(lines: &[&str], index: usize) -> bool {
    let line = lines[index].trim();
    if !(line.contains("capture_when(") || line.contains("try_capture_until(")) {
        return false;
    }
    let window = lines[index..(index + 5).min(lines.len())].join(" ");
    window.contains(", None,") || window.contains(", None)")
}

/// A `wait_for(` call whose closure grabs a frame rather than polling a save file.
fn is_frame_wait_for(lines: &[&str], index: usize) -> bool {
    let line = lines[index].trim();
    if !line.contains("wait_for(") {
        return false;
    }
    let body = lines[index..(index + 6).min(lines.len())].join(" ");
    body.contains("frame(") || body.contains(".frame(")
}

/// Thin wrapper method definitions that intentionally delegate to an unguarded wait.
fn is_helper_definition(lines: &[&str], index: usize) -> bool {
    let start = index.saturating_sub(10);
    lines[start..=index].iter().any(|line| {
        let trimmed = line.trim();
        trimmed.starts_with("fn capture(")
            || trimmed.starts_with("pub fn capture(")
            || trimmed.starts_with("fn take(")
            || trimmed.starts_with("fn settled_help(")
            || trimmed.starts_with("pub fn capture_within(")
            || trimmed.starts_with("let capture =")
    })
}

/// Whether `// Exempt:` appears in the contiguous comments/lines right before `index`.
fn has_exemption(lines: &[&str], index: usize) -> bool {
    let start = index.saturating_sub(6);
    lines[start..=index]
        .iter()
        .any(|line| line.contains("// Exempt:"))
}

/// Return `path:line: code` for every unguarded frame/pixel wait lacking `// Exempt:`.
fn find_unguarded(path: &str, source: &str) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut violations = Vec::new();
    for (index, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.starts_with("//") || trimmed.starts_with("fn ") || trimmed.starts_with("pub fn ")
        {
            continue;
        }
        let unguarded = UNGUARDED_CALLS.iter().any(|call| trimmed.contains(call))
            || is_window_take(trimmed)
            || is_unguarded_capture_when(&lines, index)
            || is_frame_wait_for(&lines, index);
        if !unguarded || is_helper_definition(&lines, index) || has_exemption(&lines, index) {
            continue;
        }
        violations.push(format!("{path}:{}: {trimmed}", index + 1));
    }
    violations
}

#[test]
fn migrated_routes_guard_or_exempt_every_frame_wait() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tools crate sits inside repo root");
    let mut violations = Vec::new();
    for relative in MIGRATED_ROUTES {
        let content = fs::read_to_string(root.join(relative))
            .unwrap_or_else(|error| panic!("cannot read {relative}: {error}"));
        violations.extend(find_unguarded(relative, &content));
    }
    assert!(
        violations.is_empty(),
        "Unguarded frame/pixel waits without `// Exempt:`:\n{}",
        violations.join("\n")
    );
}

#[test]
fn unguarded_waits_without_exempt_are_caught_and_exempt_or_save_waits_pass() {
    let bad = "\
fn demo() {
    let waiting = wait::wait_checked(\"waiting\", TIMEOUT, || {
        Ok(Ok(window.desktop.frame(size)?))
    })?;
    window.capture(\"after-click\", PARTS)?;
    let _ = window.take(\"custom\", |img| check(img))?;
}
";
    let found = find_unguarded("sample.rs", bad);
    assert_eq!(
        found,
        vec![
            "sample.rs:2: let waiting = wait::wait_checked(\"waiting\", TIMEOUT, || {",
            "sample.rs:5: window.capture(\"after-click\", PARTS)?;",
            "sample.rs:6: let _ = window.take(\"custom\", |img| check(img))?;",
        ]
    );

    let good = "\
fn demo() {
    // Exempt: first render of a fresh window.
    window.capture(\"opening\", PARTS)?;
    let prior = before.take();
    let _first_two: Vec<_> = items.iter().take(2).collect();
    wait::wait_for(\"save matches\", TIMEOUT, || {
        Ok((fs::read(save)? == expected).then_some(()))
    })?;
    window.capture_after(\"clicked\", PARTS, || click())?;
}
";
    assert!(find_unguarded("sample.rs", good).is_empty());
}

#[test]
fn route_waits_do_not_hand_roll_settled_closures_that_bypass_before_refusal() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tools crate sits inside repo root");
    let mut violations = Vec::new();
    for relative in MIGRATED_ROUTES {
        let content = fs::read_to_string(root.join(relative))
            .unwrap_or_else(|error| panic!("cannot read {relative}: {error}"));
        for (index, raw) in content.lines().enumerate() {
            let trimmed = raw.trim();
            if !trimmed.starts_with("//") && trimmed.contains("Some(\"settled\")") {
                violations.push(format!("{relative}:{}: {trimmed}", index + 1));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "Hand-rolled Some(\"settled\") closures bypass before-frame refusal; use wait::capture_settled_within:\n{}",
        violations.join("\n")
    );
}
