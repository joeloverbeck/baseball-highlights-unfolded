//! `scripts/native-buy-round --game-one`: Expert game one through the desktop and both
//! manager seats: the full route, `--opening`, `--save-case`, `--extra-inning`,
//! `--long-extra-inning` and, in [`earned`], the earned Buy Rounds.
//!
//! Python's `scripts/native_game_one.py`, deleted in #131 and readable at commit
//! `ca9a65f`, defined what is checked. The desk layout comes from [`OpeningDesk`], an
//! independent reading of the accepted design review, never from the game's layout
//! code; the regulation and Save desks are the match study's, as the Glove and stadium
//! routes read it.
use crate::{
    buy_round::position,
    buy_round::{Chooser, Click, Team},
    checks::{Bounds, CONTROL_PAPER as SCOREBOOK_PAPER, Part, design_point, first_failure},
    checks::{GOLD as SKIP_GOLD, more_colours_than, pixel, round, same_within},
    desktop::{Desktop, GAME_SIZE},
    game_two::controls_json,
    glove::{self, HitBox, no_choices, pawn_at, review},
    json::{at, last, list},
    json::{plain, text},
    market::{FaceBox, HELP_ROWS, PAPER},
    pillow::{self, getpixel},
    run::quit_all,
    run::{self, Inputs, Replay, Run, Wording},
    seat::{self, ManagerSeat, Target, Transcript, listed, python_json, revision, truthy},
    source,
    stadium::{
        BOARD, SIZES, action_span, check_park, faces_visible, geometry, harbor_rendered,
        locate_hand_faces,
    },
    wait::{self, TIMEOUT},
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Range,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use unfolded_dev_tools::{digest, process::pause};

pub mod earned;
// The Save's `extra!` reaches the modules declared after it.
#[macro_use]
mod save;

mod extra;
mod late;
mod opening;

pub use self::{extra::*, late::*, opening::*, save::*};

const LAUNCHER: &str = "scripts/native-buy-round --game-one";
/// The manager seats, in the order the route opens them.
const TEAMS: [Team; 2] = [Team::Sf, Team::Ny];
/// The owner's maximized client and an aspect wider than it, for focused cases.
const WIDE_SIZES: [(u32, u32); 2] = [(3756, 2074), (3440, 1440)];

#[derive(clap::Args)]
pub struct Args {
    /// The audited owner-local art collection (default local/issue-43/assets)
    #[arg(long)]
    assets: Option<PathBuf>,
    /// An existing desktop build to use instead of building
    #[arg(long)]
    executable: Option<PathBuf>,
    /// Exercise the opening desk, its inspections and the Visitor opener
    #[arg(long, conflicts_with = "save_case")]
    opening: bool,
    /// Exercise one Visitor Save case
    #[arg(long, value_parser = SAVE_CASES.map(|case| case.name))]
    save_case: Option<String>,
    /// Exercise the first extra pair
    #[arg(long, conflicts_with_all = ["opening", "save_case"])]
    extra_inning: bool,
    /// Replay the 7–7 refill, a later blind pinch hit, or the 16–14 finish
    #[arg(long, value_enum, conflicts_with_all = ["opening", "save_case", "extra_inning"])]
    long_extra_inning: Option<Late>,
    /// Replay and resume the seed-53 regulation Buy Round
    #[arg(long, conflicts_with_all = ["opening", "save_case", "extra_inning", "long_extra_inning"])]
    earned_buy_round: bool,
    /// Replay and resume the seed-61 Buy Round after the 16–14 finish
    #[arg(long, conflicts_with_all = [
        "opening", "save_case", "extra_inning", "long_extra_inning", "earned_buy_round",
    ])]
    earned_buy_round_after_extras: bool,
    /// Client size for a focused case (default 1080x720). Repeat it with --opening or
    /// --save-case to check several sizes on one build
    #[arg(long, value_parser = client_size)]
    size: Vec<(u32, u32)>,
    /// Resume desktop verification from completed manager evidence
    #[arg(long, value_name = "EVIDENCE")]
    replay_from: Option<PathBuf>,
}

/// `--size`: one of [`SIZES`] and [`WIDE_SIZES`], named `WIDTHxHEIGHT`.
fn client_size(text: &str) -> Result<(u32, u32), String> {
    let sizes = || SIZES.into_iter().chain(WIDE_SIZES);
    let name = |(width, height): (u32, u32)| format!("{width}x{height}");
    sizes().find(|&size| name(size) == text).ok_or_else(|| {
        let names: Vec<String> = sizes().map(name).collect();
        format!("choose from {}", names.join(", "))
    })
}

