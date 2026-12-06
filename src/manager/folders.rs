//! Isolated Codex / Claude Code working folders and client installation for the
//! opposing manager's two independent roles: `choice` and `talk` (#266).
//!
//! Each role gets its own client binary directory (`<role>/bin/<client>`), its own
//! Codex folder (`<role>/codex/`), and its own Claude Code folder (`<role>/claude-code/`),
//! written via `unfolded_agent_players::folder::{Folders, install, CODEX_WAIT}`.

use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use unfolded_agent_players::folder::{self, CODEX_WAIT, Folders};

/// Installed choice-role client binary name.
pub const CHOICE_CLIENT: &str = "baseball-manager-choice";

/// Installed public-talk-role client binary name.
pub const TALK_CLIENT: &str = "baseball-manager-talk";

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
    /// Foreign files outside `notes/` in either folder are refused before writing.
    pub fn install(&self, built_choice: &Path, built_talk: &Path) -> Result<(), String> {
        let mut common_deny = Vec::new();
        for dir in default_save_dirs() {
            if let Ok(rule) = unreadable(&dir) {
                common_deny.push(rule);
            }
        }
        if let Ok(rule) = unreadable(&checkout()) {
            common_deny.push(rule);
        }

        let mut choice_deny = common_deny.clone();
        choice_deny.push(unreadable(&self.talk_dir())?);
        let mut talk_deny = common_deny;
        talk_deny.push(unreadable(&self.choice_dir())?);

        Folders {
            claude_code: &self.choice_claude_code(),
            codex: &self.choice_codex(),
            client: &self.choice_client(),
            instructions: &self.choice_instructions(),
        }
        .write()
        .map_err(|error| format!("Could not write choice manager folders: {error}"))?;
        deny_reading(&self.choice_claude_code(), &choice_deny)?;
        folder::install(built_choice, &self.choice_client())
            .map_err(|error| format!("Could not install {CHOICE_CLIENT}: {error}"))?;

        Folders {
            claude_code: &self.talk_claude_code(),
            codex: &self.talk_codex(),
            client: &self.talk_client(),
            instructions: &self.talk_instructions(),
        }
        .write()
        .map_err(|error| format!("Could not write talk manager folders: {error}"))?;
        deny_reading(&self.talk_claude_code(), &talk_deny)?;
        folder::install(built_talk, &self.talk_client())
            .map_err(|error| format!("Could not install {TALK_CLIENT}: {error}"))?;

        Ok(())
    }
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

fn unreadable(directory: &Path) -> Result<String, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    match directory.to_str() {
        Some(path) if directory.is_absolute() && path.chars().all(plain) => {
            Ok(format!("Read(/{path}/**)"))
        }
        _ => Err(format!(
            "{} must be an absolute path of ASCII letters, digits, \"/\", \".\", \"_\" and \"-\" only",
            directory.display()
        )),
    }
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

fn checkout() -> PathBuf {
    let built = Path::new(env!("CARGO_MANIFEST_DIR"));
    built
        .ancestors()
        .find(|directory| directory.join(".git").exists())
        .unwrap_or(built)
        .to_owned()
}
