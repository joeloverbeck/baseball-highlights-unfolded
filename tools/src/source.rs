//! Where a run's game came from: a fresh build of this checkout, a supplied
//! executable or one retained in earlier evidence. `source.txt` names it in the
//! wording `scripts/build_game.py` and the Python routes used, so the grader can
//! trace any capture to the commit that built it.
//! That Python file is readable at commit `ca9a65f`.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader, ErrorKind},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use unfolded_dev_tools::{copy_verified, digest};

/// The checkout this harness belongs to.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the tools crate lives inside the checkout")
        .to_owned()
}

fn git(args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root())
        .output()
        .context("Cannot run git")?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

/// The owner-local art collection `assets`, by default `local/issue-43/assets`, made
/// absolute. Its manifest is the `SHA256SUMS` inside it.
pub fn collection(assets: Option<&Path>) -> Result<PathBuf> {
    let assets = assets.map_or_else(|| owner_local(COLLECTION), Path::to_path_buf);
    Ok(assets
        .canonicalize()
        .or_else(|_| std::path::absolute(&assets))?)
}

/// The default owner-local art collection, relative to the checkout.
pub const COLLECTION: &str = "local/issue-43/assets";

/// The collection to hand the game: `assets` when given, the main checkout's when a
/// worktree falls back to it, and otherwise none, leaving the game its own default.
pub fn game_collection(assets: Option<&Path>) -> Option<PathBuf> {
    assets.map(Path::to_path_buf).or_else(|| {
        let local = owner_local(COLLECTION);
        (local != Path::new(COLLECTION)).then_some(local)
    })
}

/// An owner-local default `path` as given when it exists here. A linked worktree has
/// no `local/`, so there it falls back to the main checkout's copy.
pub fn owner_local(path: &str) -> PathBuf {
    let here = PathBuf::from(path);
    if here.exists() {
        return here;
    }
    git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .ok()
        .and_then(|common| Some(Path::new(&common).parent()?.join(path)))
        .filter(|main| main.exists())
        .unwrap_or(here)
}

/// A new evidence directory named `{prefix}` and eight random characters, as
/// Python's `tempfile.mkdtemp(prefix=…)` made it, kept after the run.
pub fn evidence_directory(prefix: &str) -> Result<PathBuf> {
    Ok(tempfile::Builder::new()
        .prefix(prefix)
        .rand_bytes(8)
        .tempdir()?
        .keep())
}

/// The game a run launches and the `source.txt` line that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Executable {
    pub path: PathBuf,
    pub origin: String,
}

/// The name a run gives the copy of the game it launches.
const RETAINED: &str = "baseball-highlights-unfolded";

impl Executable {
    /// `--executable PATH` as given; otherwise the executable an earlier run retained
    /// in `replay_from`, if it is there; otherwise a fresh build of this checkout. The
    /// commit is read before the build so that an edit during the build shows as
    /// uncommitted.
    pub fn select(supplied: Option<&Path>, replay_from: Option<&Path>) -> Result<Self> {
        if let Some(path) = supplied {
            let path = path
                .canonicalize()
                .with_context(|| format!("Cannot find the executable {}", path.display()))?;
            return Ok(Self {
                origin: format!("supplied executable {}", path.display()),
                path,
            });
        }
        if let Some(earlier) = replay_from
            && earlier.join(RETAINED).is_file()
        {
            let earlier = earlier.canonicalize()?;
            return Ok(Self {
                path: earlier.join(RETAINED),
                origin: format!("executable retained in {}", earlier.display()),
            });
        }
        let edited = !git(&["status", "--porcelain", "--untracked-files=no"])?.is_empty();
        let origin = format!(
            "commit {}{}",
            git(&["rev-parse", "HEAD"])?,
            if edited {
                " with uncommitted edits"
            } else {
                ""
            }
        );
        Ok(Self {
            path: build()?,
            origin,
        })
    }

    /// Write `source.txt` into the evidence root and say where the game came from.
    pub fn record(&self, evidence: &Path) -> Result<()> {
        fs::write(evidence.join("source.txt"), format!("{}\n", self.origin))?;
        println!("Built from {}", self.origin);
        if evidence_commit(evidence).is_none() {
            eprintln!(
                "Warning: {} has no traceable commit; scripts/frame-check will skip this run's captures.",
                self.origin
            );
        }
        Ok(())
    }

    /// Retain the executable, with its mode, in the evidence root, where a later run's
    /// `replay_from` finds it, and return that retained path to launch. Cargo may replace
    /// its output during a run, so each run owns immutable bytes; runs sharing a parent
    /// directory deduplicate identical binaries by SHA-256 hardlink into a sibling cache.
    pub fn retain(&self, evidence: &Path) -> Result<Self> {
        let path = evidence.join(RETAINED);
        let selected = digest(&self.path)
            .with_context(|| format!("Cannot digest {} before retaining", self.path.display()))?;
        if !try_retain_hardlinked(&self.path, evidence, &path, &selected)? {
            retain_copy(&self.path, &path, &selected)?;
        }
        Ok(Self {
            path,
            origin: self.origin.clone(),
        })
    }
}

const RETAINED_CACHE: &str = ".baseball-retained-executables";

