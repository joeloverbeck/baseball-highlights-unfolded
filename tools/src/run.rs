//! The frame every fixture route runs in: the display check, the evidence directory,
//! the game it launches and the seats it opens.
use crate::{
    buy_round::{FIXTURE, MODE, SIZES, TITLE, fixture},
    desktop::{self, Desktop, Launch},
    seat::{self, ManagerSeat, Transcript},
    source::{self, Executable, evidence_directory},
};
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path, path::PathBuf};
use unfolded_dev_tools::digest;

/// What a route's replay frame is given: the launcher its display message names, the
/// prefix of its evidence directory and the words that announce it, and the game and
/// art the route was asked to use.
pub struct Replay<'a> {
    pub launcher: &'a str,
    pub prefix: &'a str,
    pub label: &'a str,
    pub executable: Option<&'a Path>,
    pub assets: Option<&'a Path>,
}

/// What a replay records in `inputs.sha256` besides the game.
pub enum Inputs<'a> {
    /// The fixture, read once the replay is over; only the game must not change.
    Fixture,
    /// Files that must not change, nor the game, from the start of the replay to its
    /// end: Python's `inputs` in `native_full_market.py`.
    Audited(&'a [PathBuf]),
    /// The art's `manifest`, copied as `assets.sha256`, and the evidence to replay
    /// from: the frame of Python's game-one and pinch-hit routes, which also retains
    /// the game. Both digests go in `inputs.sha256` before the replay, and the earlier
    /// evidence must have recorded the same. The route words each failure.
    Retained {
        manifest: &'a Path,
        replay_from: Option<&'a Path>,
        wording: &'a Wording,
        /// Whether a replay without `--executable` launches the game that `replay_from`
        /// retained, as game one's Python did, or builds this checkout, as pinch hit's
        /// did, so that evidence recorded with another game is refused.
        reuse_game: bool,
    },
}

/// How a retained replay's route words earlier evidence without digests or with
/// another game or manifest, and either changing during the replay.
pub struct Wording {
    /// The message for evidence without `inputs.sha256`, which the evidence's path
    /// follows.
    pub missing_prefix: &'static str,
    pub mismatch: &'static str,
    pub changed: &'static str,
}

/// The frame of a route that replays the fixture: check the display, make the
/// evidence directory and announce it, select and record the game, run `body`, and
/// then require the same game and write `inputs.sha256`.
pub fn replay(replay: Replay, body: impl FnOnce(&Run) -> Result<()>) -> Result<()> {
    replay_on(replay, SIZES[1], Inputs::Fixture, body)
}

/// [`replay`] on a display of at least `minimum`, recording `inputs`.
pub fn replay_on(
    replay: Replay,
    minimum: (u32, u32),
    inputs: Inputs,
    body: impl FnOnce(&Run) -> Result<()>,
) -> Result<()> {
    desktop::check_display(replay.launcher, minimum)?;
    replay_here(replay, inputs, body)
}

/// [`replay_on`] on the display that is there, unchecked: what follows the display
/// check, which refuses evidence of another game before the first window.
pub fn replay_here(
    replay: Replay,
    inputs: Inputs,
    body: impl FnOnce(&Run) -> Result<()>,
) -> Result<()> {
    let evidence = evidence_directory(replay.prefix)?;
    println!("{} {}", replay.label, evidence.display());
    let changed = match inputs {
        Inputs::Fixture => "The executable changed during the replay",
        Inputs::Audited(_) => "An audited input changed during the replay",
        Inputs::Retained { wording, .. } => wording.changed,
    };
    let audited = match inputs {
        Inputs::Audited(paths) => paths,
        _ => &[],
    };
    let (manifest, reused) = match inputs {
        Inputs::Retained {
            manifest,
            replay_from,
            reuse_game,
            ..
        } => (Some(manifest), replay_from.filter(|_| reuse_game)),
        _ => (None, None),
    };
    let mut executable = Executable::select(replay.executable, reused)?;
    executable.record(&evidence)?;
    if let Some(manifest) = manifest {
        executable = executable.retain(&evidence)?;
        if let Some(assets) = manifest.parent() {
            source::write_opener(&evidence, assets)?;
        }
        let listed =
            fs::read(manifest).with_context(|| format!("Cannot read {}", manifest.display()))?;
        fs::write(evidence.join("assets.sha256"), listed)?;
    }
    let read: Vec<&Path> = std::iter::once(executable.path.as_path())
        .chain(audited.iter().map(PathBuf::as_path))
        .chain(manifest)
        .collect();
    let digests = || {
        read.iter()
            .map(|path| digest(path))
            .collect::<Result<Vec<_>>>()
    };
    let before = digests()?;
    let record = || -> Result<()> {
        let mut lines: String = read
            .iter()
            .zip(&before)
            .map(|(path, digest)| format!("{digest}  {}\n", path.display()))
            .collect();
        if let Inputs::Fixture = inputs {
            lines += &format!("{}  {FIXTURE}\n", digest(&fixture())?);
        }
        Ok(fs::write(evidence.join("inputs.sha256"), lines)?)
    };
    if manifest.is_some() {
        record()?;
    }
    if let Inputs::Retained {
        replay_from: Some(earlier),
        wording,
        ..
    } = inputs
    {
        let inputs = earlier.join("inputs.sha256");
        ensure!(
            inputs.is_file(),
            "{} {}",
            wording.missing_prefix,
            earlier.display()
        );
        let text = fs::read_to_string(inputs)?;
        let recorded = text.lines().map(|line| line.split("  ").next());
        ensure!(
            recorded.eq(before.iter().map(|digest| Some(digest.as_str()))),
            "{}",
            wording.mismatch
        );
    }
    body(&Run {
        executable: &executable.path,
        assets: replay.assets,
        evidence: evidence.clone(),
    })?;
    ensure!(digests()? == before, "{changed}");
    if manifest.is_none() {
        record()?;
    }
    Ok(())
}

