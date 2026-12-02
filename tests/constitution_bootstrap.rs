//! `ADOPT-1` requires `CLAUDE.md` to carry the adopted constitution's exact bootstrap
//! block, changing only the `Adopted modules:` line to match the modules copied into
//! `docs/principles/`, and requires `AGENTS.md` to remain a symlink to `CLAUDE.md`
//! (#192 retro).
use std::{collections::BTreeSet, fs, path::Path};

const BEGIN_PREFIX: &str = "<!-- BEGIN PRINCIPLES-FOR-REPOS BOOTSTRAP ";
const END_PREFIX: &str = "<!-- END PRINCIPLES-FOR-REPOS BOOTSTRAP ";
const ADOPTED_PREFIX: &str = "Adopted modules: ";

fn extract_bootstrap(text: &str) -> Result<Vec<&str>, String> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.starts_with(BEGIN_PREFIX))
        .ok_or_else(|| "missing BEGIN bootstrap marker".to_owned())?;
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.starts_with(END_PREFIX))
        .map(|offset| start + 1 + offset)
        .ok_or_else(|| "missing END bootstrap marker".to_owned())?;
    Ok(lines[start..=end].to_vec())
}

fn parse_adopted_modules(line: &str) -> Result<BTreeSet<String>, String> {
    let rest = line
        .strip_prefix(ADOPTED_PREFIX)
        .ok_or_else(|| format!("expected `{ADOPTED_PREFIX}` line, got: {line}"))?;
    let rest = rest
        .strip_suffix('.')
        .ok_or_else(|| format!("`Adopted modules:` line must end with `.`: {line}"))?;
    if rest == "none" {
        return Ok(BTreeSet::new());
    }
    let mut modules = BTreeSet::new();
    for item in rest.split(", ") {
        let name = item
            .strip_prefix('`')
            .and_then(|s| s.strip_suffix('`'))
            .ok_or_else(|| format!("module entry must be backtick-delimited: {item}"))?;
        if !modules.insert(name.to_owned()) {
            return Err(format!("duplicate adopted module: {name}"));
        }
    }
    Ok(modules)
}

fn verify_bootstrap(core_text: &str, claude_text: &str) -> Result<BTreeSet<String>, String> {
    let core = extract_bootstrap(core_text)?;
    let claude = extract_bootstrap(claude_text)?;
    if core.len() != claude.len() {
        return Err(format!(
            "bootstrap line count differs: core has {}, CLAUDE.md has {}",
            core.len(),
            claude.len()
        ));
    }
    let mut adopted = None;
    for (index, (core_line, claude_line)) in core.iter().zip(claude.iter()).enumerate() {
        if core_line.starts_with(ADOPTED_PREFIX) && claude_line.starts_with(ADOPTED_PREFIX) {
            adopted = Some(parse_adopted_modules(claude_line)?);
        } else if core_line != claude_line {
            return Err(format!(
                "bootstrap mismatch at line {}:\n  core:      {core_line}\n  CLAUDE.md: {claude_line}",
                index + 1
            ));
        }
    }
    adopted.ok_or_else(|| "missing `Adopted modules:` line in bootstrap".to_owned())
}

#[test]
fn claude_md_bootstrap_matches_adopted_core_and_modules() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core_text =
        fs::read_to_string(root.join("docs/principles/principles-for-repos.md")).unwrap();
    let claude_text = fs::read_to_string(root.join("CLAUDE.md")).unwrap();

    let declared = verify_bootstrap(&core_text, &claude_text).unwrap();

    let mut present = BTreeSet::new();
    for entry in fs::read_dir(root.join("docs/principles")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".md") && name != "principles-for-repos.md" {
            present.insert(name);
        }
    }
    assert_eq!(
        declared, present,
        "`Adopted modules:` in CLAUDE.md must match the modules in docs/principles/"
    );
}

#[test]
fn agents_md_is_a_symlink_to_claude_md() {
    let agents = Path::new(env!("CARGO_MANIFEST_DIR")).join("AGENTS.md");
    let metadata = fs::symlink_metadata(&agents).unwrap();
    assert!(
        metadata.file_type().is_symlink(),
        "AGENTS.md must be a symlink to CLAUDE.md"
    );
    assert_eq!(fs::read_link(&agents).unwrap(), Path::new("CLAUDE.md"));
}

#[test]
fn bootstrap_check_rejects_stray_edits_and_accepts_only_adopted_modules_parameter() {
    let core = "\
<!-- BEGIN PRINCIPLES-FOR-REPOS BOOTSTRAP 2026-11-28.1 -->
Adopted modules: `a.md`, `b.md`.
Reasonable doubt fires a trigger.
<!-- END PRINCIPLES-FOR-REPOS BOOTSTRAP 2026-11-28.1 -->";

    let valid = "\
<!-- BEGIN PRINCIPLES-FOR-REPOS BOOTSTRAP 2026-11-28.1 -->
Adopted modules: `a.md`.
Reasonable doubt fires a trigger.
<!-- END PRINCIPLES-FOR-REPOS BOOTSTRAP 2026-11-28.1 -->";
    assert_eq!(
        verify_bootstrap(core, valid).unwrap(),
        BTreeSet::from(["a.md".to_owned()])
    );

    let none = "\
<!-- BEGIN PRINCIPLES-FOR-REPOS BOOTSTRAP 2026-11-28.1 -->
Adopted modules: none.
Reasonable doubt fires a trigger.
<!-- END PRINCIPLES-FOR-REPOS BOOTSTRAP 2026-11-28.1 -->";
    assert!(verify_bootstrap(core, none).unwrap().is_empty());

    let drifted = "\
<!-- BEGIN PRINCIPLES-FOR-REPOS BOOTSTRAP 2026-11-28.1 -->
Adopted modules: `a.md`.
Extra note. Reasonable doubt fires a trigger.
<!-- END PRINCIPLES-FOR-REPOS BOOTSTRAP 2026-11-28.1 -->";
    assert!(verify_bootstrap(core, drifted).is_err());
}
