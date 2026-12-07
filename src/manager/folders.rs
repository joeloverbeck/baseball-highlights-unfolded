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
}