/// One run of a route: the game it launches, the art it passes and the directory its
/// evidence goes to.
pub struct Run<'a> {
    pub executable: &'a Path,
    pub assets: Option<&'a Path>,
    pub evidence: PathBuf,
}

impl Run<'_> {
    /// Launch the window for `seat` on `save` at the display's origin, its log in `log`.
    pub fn launch(&self, save: &Path, log: &Path, seat: &str) -> Result<Desktop> {
        self.launch_in(MODE, TITLE, save, log, seat)
    }

    /// [`launch`](Self::launch) in the review mode `mode`, whose window is `title`.
    pub fn launch_in(
        &self,
        mode: &[&str],
        title: &str,
        save: &Path,
        log: &Path,
        seat: &str,
    ) -> Result<Desktop> {
        Desktop::launch(self.game(mode, title, save, log).seat(seat).origin((0, 0)))
    }

    /// The launch of [`launch_in`](Self::launch_in) before its seat and window move:
    /// Python's `launch` with no `seat` or `origin`, which the default route uses.
    pub fn game<'a>(
        &'a self,
        mode: &'a [&'a str],
        title: &'a str,
        save: &'a Path,
        log: &'a Path,
    ) -> Launch<'a> {
        Launch::new(self.executable, save, log, title)
            .mode(mode)
            .assets(self.assets)
    }

    /// Open a manager seat on `save` for each of `teams`, in order, with their
    /// exchanges in the run's `manager-transcript.jsonl` and each seat's standard
    /// error in `<team>-agent.log`.
    pub fn open_seats(&self, save: &Path, teams: &[&str]) -> Result<Vec<ManagerSeat>> {
        self.open_seats_in(MODE, "manager-transcript.jsonl", save, teams)
    }

    /// [`open_seats`](Self::open_seats) with the launch arguments `mode`, their
    /// exchanges in the run's `transcript`.
    pub fn open_seats_in(
        &self,
        mode: &[&str],
        transcript: &str,
        save: &Path,
        teams: &[&str],
    ) -> Result<Vec<ManagerSeat>> {
        let transcript = Transcript::create(&self.evidence.join(transcript))?;
        teams
            .iter()
            .map(|&team| self.open_seat_in(mode, &transcript, &self.evidence, save, team))
            .collect()
    }

    /// One manager seat for `team` on `save` with the launch arguments `mode`, its
    /// exchanges in `transcript`, which seats in other directories may share, and its
    /// standard error in `<team>-agent.log` under `directory`.
    pub fn open_seat_in(
        &self,
        mode: &[&str],
        transcript: &Transcript,
        directory: &Path,
        save: &Path,
        team: &str,
    ) -> Result<ManagerSeat> {
        let command = seat::command(self.executable, save, team, mode, self.assets);
        let log = directory.join(format!("{team}-agent.log"));
        ManagerSeat::open(command, team, &log, transcript)
    }
}

/// End `seats` in reverse order of opening. The Python harness's `ExitStack` defined
/// this order (`scripts/native_*.py`, readable at commit `ca9a65f`).
pub fn quit_all(mut seats: Vec<ManagerSeat>) -> Result<()> {
    while let Some(seat) = seats.pop() {
        seat.quit()?;
    }
    Ok(())
}