/// What game one's replay records and compares: its manifest and the earlier evidence,
/// worded as Python's were. Python launched the game that evidence retained.
pub fn inputs<'a>(manifest: &'a Path, replay_from: Option<&'a Path>) -> Inputs<'a> {
    Inputs::Retained {
        manifest,
        replay_from,
        wording: &WORDING,
        reuse_game: true,
    }
}

/// Python's game-one replay messages.
const WORDING: Wording = Wording {
    missing_prefix: "Missing game-one input digests in",
    mismatch: "Replay evidence requires the recorded executable and asset manifest. \
               Run the case without --replay-from to record fresh manager evidence.",
    changed: "The executable and collection manifest must stay fixed throughout the replay",
};

/// What the manager seats recorded for the desktop to replay: Python's `OpeningReplay`.
struct OpeningReplay {
    pub initial_position: Value,
    pub initial: Vec<u8>,
    pub pending_digest: String,
    pub opener_digest: String,
    pub offers: Vec<Value>,
}

/// An argument error, as argparse's `parser.error` exits.
fn usage(message: &str) -> ExitCode {
    eprintln!("error: {message}\n\nUsage: baseball-tools game-one [OPTIONS]");
    ExitCode::from(2)
}

/// What a run checks: one of Python's focused cases, or the full route.
#[derive(Clone, Copy)]
enum Focus {
    Opening,
    Save(&'static SaveCase),
    Extra,
    Late(Late),
    Earned(&'static earned::Earned),
    Full,
}

pub fn run(args: Args) -> Result<ExitCode> {
    let focus = match (args.opening, args.save_case.as_deref()) {
        (true, _) => Focus::Opening,
        (false, Some(name)) => Focus::Save(
            SAVE_CASES
                .iter()
                .find(|case| case.name == name)
                .context("No such Save case")?,
        ),
        (false, None) if args.extra_inning => Focus::Extra,
        (false, None) if args.earned_buy_round => Focus::Earned(&earned::REGULATION),
        (false, None) if args.earned_buy_round_after_extras => Focus::Earned(&earned::AFTER_EXTRAS),
        (false, None) => args.long_extra_inning.map_or(Focus::Full, Focus::Late),
    };
    let focused = !matches!(focus, Focus::Full);
    if !focused && (!args.size.is_empty() || args.replay_from.is_some()) {
        return Ok(usage(
            "--size and --replay-from require a focused game-one case",
        ));
    }
    let mut chosen = Vec::new();
    for size in args.size {
        if !chosen.contains(&size) {
            chosen.push(size);
        }
    }
    if chosen.is_empty() {
        chosen.push(SIZES[0]);
    }
    let repeatable = matches!(focus, Focus::Opening | Focus::Save(_));
    if chosen.len() > 1 && (args.replay_from.is_some() || !repeatable) {
        return Ok(usage(
            "Repeat --size only with --opening or --save-case, without --replay-from",
        ));
    }
    let largest = (
        chosen.iter().map(|size| size.0).max().unwrap_or_default(),
        chosen.iter().map(|size| size.1).max().unwrap_or_default(),
    );
    let assets = source::collection(args.assets.as_deref())?;
    let manifest = assets.join("SHA256SUMS");
    let replay = Replay {
        launcher: LAUNCHER,
        prefix: "baseball-native-game-one-",
        label: "Game one evidence",
        executable: args.executable.as_deref(),
        assets: Some(&assets),
    };
    let earlier = args.replay_from.as_deref();
    let inputs = inputs(&manifest, earlier);
    // Python's `max(largest, GAME_SIZE)` compares the tuples, not each axis. The
    // finish's two windows stand side by side, 32 pixels apart.
    let (width, height) = chosen[0];
    let minimum = match focus {
        Focus::Late(Late::Finish) => ((2 * width + 32).max(GAME_SIZE.0), height.max(GAME_SIZE.1)),
        Focus::Full => SIZES[2],
        _ => largest.max(GAME_SIZE),
    };
    run::replay_on(replay, minimum, inputs, |run| match focus {
        Focus::Opening => opening(run, earlier, &chosen),
        Focus::Save(case) => save_case(run, case, earlier, &chosen),
        Focus::Extra => extra_inning(run, earlier, chosen[0]),
        Focus::Late(case) => long_extra(run, earlier, case, chosen[0]),
        Focus::Earned(case) => earned::buy_round(run, earlier, case, chosen[0]),
        Focus::Full => play_game_one(run),
    })?;
    let clients: Vec<String> = chosen.iter().map(|(w, h)| format!("{w}x{h}")).collect();
    let clients = clients.join(", ");
    match focus {
        Focus::Opening => println!("Opening desk matched the manager save at {clients}."),
        Focus::Save(case) => println!(
            "Visitor Save {} matched the manager save at {clients}.",
            case.name
        ),
        Focus::Extra => println!("Extra inning matched the manager save at {clients}."),
        Focus::Late(case) => println!(
            "Long extra inning {} matched the manager save at {clients}.",
            case.name()
        ),
        Focus::Earned(_) => println!("Earned Buy Round matched the manager save at {clients}."),
        Focus::Full => println!(
            "Both manager seats and the minimum, default and maximized desktop clients agreed."
        ),
    }
    Ok(ExitCode::SUCCESS)
}

/// `--opening`: seed 2 through the seats, then the desk at each of `sizes`.
fn opening(run: &Run, earlier: Option<&Path>, sizes: &[(u32, u32)]) -> Result<()> {
    ensure!(
        earlier.is_none(),
        "The opening case records fresh manager evidence"
    );
    // Seed 2 offers Derek Belanger (Average and PH) in slot 6, the longest two-row
    // symbol help (#98), at every size. The full route keeps seed 0.
    let (seed, visitor) = (2, Team::Ny);
    let route = run.evidence.join(format!("seed-{seed}"));
    fs::create_dir(&route)?;
    let trace = replay_managers(run, &route, seed, visitor.other())?;
    for &size in sizes {
        let root = client(&run.evidence, size);
        replay_desktop(run, &root, size, visitor, &trace, Team::Sf)?;
    }
    Ok(())
}

/// `--save-case`: `case` from fresh manager evidence at each of `sizes`, or from
/// `earlier`'s checkpoint at the one size.
fn save_case(
    run: &Run,
    case: &SaveCase,
    earlier: Option<&Path>,
    sizes: &[(u32, u32)],
) -> Result<()> {
    let root = run.evidence.join(case.name);
    if let Some(earlier) = earlier {
        let source = earlier.join(case.name);
        let checkpoint = restore_save_checkpoint(&source, &root, case.glove, false)?;
        let size = sizes[0];
        return visitor_save_desktop(run, &client(&root, size), size, case, &checkpoint);
    }
    let pending = if case.name == "tie" {
        tied_regulation(run, &run.evidence.join("tied-regulation"), false)?
    } else {
        let regulation = run.evidence.join("regulation");
        fs::create_dir(&regulation)?;
        regulation_managers(run, &regulation, None, case.name == "on-deck")?.pending
    };
    run_save_case(run, &root, case, &pending, sizes)
}

/// The client directory for `size` under `root`, named `WIDTHxHEIGHT`.
fn client(root: &Path, (width, height): (u32, u32)) -> PathBuf {
    root.join(format!("{width}x{height}"))
}

/// Create the client directory `root` and its `desktop.json` holding `position`.
/// Returns the save's path.
fn desktop_save(root: &Path, position: &[u8]) -> Result<PathBuf> {
    fs::create_dir(root)?;
    let save = root.join("desktop.json");
    fs::write(&save, position)?;
    Ok(save)
}

/// A size as Python prints the tuple, `(1080, 720)`.
fn tuple((width, height): (u32, u32)) -> String {
    format!("({width}, {height})")
}

/// The names `reply`'s controls list under `kind`, `component` or `choice`, leaving
/// out null ones. A control without that member fails, as Python's `KeyError` did.
pub fn names(reply: &Value, kind: &str) -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    for control in listed(reply)? {
        let name = control
            .get(kind)
            .with_context(|| format!("A control the seat listed has no {kind}"))?;
        if !name.is_null() {
            found.insert(plain(name));
        }
    }
    Ok(found)
}

/// Python's game-one `activate`: press `target`, which must be on screen, then
/// observe again, as Python did, for the whole settled reply, table and all, where
/// [`ManagerSeat::activate`] returns only the press's observation.
pub fn activate(seat: &mut ManagerSeat, target: Target<&str>) -> Result<Value> {
    seat.activate(target)?;
    seat.observe()
}

/// `team`'s seat sees its own six faces and nothing of the opponent's hand or On Deck.
fn check_private(reply: &Value, team: Team) -> Result<()> {
    let view = at(reply, "/observation")?;
    let other = at(view, &format!("/rosters/{}", team.other().index()))?;
    let own_faces = list(view, &format!("/rosters/{}/hand", team.index()))?
        .iter()
        .map(|card| Ok(format!("inspect-{}", plain(at(card, "/identity")?))))
        .collect::<Result<BTreeSet<_>>>()?;
    let mut other_serials = if team == Team::Sf { 46..61 } else { 1..16 };
    let controls = names(reply, "component")?;
    ensure!(
        own_faces.len() == 6 && own_faces.is_subset(&controls),
        "Six private faces must be inspectable"
    );
    ensure!(
        other.get("hand").is_none()
            && other.get("on_deck").is_none()
            && !other_serials.any(|serial| controls.contains(&format!("inspect-ST-{serial:03}"))),
        "The opposing hand and On Deck face must stay private"
    );
    Ok(())
}

/// Read both public Dugouts, the Buy Row, each offer and My On Deck through `seat`,
/// which must show `reserved` as its On Deck face, and require the same position and
/// save afterwards.
pub fn read_piles(
    seat: &mut ManagerSeat,
    save: &Path,
    view: &Value,
    reserved: Option<&Value>,
) -> Result<()> {
    let before = digest(save)?;
    for team in TEAMS {
        let dugout = format!("inspect-{}-dugout", team.name());
        let inspected = activate(seat, Target::Component(&dugout))?;
        ensure!(
            *at(&inspected, "/table/dugout_inspection")?
                == json!({"seat": team.buyer(), "players": []}),
            "Both public Dugouts should open empty"
        );
        activate(seat, Target::Component("close-inspection"))?;
    }
    let market = activate(seat, Target::Component("inspect-buy-row"))?;
    ensure!(
        at(&market, "/observation/offers")? == at(view, "/offers")?
            && names(&market, "choice")?.is_empty(),
        "The Buy Row must show all six offers in a read-only inspection"
    );
    for offer in list(view, "/offers")? {
        let slot = format!("inspect-slot-{}", plain(at(offer, "/slot")?));
        let inspected = activate(seat, Target::Component(&slot))?;
        ensure!(
            at(&inspected, "/table/market_inspection/name")? == at(offer, "/player/name")?
                && names(&inspected, "choice")?.is_empty(),
            "Read-only offer inspection must identify the face"
        );
    }
    activate(seat, Target::Component("close-inspection"))?;
    let opened = activate(seat, Target::Component("inspect-on-deck"))?;
    let inspected = at(&opened, "/table/on_deck_inspection")?;
    let card = if truthy(inspected) {
        Some(at(inspected, "/card")?)
    } else {
        None
    };
    ensure!(
        card == reserved,
        "My On Deck must expose only the viewing manager's reserved face"
    );
    let returned = activate(seat, Target::Component("close-inspection"))?;
    ensure!(
        at(&returned, "/observation")? == view && digest(save)? == before,
        "Read-only inspections must retain the exact pending position"
    );
    Ok(())
}

/// Both manager seats on `seed`'s deal under `root`: private setup, read-only
/// inspections, `reserving` reserving its third card and the other keeping six, and
/// the Visitor's opener.
fn replay_managers(run: &Run, root: &Path, seed: u64, reserving: Team) -> Result<OpeningReplay> {
    let save = root.join("managers.json");
    let transcript = Transcript::create(&root.join("seats.jsonl"))?;
    let seed = seed.to_string();
    let open = |team: Team, seeded: bool| {
        let mode: &[&str] = if seeded { &["--seed", &seed] } else { &[] };
        run.open_seat_in(mode, &transcript, root, &save, team.name())
    };

    let mut seats = vec![open(Team::Sf, true)?, open(Team::Ny, false)?];
    let initial_position = position(&save)?;
    let initial = fs::read(&save)?;
    let replies = seats
        .iter_mut()
        .map(ManagerSeat::observe)
        .collect::<Result<Vec<_>>>()?;
    let views = replies
        .iter()
        .map(|reply| at(reply, "/observation").cloned())
        .collect::<Result<Vec<_>>>()?;
    for (team, seat) in TEAMS.into_iter().zip(&mut seats) {
        check_private(&replies[team.index()], team)?;
        read_piles(seat, &save, &views[team.index()], None)?;
    }
    let reserve = &mut seats[reserving.index()];
    let view = &views[reserving.index()];
    let hand = list(view, &format!("/rosters/{}/hand", reserving.index()))?;
    let card = hand
        .get(2)
        .context("The reserving hand has no third card")?;
    let exact = plain(at(card, "/identity")?);
    let face = format!("inspect-{exact}");
    let choice = format!("set-on-deck-{exact}");
    let before = digest(&save)?;
    let first = reserve.observe()?;
    reserve.point(revision(&first)?, &face)?;
    let hovered = reserve.observe()?;
    ensure!(
        at(&hovered, "/table/hand_inspection/card")? == card
            && !names(&hovered, "choice")?.contains(&choice),
        "Hover must disclose the exact face without enabling Set On Deck"
    );
    let confirmed = activate(reserve, Target::Component(&face))?;
    ensure!(
        names(&confirmed, "choice")?.contains(&choice) && digest(&save)? == before,
        "Selection must enable Set On Deck without committing it"
    );
    let other = hand.first().context("The reserving hand is empty")?;
    let other_face = format!("inspect-{}", plain(at(other, "/identity")?));
    reserve.point(revision(&confirmed)?, &other_face)?;
    let hovered = reserve.observe()?;
    ensure!(
        at(&hovered, "/table/hand_inspection/card")? == other
            && names(&hovered, "choice")?.contains(&choice),
        "The card being read must be independent of the selected player"
    );
    read_piles(reserve, &save, view, None)?;
    ensure!(
        names(&reserve.observe()?, "choice")?.contains(&choice),
        "Returning from an inspection must retain the selected player"
    );
    activate(reserve, Target::Choice(&choice))?;
    let pending_digest = digest(&save)?;
    let pending_replies = seats
        .iter_mut()
        .map(ManagerSeat::observe)
        .collect::<Result<Vec<_>>>()?;
    for (team, seat) in TEAMS.into_iter().zip(&mut seats) {
        let reply = &pending_replies[team.index()];
        check_private(reply, team)?;
        let view = at(reply, "/observation")?;
        ensure!(
            *at(
                view,
                &format!("/rosters/{}/on_deck_count", reserving.index())
            )? == 1,
            "Both managers should see the public On Deck count"
        );
        let reserved = (team == reserving).then_some(card);
        read_piles(seat, &save, view, reserved)?;
    }
    let pending_views = pending_replies
        .iter()
        .map(|reply| at(reply, "/observation").cloned())
        .collect::<Result<Vec<_>>>()?;
    quit_all(seats)?;

    let mut seats = vec![open(Team::Sf, false)?, open(Team::Ny, false)?];
    let reopened = seats
        .iter_mut()
        .map(|seat| at(&seat.observe()?, "/observation").cloned())
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        reopened == pending_views,
        "Reopen must reproduce both views during setup"
    );
    activate(
        &mut seats[reserving.other().index()],
        Target::Choice("keep-six"),
    )?;
    let visitor = if *at(&views[0], "/standing/home")? == Team::Ny.buyer() {
        Team::Sf
    } else {
        Team::Ny
    };
    for (team, seat) in TEAMS.into_iter().zip(&mut seats) {
        let reply = seat.observe()?;
        check_private(&reply, team)?;
        let view = at(&reply, "/observation")?;
        let acting = *at(view, "/seat")? == visitor.buyer();
        ensure!(
            *at(view, "/acting_manager")? == visitor.buyer()
                && view.get("opening_setup").is_none()
                && at(view, &format!("/rosters/{}", team.other().index()))?
                    .get("hand")
                    .is_none()
                && truthy(at(view, "/decision")?) == acting
                && names(&reply, "choice")?.is_empty(),
            "Visitor must own the opener after setup"
        );
        if acting {
            ensure!(
                *at(view, "/decision/decision")? == "play_card"
                    && list(view, "/decision/hand")?.len() == 6,
                "The Visitor must be able to play from the dealt six"
            );
        }
        let components = names(&reply, "component")?;
        ensure!(
            [
                "inspect-buy-row",
                "inspect-on-deck",
                "inspect-sf-dugout",
                "inspect-ny-dugout"
            ]
            .iter()
            .all(|name| components.contains(*name)),
            "Both seats need read-only inspections at the opener"
        );
    }
    quit_all(seats)?;
    Ok(OpeningReplay {
        initial_position,
        initial,
        pending_digest,
        opener_digest: digest(&save)?,
        offers: list(&views[0], "/offers")?.clone(),
    })
}

