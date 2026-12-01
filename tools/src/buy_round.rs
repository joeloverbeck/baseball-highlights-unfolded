//! The Expert Buy Round that the `scripts/native-buy-round` routes open, and the save
//! reading and seat handling they share: Python's `native_game_two.FIXTURE`, `manager`
//! and `purchase`, `native_game_start.HANDS` and `native_buy_round.position`.
use crate::{
    desktop::{self, Desktop, Launch},
    seat::{self, ManagerSeat, Target, Transcript},
    source::{Executable, evidence_directory, root},
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, path::Path, path::PathBuf};
use unfolded_dev_tools::digest;

/// The seeded start of game two's Buy Round, relative to the checkout.
pub const FIXTURE: &str = "tests/fixtures/expert-game-two-start.json";
/// The launch mode that opens the fixture's Buy Round.
pub const MODE: &[&str] = &["--review-buy-round"];
/// The window title of that mode.
pub const TITLE: &str = "Baseball Highlights / Expert Buy Round";
/// The client sizes the window routes review, smallest first.
pub const SIZES: [(u32, u32); 2] = [(1080, 720), (3840, 2160)];

/// One of the two teams, as the seats and the save name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Team {
    Sf,
    Ny,
}

impl Team {
    /// The seat's name: `--agent-seat`, `--seat`, evidence files and choices.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sf => "sf",
            Self::Ny => "ny",
        }
    }

    /// How an observation and the save name the team, as a buyer or a roster.
    pub fn buyer(self) -> &'static str {
        match self {
            Self::Sf => "san_francisco",
            Self::Ny => "new_york",
        }
    }

    /// The team's place in the save's `clubs` and the observation's `rosters`.
    pub fn index(self) -> usize {
        match self {
            Self::Sf => 0,
            Self::Ny => 1,
        }
    }
}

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

/// The record a save holds, its `payload`: Python's `native_buy_round.record`.
pub fn payload(save: &Path) -> Result<Value> {
    let mut record: Value = serde_json::from_slice(&fs::read(save)?)
        .with_context(|| format!("Cannot read the save {}", save.display()))?;
    Ok(record["payload"].take())
}

/// The position a save holds, its `payload.position`.
pub fn position(save: &Path) -> Result<Value> {
    Ok(payload(save)?["position"].take())
}

/// `value` at `pointer`, failing when it is missing, as Python's `KeyError` and
/// `IndexError` did.
pub fn at<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
    value
        .pointer(pointer)
        .with_context(|| format!("The seat or save reported no {pointer}"))
}

/// The list at `pointer`.
pub fn list<'a>(value: &'a Value, pointer: &str) -> Result<&'a Vec<Value>> {
    at(value, pointer)?
        .as_array()
        .with_context(|| format!("The seat or save reported no list at {pointer}"))
}

/// The last item of the list at `pointer`, Python's `[-1]`.
pub fn last<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
    list(value, pointer)?
        .last()
        .with_context(|| format!("The seat or save reported an empty {pointer}"))
}

/// The array `value` must be, which Python indexed without a default: `what` names
/// it when it is not one.
pub fn array<'a>(value: &'a Value, what: &str) -> Result<&'a [Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .with_context(|| format!("The seat reported no {what} array"))
}

/// Python's `value is None` for a member it indexed.
pub fn is_none(reply: &Value, pointer: &str) -> Result<bool> {
    Ok(at(reply, pointer)?.is_null())
}

/// A control's `position`, its first two numbers.
pub fn control_position(control: &Value) -> Result<(f64, f64)> {
    let axis = |index: usize| {
        control["position"]
            .get(index)
            .and_then(Value::as_f64)
            .with_context(|| format!("A control has no position: {control}"))
    };
    Ok((axis(0)?, axis(1)?))
}

/// A value as Python's f-string writes it: a string without its quotes.
pub fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// Wait until `save` holds a position other than `from`, and return it: Python's
/// `wait_for(lambda: (current if (current := position(save)) != from else None), …)`.
pub fn new_position(save: &Path, from: &Value, description: &str) -> Result<Value> {
    wait_for(description, TIMEOUT, || {
        let current = position(save)?;
        Ok((current != *from).then_some(current))
    })
}

/// The frame of a route that replays the fixture: check the display, make the
/// evidence directory named `prefix…` and announce it as `label`'s, select and
/// record the game, run `body`, and then require the same game and write
/// `inputs.sha256`.
pub fn replay(
    launcher: &str,
    prefix: &str,
    label: &str,
    executable: Option<&Path>,
    assets: Option<&Path>,
    body: impl FnOnce(&Run) -> Result<()>,
) -> Result<()> {
    replay_on(launcher, SIZES[1], prefix, label, executable, assets, body)
}

/// [`replay`] on a display of at least `minimum`.
pub fn replay_on(
    launcher: &str,
    minimum: (u32, u32),
    prefix: &str,
    label: &str,
    executable: Option<&Path>,
    assets: Option<&Path>,
    body: impl FnOnce(&Run) -> Result<()>,
) -> Result<()> {
    desktop::check_display(launcher, minimum)?;
    let evidence = evidence_directory(prefix)?;
    println!("{label} evidence in {}", evidence.display());
    let executable = Executable::select(executable, None)?;
    executable.record(&evidence)?;
    let built = digest(&executable.path)?;
    body(&Run {
        executable: &executable.path,
        assets,
        evidence: evidence.clone(),
    })?;
    ensure!(
        digest(&executable.path)? == built,
        "The executable changed during the replay"
    );
    fs::write(
        evidence.join("inputs.sha256"),
        format!(
            "{built}  {}\n{}  {FIXTURE}\n",
            executable.path.display(),
            digest(&fixture())?
        ),
    )?;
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

/// End `seats` in reverse order of opening, as the Python harness's `ExitStack` did.
pub fn quit_all(mut seats: Vec<ManagerSeat>) -> Result<()> {
    while let Some(seat) = seats.pop() {
        seat.quit()?;
    }
    Ok(())
}

/// Python's `native_game_two.purchase`: through `choose`, which activates a control
/// and returns the observation that follows, sign `identity` from slot five, which
/// must reveal `replacement`, demote `demotion` and pass. Returns the last observation.
pub fn purchase(
    mut choose: impl FnMut(Target<&str>) -> Result<Value>,
    identity: &str,
    demotion: &str,
    replacement: &str,
) -> Result<Value> {
    let market = choose(Target::Component("inspect-slot-5"))?;
    let card = at(&market, "/offers/4/player/card")?.clone();
    ensure!(
        *at(&card, "/identity")? == identity,
        "Expected {identity} in slot five"
    );
    let sign = format!("sign-5-{}", plain(at(&card, "/instance")?));
    let signed = choose(Target::Choice(&sign))?;
    let event = last(&signed, "/events")?;
    ensure!(
        *at(event, "/card")? == card
            && *at(&signed, "/offers/4/player/card/identity")? == replacement,
        "Expected to sign {identity} and reveal {replacement}"
    );
    let demoted = list(&signed, "/decision/eligible")?
        .iter()
        .find(|card| card["identity"] == demotion)
        .with_context(|| format!("{demotion} is missing from the eligible demotions"))?;
    let demote = format!("demote-{demotion}-{}", plain(at(demoted, "/instance")?));
    choose(Target::Component(&format!("inspect-{demotion}")))?;
    choose(Target::Choice(&demote))?;
    choose(Target::Choice("pass"))
}
