//! The Expert Buy Round that the `scripts/native-buy-round` routes open, and the save
//! reading and seat handling they share: Python's `native_game_two.FIXTURE`, `manager`
//! and `purchase`, `native_game_start.HANDS` and `native_buy_round.position`.
use crate::{
    desktop::{Desktop, Launch},
    seat::{self, ManagerSeat, Target, Transcript, array, plain},
    source::root,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, path::Path, path::PathBuf};

/// The seeded start of game two's Buy Round, relative to the checkout.
pub const FIXTURE: &str = "tests/fixtures/expert-game-two-start.json";
/// The launch mode that opens the fixture's Buy Round.
pub const MODE: &[&str] = &["--review-buy-round"];
/// The window title of that mode.
pub const TITLE: &str = "Baseball Highlights / Expert Buy Round";

/// A drawn hand's six cards, by identity and instance.
pub type Hand = [(&'static str, u64); 6];

/// SF's and NY's Game 2 hands once both [`purchase`] as every route does.
pub const HANDS: [Hand; 2] = [
    [
        ("FA-065", 28),
        ("ST-013", 98),
        ("ST-009", 104),
        ("ST-003", 91),
        ("ST-012", 14),
        ("ST-006", 19),
    ],
    [
        ("FA-067", 5),
        ("ST-054", 53),
        ("ST-049", 20),
        ("ST-048", 18),
        ("ST-046", 25),
        ("ST-052", 12),
    ],
];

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
        Desktop::launch(
            Launch::new(self.executable, save, log, title)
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
            .map(|&team| self.open_seat_in(mode, save, team, &transcript, &self.evidence))
            .collect()
    }

    /// Open the manager seat for `team` on `save` with the launch arguments `mode`, its
    /// exchanges in `transcript` and its standard error in `<team>-agent.log` under `logs`.
    pub fn open_seat_in(
        &self,
        mode: &[&str],
        save: &Path,
        team: &str,
        transcript: &Transcript,
        logs: &Path,
    ) -> Result<ManagerSeat> {
        let command = seat::command(self.executable, save, team, mode, self.assets);
        let log = logs.join(format!("{team}-agent.log"));
        ManagerSeat::open(command, team, &log, transcript)
    }
}

/// End `seats` in reverse order of opening, as the Python harness's `ExitStack` did.
pub fn quit_all(mut seats: Vec<ManagerSeat>) -> Result<()> {
    while let Some(seat) = seats.pop() {
        seat.quit()?;
    }
    Ok(())
}

/// Python's `native_game_two.purchase`: sign `identity` from slot five, which must
/// reveal `replacement`, demote `demotion` and pass.
pub fn purchase(
    seat: &mut ManagerSeat,
    identity: &str,
    demotion: &str,
    replacement: &str,
) -> Result<()> {
    let market = seat.activate(Target::Component("inspect-slot-5"))?;
    let card = market["offers"][4]["player"]["card"].clone();
    ensure!(
        card["identity"] == identity,
        "Expected {identity} in slot five"
    );
    let signing = format!("sign-5-{}", plain(&card["instance"]));
    let signed = seat.activate(Target::Choice(&signing))?;
    let last = array(&signed["events"], "events")?
        .last()
        .context("The seat reported no events after the signing")?;
    ensure!(
        last["card"] == card && signed["offers"][4]["player"]["card"]["identity"] == replacement,
        "Expected to sign {identity} and reveal {replacement}"
    );
    let demoted = array(&signed["decision"]["eligible"], "eligible demotion")?
        .iter()
        .find(|card| card["identity"] == demotion)
        .with_context(|| format!("{demotion} is missing from the eligible demotions"))?;
    let demote = format!("demote-{demotion}-{}", plain(&demoted["instance"]));
    seat.activate(Target::Component(&format!("inspect-{demotion}")))?;
    seat.activate(Target::Choice(&demote))?;
    seat.activate(Target::Choice("pass"))?;
    Ok(())
}