/// One opening window at a client size: its desk, evidence directory and the
/// route's pointer, key and capture steps.
struct Window<'a> {
    desktop: Desktop,
    root: &'a Path,
    size: (u32, u32),
}

impl<'a> Window<'a> {
    /// `seat`'s window on `save`, opened with the launch arguments `mode`, at
    /// `(x, 0)`, its log `label.log` under `root`, resized to `size`; the wait for
    /// that client is `description`.
    fn open(
        run: &Run,
        root: &'a Path,
        (save, mode): (&Path, &[&str]),
        seat: &str,
        label: &str,
        (size, x): ((u32, u32), i32),
        description: &str,
    ) -> Result<Self> {
        let log = root.join(format!("{label}.log"));
        let launch = run.game(mode, TITLE, save, &log).seat(seat);
        let desktop = Desktop::launch(launch.origin((x, 0)).startup(STARTUP_TIMEOUT))?;
        desktop.resize_to(size, Some((x, 0)), description)?;
        Ok(Self {
            desktop,
            root,
            size,
        })
    }

    /// `capture(bounds, name, …)`: wait until every part holds and keep the frame.
    fn capture(&self, name: &str, parts: &[Part]) -> Result<RgbImage> {
        self.take(name, |image| first_failure(parts, image))
    }

