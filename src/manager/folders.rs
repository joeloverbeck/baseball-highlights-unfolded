//! Isolated Codex / Claude Code working folders and client installation for the
//! opposing manager's two independent roles: `choice` and `talk` (#266).
//!
//! Each role gets its own client binary directory (`<role>/bin/<client>`), its own
//! Codex folder (`<role>/codex/`), and its own Claude Code folder (`<role>/claude-code/`),
//! written via `unfolded_agent_players::folder`.

use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};
use unfolded_agent_players::folder::{self, CODEX_WAIT, Folders, ReadDenial, Unwritten};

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
    /// Both roles' paths, built binaries, deny rules, and foreign-file checks are
    /// validated BEFORE either role is written or either binary is installed.
    pub fn install(&self, built_choice: &Path, built_talk: &Path) -> Result<(), String> {
        self.install_from(
            built_choice,
            built_talk,
            Path::new(env!("CARGO_MANIFEST_DIR")),
            &std::env::temp_dir(),
        )
    }

    fn install_from(
        &self,
        built_choice: &Path,
        built_talk: &Path,
        manifest_dir: &Path,
        temp_dir: &Path,
    ) -> Result<(), String> {
        let mut common_deny = default_save_dirs();
        common_deny.push(checkout_from(manifest_dir));

        let mut choice_deny = common_deny.clone();
        choice_deny.push(self.talk_dir());
        let mut talk_deny = common_deny;
        talk_deny.push(self.choice_dir());

        let choice_claude = self.choice_claude_code();
        let choice_codex = self.choice_codex();
        let choice_client = self.choice_client();
        let choice_instructions = self.choice_instructions();
        let talk_claude = self.talk_claude_code();
        let talk_codex = self.talk_codex();
        let talk_client = self.talk_client();
        let talk_instructions = self.talk_instructions();

        let choice_plan = Folders {
            claude_code: &choice_claude,
            codex: &choice_codex,
            client: &choice_client,
            instructions: &choice_instructions,
        }
        .deny_reading(&choice_deny)
        .with_temp_dir(temp_dir);
        let talk_plan = Folders {
            claude_code: &talk_claude,
            codex: &talk_codex,
            client: &talk_client,
            instructions: &talk_instructions,
        }
        .deny_reading(&talk_deny)
        .with_temp_dir(temp_dir);

        // Preflight BOTH roles completely before writing either role.
        choice_plan
            .check()
            .map_err(|error| format_install_error("choice", error))?;
        check_built_binary("choice", built_choice)?;
        talk_plan
            .check()
            .map_err(|error| format_install_error("talk", error))?;
        check_built_binary("talk", built_talk)?;

        choice_plan
            .write()
            .map_err(|error| format_install_error("choice", error))?;
        folder::install(built_choice, &choice_client)
            .map_err(|error| format!("Could not install {CHOICE_CLIENT}: {error}"))?;

        talk_plan
            .write()
            .map_err(|error| format_install_error("talk", error))?;
        folder::install(built_talk, &talk_client)
            .map_err(|error| format!("Could not install {TALK_CLIENT}: {error}"))?;

        Ok(())
    }

    /// Add Claude Code `Read(...)` deny rules for a custom `--save` path to both
    /// installed Claude Code role folders, preserving the save/hidden-information
    /// boundary outside the default state directory and repository checkout.
    pub fn scope_save_path(&self, save_path: &Path) -> Result<(), String> {
        self.scope_save_path_for(save_path, &std::env::temp_dir())
    }

    fn scope_save_path_for(&self, save_path: &Path, temp_dir: &Path) -> Result<(), String> {
        let owned = self.save_denials_for(save_path, temp_dir)?;
        let denials: Vec<ReadDenial<'_>> = owned.iter().map(OwnedDenial::as_denial).collect();
        for claude_dir in [self.choice_claude_code(), self.talk_claude_code()] {
            match folder::add_read_denials_with_temp(&claude_dir, &denials, temp_dir) {
                Ok(()) => {}
                Err(Unwritten::Failed(_, error)) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error @ Unwritten::Path(_)) => {
                    return Err(format_save_denial_error(save_path, error));
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(())
    }

    /// Validate that `save_path` (and its companion/backup sidecars) can be scoped into
    /// Claude Code read-denial rules before installing folders or opening a save.
    pub fn check_save_path(&self, save_path: &Path) -> Result<(), String> {
        self.save_denials_for(save_path, &std::env::temp_dir())
            .map(|_| ())
    }

    fn save_denials_for(
        &self,
        save_path: &Path,
        temp_dir: &Path,
    ) -> Result<Vec<OwnedDenial>, String> {
        let abs_save = normalize_absolute(save_path)?;
        let abs_root = normalize_absolute(&self.root)?;
        let canon_root = fs::canonicalize(&abs_root).ok();

        let mut denials = Vec::new();
        push_save_denials(
            &abs_save,
            &abs_root,
            canon_root.as_deref(),
            temp_dir,
            &mut denials,
        )?;

        if let (Some(parent), Some(file_name)) = (abs_save.parent(), abs_save.file_name())
            && let Ok(canon_parent) = fs::canonicalize(parent)
            && canon_parent != parent
        {
            let canon_save = canon_parent.join(file_name);
            push_save_denials(
                &canon_save,
                &abs_root,
                canon_root.as_deref(),
                temp_dir,
                &mut denials,
            )?;
        }
        Ok(denials)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum OwnedDenial {
    Directory(PathBuf),
    FileWithDotSuffixes(PathBuf),
}

impl OwnedDenial {
    fn as_denial(&self) -> ReadDenial<'_> {
        match self {
            Self::Directory(path) => ReadDenial::Directory(path),
            Self::FileWithDotSuffixes(path) => ReadDenial::FileWithDotSuffixes(path),
        }
    }
}

fn check_built_binary(role: &str, built: &Path) -> Result<(), String> {
    if !built.is_file() {
        return Err(format!(
            "Built {role} client binary {} does not exist or is not a file.",
            built.display()
        ));
    }
    Ok(())
}

fn format_install_error(role: &str, error: Unwritten) -> String {
    match error {
        Unwritten::CoversTempDir {
            directory,
            temp_dir,
        } => format!(
            "Temporary directory {} is inside protected directory {}. Set TMPDIR to a directory outside that tree and retry.",
            temp_dir.display(),
            directory.display()
        ),
        other => format!("Could not write {role} manager folders: {other}"),
    }
}

fn format_save_denial_error(fallback_path: &Path, error: Unwritten) -> String {
    match error {
        Unwritten::Path(path) => {
            if path.to_str().is_none() {
                format!(
                    "Custom save path {} must be valid UTF-8 so Claude Code read-deny settings can scope it.",
                    path.display()
                )
            } else {
                format!(
                    "Custom save path {} contains characters that Claude Code Read(...) rules treat specially; use an absolute path with ASCII letters, digits, spaces, \"/\", \".\", \"_\", and \"-\" only.",
                    path.display()
                )
            }
        }
        other => format!("Could not scope {}: {other}", fallback_path.display()),
    }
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

fn is_dedicated_save_dir(dir: &Path, abs_root: &Path, canon_root: Option<&Path>) -> bool {
    if dir == Path::new("/") || dir == Path::new("/tmp") || dir == Path::new("/var/tmp") {
        return false;
    }
    if abs_root.starts_with(dir) || canon_root.is_some_and(|root| root.starts_with(dir)) {
        return false;
    }
    let home = std::env::var_os("HOME").and_then(|path| normalize_absolute(Path::new(&path)).ok());
    home.as_deref() != Some(dir)
}

fn push_unique(denials: &mut Vec<OwnedDenial>, denial: OwnedDenial) {
    if !denials.contains(&denial) {
        denials.push(denial);
    }
}

fn push_save_denials(
    abs_save: &Path,
    abs_root: &Path,
    canon_root: Option<&Path>,
    temp_dir: &Path,
    denials: &mut Vec<OwnedDenial>,
) -> Result<(), String> {
    if abs_save.starts_with(abs_root) || canon_root.is_some_and(|root| abs_save.starts_with(root)) {
        return Err(format!(
            "Custom save path {} must not be inside the manager folder {}.",
            abs_save.display(),
            abs_root.display()
        ));
    }
    let parent = abs_save.parent().ok_or_else(|| {
        format!(
            "Custom save path {} must name a file inside a directory.",
            abs_save.display()
        )
    })?;
    if is_dedicated_save_dir(parent, abs_root, canon_root) {
        match folder::check_read_denials_with_temp(&[ReadDenial::Directory(parent)], temp_dir) {
            Ok(()) => {
                push_unique(denials, OwnedDenial::Directory(parent.to_owned()));
                return Ok(());
            }
            Err(Unwritten::CoversTempDir { .. }) => {}
            Err(error) => return Err(format_save_denial_error(parent, error)),
        }
    }
    folder::check_read_denials_with_temp(&[ReadDenial::FileWithDotSuffixes(abs_save)], temp_dir)
        .map_err(|error| format_save_denial_error(abs_save, error))?;
    push_unique(
        denials,
        OwnedDenial::FileWithDotSuffixes(abs_save.to_owned()),
    );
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

/// The checkout to deny for a package at `built`, the root of its checkout: `built`, or
/// the checkout that holds it when it is a linked worktree nested inside one. A source
/// copy without `.git` is its own checkout, whatever repository lies above it.
fn checkout_from(built: &Path) -> PathBuf {
    enclosing_worktree_checkout(built).unwrap_or_else(|| built.to_owned())
}

/// A worktree nested in its owning checkout shares that checkout's source protection.
fn enclosing_worktree_checkout(worktree: &Path) -> Option<PathBuf> {
    let marker = fs::read_to_string(worktree.join(".git")).ok()?;
    let git_dir = worktree.join(marker.trim_end().strip_prefix("gitdir: ")?);
    let common = fs::read_to_string(git_dir.join("commondir")).ok()?;
    let common_dir = git_dir.join(common.trim_end()).canonicalize().ok()?;
    let checkout = common_dir.parent()?;
    (common_dir.file_name()? == ".git" && worktree.canonicalize().ok()?.starts_with(checkout))
        .then(|| checkout.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn install_accepts_plain_absolute_paths_and_refuses_unsafe_ones() {
        let dir = tempfile::tempdir().unwrap();
        let checkout = dir.path().join("a-b/src/baseball_1.0");
        fs::create_dir_all(checkout.join(".git")).unwrap();
        let temp_dir = dir.path().join("scratch");
        fs::create_dir_all(&temp_dir).unwrap();
        let client = dir.path().join("built-client");
        fs::write(&client, b"fixture").unwrap();

        let folders = ManagerFolders::at(dir.path().join("manager"));
        folders
            .install_from(&client, &client, &checkout, &temp_dir)
            .unwrap();
        let settings: Value = serde_json::from_slice(
            &fs::read(folders.choice_claude_code().join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        let deny = settings["permissions"]["deny"].as_array().unwrap();
        assert!(deny.contains(&json!(format!("Read(/{}/**)", checkout.display()))));

        // Clean manager folders refuse unsafe denied checkout directories before writing.
        let clean_root = dir.path().join("clean-manager");
        let clean_folders = ManagerFolders::at(&clean_root);
        for bad in [
            "/home/a b",
            "/home/*",
            "/home/[a]",
            "/home/a)",
            "/home/../etc",
            "/home/ñ",
        ] {
            assert!(
                clean_folders
                    .install_from(&client, &client, Path::new(bad), &temp_dir)
                    .is_err(),
                "{bad}"
            );
            assert!(!clean_root.exists(), "{bad}: must not write before refusal");
        }
        assert!(
            ManagerFolders::at("relative/path")
                .install_from(&client, &client, &checkout, &temp_dir)
                .is_err(),
            "relative/path"
        );
    }

    /// `checkout_from` relies on this. GitHub reads workflows only at a repository's root,
    /// and a source archive carries them, so this holds in a copy without `.git` too.
    #[test]
    fn package_lies_at_the_root_of_its_checkout() {
        let package = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(package.join(".github/workflows").is_dir());
    }

    #[test]
    fn worktree_whose_git_link_leads_nowhere_is_its_own_checkout() {
        let parent = tempfile::tempdir().unwrap();
        fs::create_dir(parent.path().join(".git")).unwrap();
        let worktree = parent.path().join("linked");
        fs::create_dir(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            "gitdir: /some/repo/.git/worktrees/linked\n",
        )
        .unwrap();

        assert_eq!(checkout_from(&worktree), worktree);
    }

    #[test]
    fn install_refuses_temp_directory_inside_the_checkout_before_writing_either_role() {
        let dir = tempfile::tempdir().unwrap();
        let checkout = dir.path().join("checkout");
        let temp_dir = checkout.join("scratch");
        fs::create_dir_all(&temp_dir).unwrap();
        fs::create_dir(checkout.join(".git")).unwrap();
        let client = dir.path().join("built-client");
        fs::write(&client, b"fixture").unwrap();
        let folders = ManagerFolders::at(dir.path().join("manager"));

        let error = folders
            .install_from(&client, &client, &checkout, &temp_dir)
            .unwrap_err();

        assert!(error.contains("TMPDIR"), "{error}");
        assert!(error.contains(temp_dir.to_str().unwrap()), "{error}");
        assert!(!folders.choice_dir().exists());
        assert!(!folders.talk_dir().exists());
    }

    #[test]
    fn source_copy_without_git_denies_itself_and_not_the_repository_above_it() {
        let dir = tempfile::tempdir().unwrap();
        let repository = dir.path().join("repository");
        fs::create_dir_all(repository.join(".git")).unwrap();
        let copy = repository.join("Downloads/baseball-highlights-unfolded-main");
        fs::create_dir_all(&copy).unwrap();
        let client = dir.path().join("built-client");
        fs::write(&client, b"fixture").unwrap();
        // The manager's own folder lies in the repository too, as in a home that is one.
        let folders = ManagerFolders::at(repository.join("manager"));

        for temp_dir in [dir.path().join("scratch"), repository.join("scratch")] {
            fs::create_dir(&temp_dir).unwrap();
            folders
                .install_from(&client, &client, &copy, &temp_dir)
                .unwrap();

            for role in [folders.choice_claude_code(), folders.talk_claude_code()] {
                let settings: Value =
                    serde_json::from_slice(&fs::read(role.join(".claude/settings.json")).unwrap())
                        .unwrap();
                let deny = settings["permissions"]["deny"].as_array().unwrap();
                assert!(deny.contains(&json!(format!("Read(/{}/**)", copy.display()))));
                assert!(!deny.contains(&json!(format!("Read(/{}/**)", repository.display()))));
            }
        }
    }

    #[test]
    fn linked_worktree_install_keeps_sibling_temp_directory_readable() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("unrelated");
        let worktree = parent.join("linked");
        let temp_dir = parent.join("scratch");
        let metadata = dir.path().join("owner/.git/worktrees/linked");
        fs::create_dir_all(&metadata).unwrap();
        fs::write(metadata.join("commondir"), "../..\n").unwrap();
        fs::create_dir_all(parent.join(".git")).unwrap();
        fs::create_dir(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", metadata.display()),
        )
        .unwrap();
        fs::create_dir(&temp_dir).unwrap();
        let client = dir.path().join("built-client");
        fs::write(&client, b"fixture").unwrap();
        let folders = ManagerFolders::at(dir.path().join("manager"));

        folders
            .install_from(&client, &client, &worktree, &temp_dir)
            .unwrap();

        for (role, other_role) in [
            (folders.choice_claude_code(), folders.talk_dir()),
            (folders.talk_claude_code(), folders.choice_dir()),
        ] {
            let settings: Value =
                serde_json::from_slice(&fs::read(role.join(".claude/settings.json")).unwrap())
                    .unwrap();
            let deny = settings["permissions"]["deny"].as_array().unwrap();
            for protected in [&worktree, &other_role] {
                assert!(deny.contains(&json!(format!("Read(/{}/**)", protected.display()))));
            }
            for (env_var, relative) in [
                ("HOME", ".local/state/baseball-highlights-unfolded"),
                ("XDG_STATE_HOME", "baseball-highlights-unfolded"),
            ] {
                if let Some(base) = std::env::var_os(env_var).map(PathBuf::from)
                    && base.is_absolute()
                {
                    assert!(deny.contains(&json!(format!(
                        "Read(/{}/**)",
                        base.join(relative).display()
                    ))));
                }
            }
            assert!(!deny.contains(&json!(format!("Read(/{}/**)", parent.display()))));
            assert!(!deny.contains(&json!(format!("Read(/{}/**)", temp_dir.display()))));
        }
    }

    #[test]
    fn custom_save_beside_temp_directory_denies_only_the_save_and_sidecars() {
        let parent = tempfile::tempdir().unwrap();
        let checkout = parent.path().join("checkout");
        fs::create_dir_all(checkout.join(".git")).unwrap();
        let client = parent.path().join("built-client");
        fs::write(&client, b"fixture").unwrap();
        let folders = ManagerFolders::at(parent.path().join("manager"));
        let save_dir = parent.path().join("session");
        let temp_dir = save_dir.join("scratch");
        fs::create_dir_all(&temp_dir).unwrap();
        let save_path = save_dir.join("series.json");

        folders
            .install_from(&client, &client, &checkout, &temp_dir)
            .unwrap();
        folders.scope_save_path_for(&save_path, &temp_dir).unwrap();

        for role_dir in [folders.choice_claude_code(), folders.talk_claude_code()] {
            let settings: Value =
                serde_json::from_slice(&fs::read(role_dir.join(".claude/settings.json")).unwrap())
                    .unwrap();
            let deny: Vec<&str> = settings["permissions"]["deny"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            assert!(deny.contains(&format!("Read(/{})", save_path.display()).as_str()));
            assert!(deny.contains(&format!("Read(/{}.*)", save_path.display()).as_str()));
            assert!(!deny.contains(&format!("Read(/{}/**)", save_dir.display()).as_str()));
        }
    }

    #[test]
    fn worktree_nested_in_its_own_clone_still_protects_the_enclosing_checkout() {
        let parent = tempfile::tempdir().unwrap();
        let checkout = parent.path().join("checkout");
        let worktree = checkout.join("linked");
        let metadata = checkout.join(".git/worktrees/linked");
        fs::create_dir_all(&metadata).unwrap();
        fs::write(metadata.join("commondir"), "../..\n").unwrap();
        fs::create_dir(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", metadata.display()),
        )
        .unwrap();
        let temp_dir = checkout.join("scratch");
        fs::create_dir(&temp_dir).unwrap();
        let client = parent.path().join("built-client");
        fs::write(&client, b"fixture").unwrap();
        let folders = ManagerFolders::at(parent.path().join("manager"));

        let error = folders
            .install_from(&client, &client, &worktree, &temp_dir)
            .unwrap_err();

        assert!(error.contains("TMPDIR"), "{error}");
        assert!(!folders.root().exists());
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