/// Deduplicate identical retained binaries across evidence runs under one parent directory.
/// Publish a verified copy under its digest, then hardlink it into the run. Verify
/// existing entries before use, including a concurrent writer's winning entry.
/// Returns `Ok(false)` when the run has no cache parent or hardlinking crosses filesystems.
fn try_retain_hardlinked(
    source: &Path,
    evidence: &Path,
    destination: &Path,
    selected: &str,
) -> Result<bool> {
    let Some(parent) = evidence.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(false);
    };
    let cache = parent.join(RETAINED_CACHE);
    fs::create_dir_all(&cache)
        .with_context(|| format!("Cannot create retained-binary cache {}", cache.display()))?;
    let cached = cache.join(selected);
    let installed = if cached
        .try_exists()
        .with_context(|| format!("Cannot inspect cached executable {}", cached.display()))?
    {
        false
    } else {
        match retain_copy(source, &cached, selected) {
            Ok(()) => true,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|cause| cause.kind() == ErrorKind::AlreadyExists) =>
            {
                false
            }
            Err(error) => return Err(error),
        }
    };
    if !installed {
        let metadata = fs::symlink_metadata(&cached)
            .with_context(|| format!("Cannot inspect cached executable {}", cached.display()))?;
        ensure!(
            metadata.is_file(),
            "Cached executable {} is not a regular file",
            cached.display()
        );
        let actual = digest(&cached)
            .with_context(|| format!("Cannot verify cached executable {}", cached.display()))?;
        ensure!(
            actual == selected,
            "Cached executable {} digest does not match the selected executable (expected {selected}, got {actual})",
            cached.display()
        );
    }
    match fs::hard_link(&cached, destination) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == ErrorKind::CrossesDevices => Ok(false),
        Err(err) => Err(err).with_context(|| {
            format!(
                "Cannot hardlink {} to {}",
                cached.display(),
                destination.display()
            )
        }),
    }
}

fn retain_copy(source: &Path, destination: &Path, selected: &str) -> Result<()> {
    let permissions = fs::metadata(source)
        .with_context(|| format!("Cannot read metadata for {}", source.display()))?
        .permissions();
    copy_verified(source, destination, selected, Some(permissions))
}

/// Write `open.sh` beside a retained executable: it opens that game with `assets` on a
/// fresh save inside the evidence directory, printing the save's path, and passes its
/// arguments to the game (`--seed 2`). Given `--save FILE`, it opens that save
/// instead. A handoff names this one short command (#104).
pub fn write_opener(evidence: &Path, assets: &Path) -> Result<()> {
    let assets = format!("'{}'", assets.display().to_string().replace('\'', r"'\''"));
    let script = format!(
        "#!/bin/sh\n\
         # Open this run's game and card collection; arguments go to the game.\n\
         set -eu\n\
         here=$(cd -- \"$(dirname -- \"$0\")\" && pwd)\n\
         game=\"$here/{RETAINED}\"\n\
         case \" $* \" in\n\
         *\" --save \"*) exec \"$game\" --assets {assets} \"$@\" ;;\n\
         esac\n\
         save=$(mktemp -d \"$here/open.XXXXXX\")/game.json\n\
         printf 'Save %s\\n' \"$save\"\n\
         exec \"$game\" --assets {assets} --save \"$save\" \"$@\"\n"
    );
    let path = evidence.join("open.sh");
    fs::write(&path, script)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// Build the ordinary Ubuntu game with Cargo and return its executable. Diagnostics
/// go to standard error; Cargo's progress stays on the terminal.
pub fn build() -> Result<PathBuf> {
    let mut cargo = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--bin",
            "baseball-highlights-unfolded",
            "--message-format=json-render-diagnostics",
        ])
        .current_dir(root())
        .stdout(Stdio::piped())
        .spawn()
        .context("Cannot run Cargo")?;
    let mut executable = None;
    for line in BufReader::new(cargo.stdout.take().expect("piped")).lines() {
        let message: Value = serde_json::from_str(&line?)?;
        match message["reason"].as_str() {
            Some("compiler-message") => {
                if let Some(rendered) = message["message"]["rendered"].as_str() {
                    eprint!("{rendered}");
                }
            }
            Some("compiler-artifact")
                if message["target"]["name"] == "baseball-highlights-unfolded" =>
            {
                executable = message["executable"].as_str().map(PathBuf::from);
            }
            _ => {}
        }
    }
    match (cargo.wait()?.success(), executable) {
        (true, Some(executable)) => Ok(executable),
        _ => bail!("Cargo failed to build the ordinary Ubuntu game"),
    }
}

/// The commit a run's `source.txt` names, following runs that reused another run's
/// executable.
fn evidence_commit(directory: &Path) -> Option<String> {
    let mut seen = HashSet::new();
    let mut directory = directory.to_owned();
    loop {
        let source = directory.join("source.txt");
        if !seen.insert(directory.clone()) || !source.is_file() {
            return None;
        }
        let text = fs::read_to_string(&source).ok()?;
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("commit ") {
            return rest.split_whitespace().next().map(str::to_owned);
        } else if let Some(path) = text.strip_prefix("supplied executable ") {
            directory = Path::new(path).parent()?.to_owned();
        } else {
            let path = text.strip_prefix("executable retained in ")?;
            directory = PathBuf::from(path);
        }
    }
}

/// The commit that built a capture: that of the nearest enclosing run with a
/// `source.txt`.
pub fn built_from(capture: &Path) -> Option<String> {
    capture
        .ancestors()
        .skip(1)
        .find(|directory| directory.join("source.txt").is_file())
        .and_then(evidence_commit)
}

/// Whether `commit` descends from `since` in this checkout. An unknown commit does not.
pub fn descends(commit: &str, since: &str) -> bool {
    Command::new("git")
        .args(["merge-base", "--is-ancestor", since, commit])
        .current_dir(root())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