    /// [`capture`](Self::capture) after an input, `before` the frame grabbed just
    /// before it; see [`Desktop::capture_from`].
    fn capture_from(&self, name: &str, parts: &[Part], before: &RgbImage) -> Result<RgbImage> {
        let path = self.path(name);
        self.desktop.capture_from(self.size, &path, parts, before)
    }

    /// Grab the frame, run `input`, then [`capture_from`](Self::capture_from) that
    /// frame; see [`Desktop::capture_after`].
    fn capture_after(
        &self,
        name: &str,
        parts: &[Part],
        input: impl FnOnce() -> Result<()>,
    ) -> Result<RgbImage> {
        let path = self.path(name);
        self.desktop.capture_after(self.size, &path, parts, input)
    }

    /// The capture `name.png` under the window's evidence directory.
    fn path(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}.png"))
    }

    /// [`capture`](Self::capture) until `check` names no failing part.
    fn take(
        &self,
        name: &str,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        let path = self.path(name);
        self.desktop.capture_until(self.size, &path, check)
    }

    /// [`take`](Self::take) after an input, `before` the frame grabbed just before
    /// it; see [`Desktop::capture_until_from`].
    fn take_from(
        &self,
        name: &str,
        before: &RgbImage,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        let path = self.path(name);
        self.desktop
            .capture_until_from(self.size, &path, before, check)
    }

    /// Grab the frame, run `input`, then [`take_from`](Self::take_from) that frame;
    /// see [`Desktop::capture_until_after`].
    fn take_after(
        &self,
        name: &str,
        input: impl FnOnce() -> Result<()>,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        let path = self.path(name);
        self.desktop
            .capture_until_after(self.size, &path, input, check)
    }

    /// Grab the frame, run `input`, then wait for `parts` without saving a capture,
    /// refusing a `before` frame where `parts` already hold.
    fn wait_after(
        &self,
        description: &str,
        parts: &[Part],
        input: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let before = self.desktop.frame(self.size)?;
        input()?;
        wait::checked_after(
            description,
            &before,
            TIMEOUT,
            || self.desktop.frame(self.size),
            |image| first_failure(parts, image).map_or(Ok(()), Err),
        )
    }

    /// Python's `settled_buy_help`: capture once the Buy Row's help rail matches the
    /// previous grab and every part holds.
    fn settled_help(&self, name: &str, parts: &[Part]) -> Result<RgbImage> {
        let path = self.path(name);
        let region = OpeningDesk::new(self.size).buy_help_rail();
        wait::capture_settled_within(&path, region, parts, None, TIMEOUT, || {
            self.desktop.frame(self.size)
        })
    }

    /// Grab the frame, run `input`, keep that frame as `…-before.png`, then
    /// [`settled_help`](Self::settled_help) refusing a `before` frame whose `parts`
    /// already hold.
    fn settled_help_after(
        &self,
        name: &str,
        parts: &[Part],
        input: impl FnOnce() -> Result<()>,
    ) -> Result<RgbImage> {
        let path = self.path(name);
        let before = self.desktop.frame(self.size)?;
        input()?;
        before.save(wait::before_path(&path))?;
        let region = OpeningDesk::new(self.size).buy_help_rail();
        wait::capture_settled_within(&path, region, parts, Some(&before), TIMEOUT, || {
            self.desktop.frame(self.size)
        })
    }

    /// The route's local `move`: rest the pointer at `point`, then 0.14 s.
    fn hover(&self, point: (i64, i64)) -> Result<()> {
        self.desktop.move_pointer(point)?;
        pause(Duration::from_millis(140))
    }

    /// `xdotool key --clearmodifiers KEY`, then `pause` seconds when given.
    fn key(&self, key: &str, pause: Option<&str>) -> Result<()> {
        let mut keys = vec!["--clearmodifiers", key];
        keys.extend(pause.map(|pause| ["sleep", pause]).into_iter().flatten());
        self.desktop.key(&keys)
    }
}

