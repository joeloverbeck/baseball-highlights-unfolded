//! Isolated Codex / Claude Code working folders and client installation for the
//! opposing manager's two independent roles: `choice` and `talk` (#266).
//!
//! Each role gets its own client binary directory (`<role>/bin/<client>`), its own
//! Codex folder (`<role>/codex/`), and its own Claude Code folder (`<role>/claude-code/`),
//! written via `unfolded_agent_players::folder::{Folders, install, CODEX_WAIT}`.

use serde_json::{Value, json};
use std::{
    ffi::OsStr,
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};
use unfolded_agent_players::folder::{self, CODEX_WAIT, Folders};

/// Installed choice-role client binary name.
pub const CHOICE_CLIENT: &str = "baseball-manager-choice";

/// Installed public-talk-role client binary name.
pub const TALK_CLIENT: &str = "baseball-manager-talk";

const NOTES: &str = "notes";
const CLAUDE_FILES: &[&str] = &["CLAUDE.md", ".claude/settings.json"];
const CODEX_FILES: &[&str] = &[
    "AGENTS.md",
    ".codex/config.toml",
    ".codex/rules/player.rules",
];

/// Paths for both isolated opposing-manager roles under one root directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerFolders {
    root: PathBuf,
}

impl ManagerFolders {
    pub fn at(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    /// Default per-user manager root:
    /// `${XDG_DATA_HOME:-$HOME/.local/share}/baseball-highlights-unfolded/manager`.
    pub fn default_root() -> Result<Self, String> {
        let env_path = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let data = env_path("XDG_DATA_HOME")
            .or_else(|| env_path("HOME").map(|home| home.join(".local/share")))
            .ok_or_else(|| {
                "Set HOME or XDG_DATA_HOME, or supply --manager-dir DIRECTORY.".to_owned()
            })?;
        Ok(Self::at(
            data.join("baseball-highlights-unfolded").join("manager"),
        ))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn choice_dir(&self) -> PathBuf {
        self.root.join("choice")
    }

    pub fn choice_client(&self) -> PathBuf {
        self.choice_dir().join("bin").join(CHOICE_CLIENT)
    }

    pub fn choice_codex(&self) -> PathBuf {
        self.choice_dir().join("codex")
    }

    pub fn choice_claude_code(&self) -> PathBuf {
        self.choice_dir().join("claude-code")
    }

    pub fn talk_dir(&self) -> PathBuf {
        self.root.join("talk")
    }

    pub fn talk_client(&self) -> PathBuf {
        self.talk_dir().join("bin").join(TALK_CLIENT)
    }

    pub fn talk_codex(&self) -> PathBuf {
        self.talk_dir().join("codex")
    }

    pub fn talk_claude_code(&self) -> PathBuf {
        self.talk_dir().join("claude-code")
    }

    /// Choice-role instructions with the installed client path and `CODEX_WAIT` substituted.
    pub fn choice_instructions(&self) -> String {
        include_str!("../../docs/manager-choice-instructions.md")
            .replace(CHOICE_CLIENT, &self.choice_client().display().to_string())
            .replace("{CODEX_WAIT}", CODEX_WAIT)
    }

    /// Public-talk-role instructions with the installed client path and `CODEX_WAIT` substituted.
    pub fn talk_instructions(&self) -> String {
        include_str!("../../docs/manager-talk-instructions.md")
            .replace(TALK_CLIENT, &self.talk_client().display().to_string())
            .replace("{CODEX_WAIT}", CODEX_WAIT)
    }

    /// Install both client binaries and write both isolated role folders.
    ///
    /// Both roles' paths, built binaries, deny rules, and foreign-file checks are
    /// validated BEFORE either role is written or either binary is installed.
    pub fn install(&self, built_choice: &Path, built_talk: &Path) -> Result<(), String> {
        let mut common_deny = Vec::new();
        for dir in default_save_dirs() {
            common_deny.push(unreadable(&dir)?);
        }
        common_deny.push(unreadable(&checkout())?);

        let mut choice_deny = common_deny.clone();
        choice_deny.push(unreadable(&self.talk_dir())?);
        let mut talk_deny = common_deny;
        talk_deny.push(unreadable(&self.choice_dir())?);

        let choice_claude = self.choice_claude_code();
        let choice_codex = self.choice_codex();
        let choice_client = self.choice_client();
        let talk_claude = self.talk_claude_code();
        let talk_codex = self.talk_codex();
        let talk_client = self.talk_client();

        // Preflight BOTH roles completely before writing either role.
        preflight_role(
            "choice",
            &choice_claude,
            &choice_codex,
            &choice_client,
            built_choice,
        )?;
        preflight_role("talk", &talk_claude, &talk_codex, &talk_client, built_talk)?;

        Folders {
            claude_code: &choice_claude,
            codex: &choice_codex,
            client: &choice_client,
            instructions: &self.choice_instructions(),
        }
        .write()
        .map_err(|error| format!("Could not write choice manager folders: {error}"))?;
        deny_reading(&choice_claude, &choice_deny)?;
        folder::install(built_choice, &choice_client)
            .map_err(|error| format!("Could not install {CHOICE_CLIENT}: {error}"))?;

        Folders {
            claude_code: &talk_claude,
            codex: &talk_codex,
            client: &talk_client,
            instructions: &self.talk_instructions(),
        }
        .write()
        .map_err(|error| format!("Could not write talk manager folders: {error}"))?;
        deny_reading(&talk_claude, &talk_deny)?;
        folder::install(built_talk, &talk_client)
            .map_err(|error| format!("Could not install {TALK_CLIENT}: {error}"))?;

        Ok(())
    }

    /// Add Claude Code `Read(...)` deny rules for a custom `--save` path to both
    /// installed Claude Code role folders, preserving the save/hidden-information
    /// boundary outside the default state directory and repository checkout.
    pub fn scope_save_path(&self, save_path: &Path) -> Result<(), String> {
        let rules = self.save_deny_rules(save_path)?;
        for claude_dir in [self.choice_claude_code(), self.talk_claude_code()] {
            let settings_path = claude_dir.join(".claude/settings.json");
            match fs::symlink_metadata(&settings_path) {
                Ok(meta) if meta.is_file() => deny_reading(&claude_dir, &rules)?,
                Ok(_) => {
                    return Err(format!(
                        "{} is not a regular file; inspect and remove it before reinstalling manager folders.",
                        settings_path.display()
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!(
                        "Could not inspect {}: {error}",
                        settings_path.display()
                    ));
                }
            }
        }
        Ok(())
    }

    /// Build deduplicated Claude Code `Read(...)` deny rules for `save_path` and its
    /// companion/backup sidecars.
    pub fn save_deny_rules(&self, save_path: &Path) -> Result<Vec<String>, String> {
        let abs_save = normalize_absolute(save_path)?;
        let abs_root = normalize_absolute(&self.root)?;
        let canon_root = fs::canonicalize(&abs_root).ok();

        let mut rules = Vec::new();
        push_save_deny_rules(&abs_save, &abs_root, canon_root.as_deref(), &mut rules)?;

        if let (Some(parent), Some(file_name)) = (abs_save.parent(), abs_save.file_name())
            && let Ok(canon_parent) = fs::canonicalize(parent)
            && canon_parent != parent
        {
            let canon_save = canon_parent.join(file_name);
            push_save_deny_rules(&canon_save, &abs_root, canon_root.as_deref(), &mut rules)?;
        }
        Ok(rules)
    }
}

fn preflight_role(
    role: &str,
    claude_code: &Path,
    codex: &Path,
    client: &Path,
    built: &Path,
) -> Result<(), String> {
    check_plain_path(client)?;
    check_plain_path(claude_code)?;
    check_plain_path(codex)?;
    if !built.is_file() {
        return Err(format!(
            "Built {role} client binary {} does not exist or is not a file.",
            built.display()
        ));
    }
    check_owned_folder(claude_code, CLAUDE_FILES)
        .map_err(|error| format!("Could not write {role} manager folders: {error}"))?;
    check_owned_folder(codex, CODEX_FILES)
        .map_err(|error| format!("Could not write {role} manager folders: {error}"))?;
    Ok(())
}

fn check_owned_folder(folder: &Path, expected: &[&str]) -> Result<(), String> {
    match fs::symlink_metadata(folder) {
        Ok(found) if found.is_dir() => {}
        Ok(_) => {
            return Err(format!(
                "{} is not part of a player's folder and could change what a session may do: look at it, then remove it",
                folder.display()
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("{}: {error}", folder.display())),
    }
    let mut left = vec![PathBuf::new()];
    while let Some(within) = left.pop() {
        let directory = folder.join(&within);
        for entry in
            fs::read_dir(&directory).map_err(|error| format!("{}: {error}", directory.display()))?
        {
            let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
            let path = within.join(entry.file_name());
            let kind = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", entry.path().display()))?;
            if kind.is_dir() {
                left.push(path);
                continue;
            }
            let ours = kind.is_file()
                && (within == Path::new(NOTES) && is_note(&entry.file_name())
                    || expected.iter().any(|name| Path::new(name) == path));
            if !ours {
                return Err(format!(
                    "{} is not part of a player's folder and could change what a session may do: look at it, then remove it",
                    entry.path().display()
                ));
            }
        }
    }
    Ok(())
}

fn is_note(name: &OsStr) -> bool {
    let lower = name.to_string_lossy().to_lowercase();
    ![".", "claude", "agents"]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

fn deny_reading(claude_code: &Path, rules: &[String]) -> Result<(), String> {
    let path = claude_code.join(".claude/settings.json");
    let bytes =
        fs::read(&path).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let mut settings: Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Could not parse {}: {error}", path.display()))?;
    let deny = settings
        .pointer_mut("/permissions/deny")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| format!("{} has no /permissions/deny array", path.display()))?;
    for rule in rules {
        let entry = json!(rule);
        if !deny.contains(&entry) {
            deny.push(entry);
        }
    }
    fs::remove_file(&path)
        .map_err(|error| format!("Could not replace {}: {error}", path.display()))?;
    let mut file = fs::File::create_new(&path)
        .map_err(|error| format!("Could not recreate {}: {error}", path.display()))?;
    writeln!(file, "{settings:#}")
        .map_err(|error| format!("Could not write {}: {error}", path.display()))
}

fn check_plain_path(directory: &Path) -> Result<&str, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    match directory.to_str() {
        Some(path)
            if directory.is_absolute()
                && !directory
                    .components()
                    .any(|part| part == Component::ParentDir)
                && path.chars().all(plain) =>
        {
            Ok(path)
        }
        _ => Err(format!(
            "{} must be an absolute path of ASCII letters, digits, \"/\", \".\", \"_\" and \"-\" only, without \"..\"",
            directory.display()
        )),
    }
}

fn unreadable(directory: &Path) -> Result<String, String> {
    let path = check_plain_path(directory)?;
    Ok(format!("Read(/{path}/**)"))
}

fn normalize_absolute(path: &Path) -> Result<PathBuf, String> {
    let combined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| format!("Could not determine current directory: {error}"))?
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for component in combined.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(Path::new("/")),
            Component::CurDir => {}
            Component::ParentDir => {
                if normalized.parent().is_some() {
                    normalized.pop();
                }
            }
            Component::Normal(segment) => normalized.push(segment),
        }
    }
    Ok(normalized)
}

fn check_read_rule_path(path: &Path) -> Result<&str, String> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "/._- ".contains(c);
    let Some(text) = path.to_str() else {
        return Err(format!(
            "Custom --save path {} must be valid UTF-8 so Claude Code read-deny settings can scope it.",
            path.display()
        ));
    };
    let clean_components = path.components().all(|component| match component {
        Component::RootDir => true,
        Component::Normal(seg) => seg
            .to_str()
            .is_some_and(|s| !s.is_empty() && !s.starts_with(' ') && !s.ends_with(' ')),
        _ => false,
    });
    if path.is_absolute() && !text.contains("//") && clean_components && text.chars().all(allowed) {
        Ok(text)
    } else {
        Err(format!(
            "Custom --save path {} contains characters that Claude Code Read(...) rules treat specially; use an absolute path with ASCII letters, digits, spaces, \"/\", \".\", \"_\", and \"-\" only.",
            path.display()
        ))
    }
}

