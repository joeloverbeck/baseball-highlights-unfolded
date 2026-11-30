//! The Expert Buy Round that the `scripts/native-buy-round` routes open, and the save
//! reading and seat handling they share: Python's `native_game_two.FIXTURE` and
//! `manager`, and `native_buy_round.position`.
use crate::{
    desktop::{Desktop, Launch},
    seat::{self, ManagerSeat, Transcript},
    source::root,
};
use anyhow::{Context, Result};
use serde_json::Value;
use std::{fs, path::Path, path::PathBuf};

/// The seeded start of game two's Buy Round, relative to the checkout.
pub const FIXTURE: &str = "tests/fixtures/expert-game-two-start.json";
/// The launch mode that opens the fixture's Buy Round.
pub const MODE: &[&str] = &["--review-buy-round"];
/// The window title of that mode.
pub const TITLE: &str = "Baseball Highlights / Expert Buy Round";

/// The fixture's path in this checkout.
pub fn fixture() -> PathBuf {
    root().join(FIXTURE)
}

/// The position a save holds, its `payload.position`.
pub fn position(save: &Path) -> Result<Value> {
    let mut record: Value = serde_json::from_slice(&fs::read(save)?)
        .with_context(|| format!("Cannot read the save {}", save.display()))?;
    Ok(record["payload"]["position"].take())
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
        self.launch_with(save, log, seat, MODE)
    }

    /// [`launch`](Self::launch) with the launch arguments `mode`, such as
    /// `--review-buy-round --recover-from <save>`.
    pub fn launch_with(
        &self,
        save: &Path,
        log: &Path,
        seat: &str,
        mode: &[&str],
    ) -> Result<Desktop> {
        Desktop::launch(
            Launch::new(self.executable, save, log, TITLE)
                .mode(mode)
                .seat(seat)
                .assets(self.assets)
                .origin((0, 0)),
        )
    }

    /// Open a manager seat on `save` for each of `teams`, in order, with their
    /// exchanges in the run's `manager-transcript.jsonl` and each seat's standard
    /// error in `<team>-agent.log`.
    pub fn open_seats(&self, save: &Path, teams: &[&str]) -> Result<Vec<ManagerSeat>> {
        let transcript = Transcript::create(&self.evidence.join("manager-transcript.jsonl"))?;
        teams
            .iter()
            .map(|&team| {
                let command = seat::command(self.executable, save, team, MODE, self.assets);
                let log = self.evidence.join(format!("{team}-agent.log"));
                ManagerSeat::open(command, team, &log, &transcript)
            })
            .collect()
    }
}

/// End `seats` in reverse order of opening, as the Python harness's `ExitStack` did.
pub fn quit_all(mut seats: Vec<ManagerSeat>) -> Result<()> {
    while let Some(seat) = seats.pop() {
        seat.quit()?;
    }
    Ok(())
}