/// The ordinary window at `size` on a copy of the managers' opening, `home` at Home:
/// hover, select, read the Buy Row's help at every offer and with the keyboard, both
/// Dugouts, Set On Deck, My On Deck after reopening, the other manager keeping six
/// and the Visitor's opener. The team other than `visitor` reserves.
fn replay_desktop(
    run: &Run,
    root: &Path,
    size: (u32, u32),
    visitor: Team,
    expected: &OpeningReplay,
    home: Team,
) -> Result<()> {
    let reserving = visitor.other();
    let save = desktop_save(root, &expected.initial)?;
    let (width, height) = size;
    let desk = OpeningDesk::new(size);
    let description = format!("{} opening client", tuple(size));
    let open = |team: Team, label: &str| {
        Window::open(
            run,
            root,
            (&save, &[]),
            team.name(),
            label,
            (size, 0),
            &description,
        )
    };

    let window = open(reserving, "reserve")?;
    ensure!(
        fs::read(&save)? == expected.initial,
        "Opening must preserve the exact starting record"
    );
    // Exempt: first render of a fresh window.
    let opening = window.capture("opening-disabled", ON_DECK_DISABLED)?;
    check_home_marker(&opening, home, &format!("{width} × {height} opening"))?;
    let before = digest(&save)?;
    let read = window.capture_after("hover-without-selection", HAND_HELP, || {
        window.hover(desk.hand(441, 222))
    })?;
    check_reading(&read, HOVER_DISABLED)?;
    let selected = window.capture_after("opening-selected", ON_DECK_LIT, || {
        if size == SIZES[0] {
            // The first three Tab stops are the top three faces. Enter selects the
            // focused face, with the same pending revision as a click.
            for _ in 0..3 {
                window.key("Tab", Some("0.14"))?;
            }
            window.key("Return", None)
        } else {
            window.desktop.click(desk.hand(908, 228), 1)
        }
    })?;
    check_reading(&selected, CHOSEN_OUTLINE)?;
    // Move to a distinct pixel inside the first face so 1080 × 720, where keyboard
    // selection left the pointer at (441, 222), delivers real pointer motion (#197).
    let read = window.capture_after("selection-with-other-hover", HAND_HELP, || {
        window.hover(desk.hand(445, 222))
    })?;
    check_reading(&read, SELECTION_KEPT)?;
    window.capture_after("selection-without-hover", HAND_HELP_CLOSED, || {
        window.hover(desk.footer(440, 659))
    })?;

    window.capture_after("buy-row", BUY_ROW, || {
        window.desktop.click(desk.readings(94, 543), 1)
    })?;
    let market = window.capture_after("lower-row-buy-help", LOWER_ROW_HELP, || {
        window.hover(desk.buy_row(672, 501))
    })?;
    check_price_badges(&market)?;
    // Every offer's symbol help fits its rows (#98). The pointer first leaves the
    // faces so a capture cannot read the previous offer's help.
    let away = desk.buy_row(795, 240);
    let clear_buy_help = || -> Result<()> {
        window.settled_help_after("buy-help-cleared", BUY_HELP_CLEARED, || window.hover(away))?;
        Ok(())
    };
    let mut helps = BTreeMap::new();
    for offer in &expected.offers {
        let slot = at(offer, "/slot")?
            .as_i64()
            .context("An offer's slot is no number")?;
        let player = at(offer, "/player")?;
        clear_buy_help()?;
        let y = if slot <= 3 { 230 } else { 501 };
        let rows = if truthy(at(player, "/pinch_hitter")?) {
            BUY_HELP_TWO_ROWS
        } else {
            BUY_HELP_ONE_ROW
        };
        let shown = window.settled_help_after(&format!("buy-help-slot-{slot}"), rows, || {
            window.hover(desk.buy_row(155 + 258 * (slot - 1).rem_euclid(3), y))
        })?;
        check_buy_help_fits(&shown, &desk, slot, player)?;
        helps.insert(slot, shown);
    }
    // Keyboard focus reaches the same help. With nothing focused, the Buy Row's first
    // Tab stops are its offers in slot order. Escape closes the focused offer's help
    // and keeps the Buy Row open, and the next Tab opens the next offer's (#104).
    clear_buy_help()?;
    let last = expected
        .offers
        .last()
        .context("The Buy Row has no offers")?;
    let slot = at(last, "/slot")?
        .as_i64()
        .context("An offer's slot is no number")?;
    window.settled_help_after("buy-help-keyboard-previous", BUY_HELP_SHOWN, || {
        for _ in 1..slot {
            window.key("Tab", Some("0.14"))?;
        }
        Ok(())
    })?;
    window.settled_help_after("buy-help-escaped", BUY_HELP_ESCAPED, || {
        window.key("Escape", None)
    })?;
    // Exempt: passive dwell check expecting no change.
    // Idle focus and pointer keep it closed past the hover dwell.
    pause(Duration::from_millis(500))?;
    window.settled_help("buy-help-escaped-idle", BUY_HELP_ESCAPED)?;
    let focused = window.settled_help_after("buy-help-keyboard", BUY_HELP_SHOWN, || {
        window.key("Tab", Some("0.14"))
    })?;
    check_buy_help_fits(&focused, &desk, slot, at(last, "/player")?)?;
    let hovered = helps.get(&slot).context("The last offer was not hovered")?;
    ensure!(
        same_within(&focused, hovered, desk.buy_help_rail()),
        "Keyboard focus must show the same help as hovering {}",
        plain(at(last, "/player/name")?)
    );
    // With its help closed, Escape returns to the hand and keeps the selection.
    window.settled_help_after("buy-help-keyboard-escaped", BUY_HELP_ESCAPED, || {
        window.key("Escape", None)
    })?;
    window.capture_after("hand-after-escape", HAND_AFTER_ESCAPE, || {
        window.key("Escape", None)
    })?;
    // Escape closes hovered help the same way, and Back to hand still returns. Move
    // off the Buy Row button right after click's release pause: at 1080 × 720 that
    // button sits over offer slot 4, which would otherwise open help before hovering
    // slot 1 (#197).
    window.settled_help_after("buy-row-reopened", BUY_HELP_ESCAPED, || {
        window.desktop.click(desk.readings(94, 543), 1)?;
        window.desktop.move_pointer(away)
    })?;
    window.settled_help_after("buy-help-hovered", BUY_HELP_SHOWN, || {
        window.hover(desk.buy_row(155, 230))
    })?;
    window.settled_help_after("buy-help-hover-escaped", BUY_HELP_ESCAPED, || {
        window.key("Escape", None)
    })?;
    let back = desk.footer(967, 681);
    window.capture_after("after-market-selection", ON_DECK_LIT, || {
        window.desktop.click(back, 1)
    })?;
    for (x, name) in [(94, "sf-dugout"), (233, "ny-dugout")] {
        window.capture_after(name, INSPECTION, || {
            window.desktop.click(desk.readings(x, 580), 1)
        })?;
        window.wait_after(&format!("hand after {name}"), ON_DECK_LIT, || {
            window.desktop.click(back, 1)
        })?;
    }
    ensure!(
        digest(&save)? == before,
        "Selection and public inspections must keep the same save"
    );
    window.desktop.click(desk.footer(779, 681), 1)?;
    wait::for_digest(
        &save,
        &expected.pending_digest,
        "the exact reserved card and replacement",
    )?;
    window.desktop.close()?;

    let window = open(reserving, "reserved-reopened")?;
    // Exempt: first render of a reopened window.
    window.capture("reserved-hand-reopened", READINGS)?;
    window.capture_after("my-on-deck", INSPECTION, || {
        window.desktop.click(desk.readings(232, 543), 1)
    })?;
    ensure!(
        digest(&save)? == expected.pending_digest,
        "My On Deck inspection changed the pending save"
    );
    window.desktop.close()?;

    let window = open(visitor, "keep-reopened")?;
    // Exempt: first render of a reopened window.
    window.capture("other-manager-reopened", ON_DECK_DISABLED)?;
    let observer = window.capture_after("other-on-deck-empty", INSPECTION, || {
        window.desktop.click(desk.readings(232, 543), 1)
    })?;
    check_reading(&observer, ON_DECK_PRIVATE)?;
    window.wait_after("hand after other-on-deck-empty", ON_DECK_DISABLED, || {
        window.desktop.click(desk.footer(967, 681), 1)
    })?;
    window.desktop.click(desk.footer(967, 681), 1)?;
    wait::for_digest(&save, &expected.opener_digest, "the exact Visitor opener")?;
    window.desktop.close()?;

    let window = open(visitor, "visitor")?;
    // Exempt: first render of a fresh window; play-awaits-selection reads the same
    // initial frame without an intervening input.
    window.capture("visitor-opener", READINGS)?;
    window.capture("play-awaits-selection", ON_DECK_DISABLED)?;
    window.desktop.close()
}

/// The window every game-one desktop shows.
pub const TITLE: &str = "Baseball Highlights / Expert Game 1";
/// How long a game-one window may take to appear.
pub const STARTUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
pub const DESK_GOLD: [u8; 3] = [255, 197, 125];
pub const DISABLED: [u8; 3] = [38, 58, 61];
pub const PANEL: [u8; 3] = [23, 50, 56];
pub const BACKGROUND: [u8; 3] = [16, 38, 43];
pub const PRICE: [u8; 3] = [40, 67, 71];
/// The opening header bar in src/tabletop/field/opening.rs.
const OPENING_HEADER: [u8; 3] = [12, 32, 36];
pub const POINTED: [u8; 3] = [167, 214, 201];