fn is_safe_dir_deny(dir: &Path, abs_root: &Path, canon_root: Option<&Path>) -> bool {
    if dir == Path::new("/") || dir == Path::new("/tmp") || dir == Path::new("/var/tmp") {
        return false;
    }
    if abs_root.starts_with(dir) || canon_root.is_some_and(|root| root.starts_with(dir)) {
        return false;
    }
    for env_var in ["HOME", "TMPDIR"] {
        if let Some(val) = std::env::var_os(env_var)
            && let Ok(env_dir) = normalize_absolute(Path::new(&val))
            && dir == env_dir
        {
            return false;
        }
    }
    true
}

fn push_unique(rules: &mut Vec<String>, rule: String) {
    if !rules.contains(&rule) {
        rules.push(rule);
    }
}

fn push_save_deny_rules(
    abs_save: &Path,
    abs_root: &Path,
    canon_root: Option<&Path>,
    rules: &mut Vec<String>,
) -> Result<(), String> {
    if abs_save.starts_with(abs_root) || canon_root.is_some_and(|root| abs_save.starts_with(root)) {
        return Err(format!(
            "Custom --save path {} must not be inside the manager folder {}.",
            abs_save.display(),
            abs_root.display()
        ));
    }
    let parent = abs_save.parent().ok_or_else(|| {
        format!(
            "Custom --save path {} must name a file inside a directory.",
            abs_save.display()
        )
    })?;
    if is_safe_dir_deny(parent, abs_root, canon_root) {
        let dir_str = check_read_rule_path(parent)?;
        push_unique(rules, format!("Read(/{dir_str}/**)"));
    } else {
        let file_str = check_read_rule_path(abs_save)?;
        push_unique(rules, format!("Read(/{file_str})"));
        push_unique(rules, format!("Read(/{file_str}.*)"));
    }
    Ok(())
}

fn default_save_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let env_path = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(state) = env_path("XDG_STATE_HOME") {
        dirs.push(state.join("baseball-highlights-unfolded"));
    }
    if let Some(home) = env_path("HOME") {
        let default_state = home.join(".local/state/baseball-highlights-unfolded");
        if !dirs.contains(&default_state) {
            dirs.push(default_state);
        }
    }
    dirs
}

/// The checkout this was built from or, for a worktree inside one, the checkout that holds
/// it: saves and captures of either lie there.
fn checkout() -> PathBuf {
    let built = Path::new(env!("CARGO_MANIFEST_DIR"));
    built
        .ancestors()
        .find(|directory| directory.join(".git").is_dir())
        .unwrap_or(built)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_accepts_plain_absolute_paths_and_refuses_unsafe_ones() {
        assert_eq!(
            unreadable(Path::new("/home/a-b/src/baseball_1.0")).unwrap(),
            "Read(//home/a-b/src/baseball_1.0/**)"
        );
        for bad in [
            "relative/path",
            "/home/a b",
            "/home/*",
            "/home/[a]",
            "/home/a)",
            "/home/../etc",
            "/home/ñ",
        ] {
            assert!(unreadable(Path::new(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn checkout_resolves_to_existing_directory() {
        let dir = checkout();
        assert!(
            dir.is_dir(),
            "checkout {} must be a directory",
            dir.display()
        );
    }

    #[test]
    fn scope_save_path_adds_read_denies_for_dedicated_dirs_spaces_and_shared_roots() {
        let dir = tempfile::tempdir().unwrap();
        let fake_choice = dir.path().join("built-choice");
        let fake_talk = dir.path().join("built-talk");
        fs::write(&fake_choice, b"#!/bin/sh\necho choice\n").unwrap();
        fs::write(&fake_talk, b"#!/bin/sh\necho talk\n").unwrap();

        let root = dir.path().join("mgr");
        let folders = ManagerFolders::at(&root);
        folders.install(&fake_choice, &fake_talk).unwrap();

        // 1. Dedicated custom save directory (with spaces in both dir and filename).
        let spaced_dir = dir.path().join("my custom saves");
        fs::create_dir_all(&spaced_dir).unwrap();
        let spaced_save = spaced_dir.join("series 1.json");
        folders.scope_save_path(&spaced_save).unwrap();

        // 2. Save directly in an ancestor of the manager root (or /tmp) denies only the
        //    save file family so Claude Code keeps access to its own folder and temp outputs.
        let sibling_root_save = dir.path().join("top series.json");
        folders.scope_save_path(&sibling_root_save).unwrap();

        let tmp_save = PathBuf::from("/tmp/direct-series.json");
        folders.scope_save_path(&tmp_save).unwrap();

        // Calling scope_save_path again is idempotent (no duplicate entries).
        folders.scope_save_path(&spaced_save).unwrap();

        for (role_dir, sibling_dir) in [
            (folders.choice_claude_code(), folders.talk_dir()),
            (folders.talk_claude_code(), folders.choice_dir()),
        ] {
            let settings: Value =
                serde_json::from_slice(&fs::read(role_dir.join(".claude/settings.json")).unwrap())
                    .unwrap();
            let deny: Vec<&str> = settings["permissions"]["deny"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();

            let expected_spaced = format!("Read(/{}/**)", spaced_dir.display());
            assert_eq!(
                deny.iter().filter(|&&r| r == expected_spaced).count(),
                1,
                "expected single spaced custom save dir deny {expected_spaced} in {deny:#?}"
            );
            assert!(
                deny.contains(&format!("Read(/{})", sibling_root_save.display()).as_str()),
                "expected file-level deny for save in ancestor dir: {deny:#?}"
            );
            assert!(
                deny.contains(&format!("Read(/{}.*)", sibling_root_save.display()).as_str()),
                "expected sidecar deny for save in ancestor dir: {deny:#?}"
            );
            assert!(
                !deny.contains(&format!("Read(/{}/**)", dir.path().display()).as_str()),
                "must NOT deny ancestor of manager folder: {deny:#?}"
            );
            assert!(
                !deny.contains(&"Read(//tmp/**)"),
                "must NOT deny all of /tmp: {deny:#?}"
            );
            assert!(deny.contains(&"Read(//tmp/direct-series.json)"));
            assert!(deny.contains(&"Read(//tmp/direct-series.json.*)"));
            assert!(
                deny.contains(&format!("Read(/{}/**)", sibling_dir.display()).as_str()),
                "expected sibling role deny rule in {deny:#?}"
            );
        }

        // 3. Unsafe glob/rule metacharacters or saves inside manager folder are refused.
        for bad in [
            dir.path().join("bad[1]/series.json"),
            dir.path().join("bad(1)/series.json"),
            dir.path().join("bad*/series.json"),
            folders.choice_claude_code().join("series.json"),
            folders.talk_dir().join("series.json"),
        ] {
            assert!(
                folders.scope_save_path(&bad).is_err(),
                "expected refusal for {}",
                bad.display()
            );
        }
    }
}
