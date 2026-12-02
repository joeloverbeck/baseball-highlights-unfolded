//! `scripts/native-buy-round --pinch-hit`: all three Pinch Hitter choices through both
//! manager seats and the Dugout rail, with the SF On Deck substitution and the NY
//! blind Lineup substitution.
//!
//! Python's `scripts/native_pinch_hit.py`, readable at commit `ca9a65f`, defined what
//! is checked. SF's points come from [`OpeningDesk`] and NY's from the 1920 × 1080
//! match study, never from the game's layout code.
use crate::{
    buy_round::Team,
    checks::{GOLD as CONTROL_GOLD, Part, design_point, more_colours_than},
    desktop::{Desktop, GAME_SIZE},
    game_one::{
        DESK_GOLD, OpeningDesk, PANEL, POINTED, STARTUP_TIMEOUT, TITLE, activate, names, read_piles,
    },
    json::{at, list, plain},
    market::{FOCUS, PAPER},
    pillow::{getcolors, shows},
    run::{self, Inputs, Replay, Run, Wording},
    seat::{Target, Transcript, truthy},
    source,
    stadium::SIZES,
    wait::{self, TIMEOUT},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

const CHOICES: [&str; 3] = ["play-normally", "pinch-hit-on-deck", "pinch-hit-lineup"];

#[derive(clap::Args)]
pub struct Args {
    /// The audited owner-local art collection (default local/issue-43/assets)
    #[arg(long)]
    assets: Option<PathBuf>,
    /// An existing desktop build to use instead of building
    #[arg(long)]
    executable: Option<PathBuf>,
    /// Replay just NY's Lineup choice at 1080x720 using a full PH run's evidence
    #[arg(long, value_name = "EVIDENCE")]
    replay_from: Option<PathBuf>,
}

/// Python's pinch-hit replay messages. Python read a missing `inputs.sha256` with
/// `FileNotFoundError`.
const WORDING: Wording = Wording {
    missing_prefix: "Missing PH input digests in",
    mismatch: "Replay evidence requires the binary and asset manifest used by the full PH run",
    changed: "The executable and collection manifest must stay fixed throughout the PH replay",
};

const PASSED: &str = "Normal play, On Deck and blind Lineup passed. Both desktop substitutions \
                      matched the manager saves.";
const REPLAYED: &str = "NY's 1080x720 replay verified On Deck hover and return to hand. The \
                        Lineup choice matched the manager save.";

/// What the pinch-hit replay records and compares: its manifest and the earlier
/// evidence, worded as Python's were. Python built this checkout unless given
/// `--executable`, so evidence recorded with another game is refused.
pub fn inputs<'a>(manifest: &'a Path, replay_from: Option<&'a Path>) -> Inputs<'a> {
    Inputs::Retained {
        manifest,
        replay_from,
        wording: &WORDING,
        reuse_game: false,
    }
}

pub fn run(args: Args) -> Result<ExitCode> {
    let earlier = args.replay_from.as_deref();
    let manifest = source::collection(args.assets.as_deref())?.join("SHA256SUMS");
    let assets = source::game_collection(args.assets.as_deref());
    let replay = Replay {
        launcher: "scripts/native-buy-round --pinch-hit",
        prefix: "baseball-native-pinch-hit-",
        label: "Pinch-hit evidence",
        executable: args.executable.as_deref(),
        assets: assets.as_deref(),
    };
    let inputs = inputs(&manifest, earlier);
    let (minimum, passed) = match earlier {
        Some(_) => (GAME_SIZE, REPLAYED),
        None => (SIZES[2], PASSED),
    };
    run::replay_on(replay, minimum, inputs, |run| match earlier {
        Some(evidence) => replay_from(run, evidence),
        None => replay_all(run),
    })?;
    println!("{passed}");
    Ok(ExitCode::SUCCESS)
}

/// NY's Lineup choice at 1080 × 720 from a full run's manager saves.
fn replay_from(run: &Run, evidence: &Path) -> Result<()> {
    let pending = fs::read(evidence.join("normal-play/managers.json"))?;
    let expected = fs::read(evidence.join("pinch-hit-lineup/managers.json"))?;
    ensure!(
        expected != pending,
        "Replay evidence requires a committed NY Lineup choice"
    );
    let choice = "pinch-hit-lineup";
    desktop_choice(
        run,
        &run.evidence,
        SIZES[0],
        &pending,
        Team::Ny,
        choice,
        &expected,
    )
}

fn replay_all(run: &Run) -> Result<()> {
    let root = &run.evidence;
    let opener = deal_opener(run, root)?;
    let normal = root.join("normal-play");
    fs::create_dir(&normal)?;
    let response = manager_choice(run, &normal, &opener, Team::Sf, "ST-014", CHOICES[0])?;
    desktop_choice(
        run,
        &normal,
        SIZES[0],
        &opener,
        Team::Sf,
        CHOICES[0],
        &response,
    )?;
    for (team, outgoing, choice, pending) in [
        (Team::Sf, "ST-014", CHOICES[1], &opener),
        (Team::Ny, "ST-058", CHOICES[2], &response),
    ] {
        let branch = root.join(choice);
        fs::create_dir(&branch)?;
        let expected = manager_choice(run, &branch, pending, team, outgoing, choice)?;
        for (width, height) in SIZES {
            let evidence = branch.join(format!("{width}x{height}"));
            fs::create_dir(&evidence)?;
            desktop_choice(
                run,
                &evidence,
                (width, height),
                pending,
                team,
                choice,
                &expected,
            )?;
        }
    }
    Ok(())
}

/// Seed 0's opening with SF reserving ST-002 and NY ST-046, through both seats.
fn deal_opener(run: &Run, evidence: &Path) -> Result<Vec<u8>> {
    let save = evidence.join("opener.json");
    let transcript = Transcript::create(&evidence.join("opener-seats.jsonl"))?;
    let mut sf = run.open_seat_in(&["--seed", "0"], &transcript, evidence, &save, "sf")?;
    let mut ny = run.open_seat_in(&[], &transcript, evidence, &save, "ny")?;
    for (seat, identity) in [(&mut sf, "ST-002"), (&mut ny, "ST-046")] {
        activate(seat, Target::Component(&format!("inspect-{identity}")))?;
        activate(seat, Target::Choice(&format!("set-on-deck-{identity}")))?;
    }
    run::quit_all(vec![sf, ny])?;
    Ok(fs::read(&save)?)
}

/// The new event at `index` after `start` events, by its `event`.
fn event(events: &[Value], start: usize, index: usize) -> Result<&Value> {
    let event = events.get(start..).unwrap_or_default().get(index);
    at(
        event.context("The seat reported too few new events")?,
        "/event",
    )
}

/// `team` replaces `outgoing` by `choice` through its manager seat on a copy of
/// `pending`, the other seat watching. Returns the committed save.
fn manager_choice(
    run: &Run,
    evidence: &Path,
    pending: &[u8],
    team: Team,
    outgoing: &str,
    choice: &str,
) -> Result<Vec<u8>> {
    let save = evidence.join("managers.json");
    fs::write(&save, pending)?;
    let index = team.index();
    let transcript = Transcript::create(&evidence.join("seats.jsonl"))?;
    let open = |team: Team| run.open_seat_in(&[], &transcript, evidence, &save, team.name());
    let (mut actor, mut observer) = (open(team)?, open(team.other())?);
    let before = actor.observe()?;
    let watching = observer.observe()?;
    let view = at(&before, "/observation")?;
    let own = at(view, &format!("/rosters/{index}"))?;
    let reserved = at(own, "/on_deck")?;
    let mut hand = list(own, "/hand")?.iter();
    let outgoing = loop {
        let card = hand
            .next()
            .with_context(|| format!("No {outgoing} in the hand"))?;
        if *at(card, "/identity")? == outgoing {
            break card;
        }
    };
    let hidden = if team == Team::Ny { "ST-059" } else { "ST-010" };
    for reply in [&before, &watching] {
        // ST-009 is allowed to show ST-010's donor art without revealing the physical
        // ST-010. Strings inside strings are escaped, so only a member matches.
        ensure!(
            !serde_json::to_string(reply)?.contains(&format!("\"identity\":\"{hidden}\"")),
            "The top Lineup identity leaked before drawing"
        );
    }
    ensure!(
        at(&watching, &format!("/observation/rosters/{index}"))?
            .get("on_deck")
            .is_none(),
        "The opponent can see the reserved player"
    );
    let face = format!("inspect-{}", plain(at(outgoing, "/identity")?));
    activate(&mut actor, Target::Component(&face))?;
    let entered = activate(&mut actor, Target::Component("pinch-hit-options"))?;
    let viewport = "/table/stadium/viewport";
    ensure!(
        at(&entered, viewport)? == at(&before, viewport)?,
        "Opening the rail moved the live field"
    );
    ensure!(
        names(&entered, "choice")? == CHOICES.map(str::to_owned).into(),
        "The PH rail should compare three choices"
    );
    ensure!(
        observer.observe()? == watching,
        "The other seat observed an uncommitted PH choice"
    );
    let inspected = "/table/pinch_hit_inspection/card";
    for (name, card) in [("outgoing", outgoing), ("on-deck", reserved)] {
        let read = activate(
            &mut actor,
            Target::Component(&format!("inspect-pinch-{name}")),
        )?;
        ensure!(
            at(&read, inspected)? == card,
            "Wrong exact face on the {name} rail"
        );
    }
    read_piles(
        &mut actor,
        &save,
        view,
        Some(reserved).filter(|card| !card.is_null()),
    )?;
    let returned = activate(&mut actor, Target::Component("inspect-pinch-outgoing"))?;
    ensure!(
        at(&returned, inspected)? == outgoing
            && at(&returned, "/observation")? == view
            && fs::read(&save)? == pending,
        "Returning from an inspection lost the selected player or changed the save"
    );
    let after = activate(&mut actor, Target::Choice(choice))?;
    let after = at(&after, "/observation")?;
    let club = at(after, &format!("/rosters/{index}"))?;
    let (events, start) = (list(after, "/events")?, list(view, "/events")?.len());
    let played = |member: &str| at(club, &format!("/in_play/0/{member}"));
    if choice == CHOICES[0] {
        ensure!(
            played("card")? == outgoing
                && at(club, "/on_deck")? == reserved
                && !truthy(at(club, "/dugout")?),
            "Normal play changed either substitution source"
        );
        ensure!(
            *at(after, "/field/threatened/0/hit")? == "home_run",
            "Normal play lost its home run"
        );
    } else if choice == CHOICES[1] {
        ensure!(
            played("card")? == reserved
                && *at(club, "/on_deck_count")? == 0
                && at(club, "/lineup")? == at(own, "/lineup")?,
            "The reserved card must come directly into play"
        );
    } else {
        let lineup = || {
            at(own, "/lineup")?
                .as_i64()
                .context("The Lineup is no number")
        };
        ensure!(
            *played("card/identity")? == hidden
                && *at(club, "/lineup")? == json!(lineup()? - 1)
                && at(club, "/on_deck")? == reserved,
            "Blind PH must play the top of the Lineup and keep the reserve"
        );
    }
    if choice != CHOICES[0] {
        ensure!(
            at(club, "/dugout/0/card")? == outgoing
                && *event(events, start, 0)? == "pinch_hit"
                && *event(events, start, 1)? == "card_played",
            "The PH replacement did not resolve once"
        );
    }
    let watched = observer.observe()?;
    let watched = at(&watched, "/observation")?;
    ensure!(
        at(watched, "/field")? == at(after, "/field")?
            && at(watched, "/events")? == at(after, "/events")?,
        "The waiting seat sees different public consequences after commitment"
    );
    let committed = fs::read(&save)?;
    let mut reopened = open(team)?;
    ensure!(
        at(&reopened.observe()?, "/observation")? == after && fs::read(&save)? == committed,
        "Reopening changed the PH play or save bytes"
    );
    reopened.quit()?;
    run::quit_all(vec![actor, observer])?;
    Ok(committed)
}

/// The ordinary window at `size` on a copy of `pending` for `team`: select the
/// outgoing face, open the rail, focus it by keyboard, go back to the hand, reopen
/// the rail, read the On Deck face's help and commit `choice`, which must write
/// `expected`.
fn desktop_choice(
    run: &Run,
    evidence: &Path,
    size: (u32, u32),
    pending: &[u8],
    team: Team,
    choice: &str,
    expected: &[u8],
) -> Result<()> {
    let save = evidence.join("desktop.json");
    fs::write(&save, pending)?;
    let log = evidence.join("desktop.log");
    let launch = run.game(&[], TITLE, &save, &log).seat(team.name());
    let desktop = Desktop::launch(launch.origin((0, 0)).startup(STARTUP_TIMEOUT))?;
    desktop.resize_to(size, Some((0, 0)), "pinch-hit client size")?;
    desktop.focus()?;
    let rail = Rail::new(team, size);
    let capture = |name: &str, check: &Check| {
        let path = evidence.join(format!("{name}.png"));
        self::capture(&path, check, team, || desktop.frame(size))
    };
    let capture_after =
        |name: &str, check: &Check, input: &mut dyn FnMut() -> Result<()>| -> Result<RgbImage> {
            let path = evidence.join(format!("{name}.png"));
            let before = desktop.frame(size)?;
            input()?;
            self::capture_from(&path, check, team, &before, || desktop.frame(size))
        };
    // Exempt: first render of a fresh window.
    capture("hand", &HAND)?;
    capture_after("selected", &SELECTED, &mut || desktop.click(rail.hand, 1))?;
    capture_after("rail", &RAIL, &mut || desktop.click(rail.options, 1))?;
    let keyboard = capture_after("keyboard-focus", &KEYBOARD_FOCUS, &mut || {
        desktop.key(&["--clearmodifiers", "Tab"])
    })?;
    ensure!(
        ON_DECK_HELP.first_failure(team, &keyboard)?.is_some(),
        "The outgoing keyboard-focus frame passed the On Deck hover check"
    );
    if team == Team::Ny {
        // The pointer is away from the hand. Wait for the rail and Back's brief click
        // disclosure to close, then Enter reads the face that Back restored to focus.
        capture_after("returned-hand", &HAND, &mut || desktop.click(rail.back, 1))?;
        capture_after("returned", &SELECTED, &mut || {
            desktop.key(&["--clearmodifiers", "Return"])
        })?;
    } else {
        capture_after("returned", &SELECTED, &mut || desktop.click(rail.back, 1))?;
    }
    ensure!(
        fs::read(&save)? == pending,
        "Back to hand changed the committed position"
    );
    let before_reopen = desktop.frame(size)?;
    // On NY, PH sits over the rail's On Deck card; move off after the click and wait
    // for a settled idle rail so any hover dwell queued during click's release pause
    // has presented and cleared before `symbols` grabs its before-frame.
    desktop.click(rail.options, 1)?;
    desktop.move_pointer((5, 4))?;
    self::capture_settled_from(
        &evidence.join("rail-reopened.png"),
        &RAIL_IDLE,
        team,
        &before_reopen,
        || desktop.frame(size),
    )?;
    capture_after("symbols", &ON_DECK_HELP, &mut || {
        desktop.move_pointer(rail.face)
    })?;
    ensure!(
        fs::read(&save)? == pending,
        "The desktop rail wrote the save before commitment"
    );
    let action = if choice == CHOICES[0] {
        rail.normal
    } else {
        rail.pinch_hit
    };
    desktop.click(action, 1)?;
    wait::for_save(&save, expected, "desktop PH matches the manager save")
}

type Point = (i64, i64);

/// One seat's points on the Dugout rail at a client size, in window pixels: Python's
/// table and its `at`. SF's rail opens on the opening desk, NY's on the regulation
/// desk.
pub struct Rail {
    pub hand: Point,
    /// The box around `hand` whose colours `hand_ready` counts.
    pub sample: (Point, Point),
    pub ready: Point,
    pub ready_colour: [u8; 3],
    pub options: Point,
    /// The outgoing face's outline box.
    pub outgoing: (Point, Point),
    /// The On Deck face's outline box.
    pub on_deck: (Point, Point),
    pub hover_colour: [u8; 3],
    /// The face hovered for its symbol help, and that help's paper.
    pub face: Point,
    pub help: Point,
    pub back: Point,
    pub back_fill: Point,
    /// Play normally, and either substitution.
    pub normal: Point,
    pub pinch_hit: Point,
}

impl Rail {
    pub fn new(team: Team, size: (u32, u32)) -> Self {
        if team == Team::Sf {
            // Points are already window pixels on the opening desk's regions.
            let desk = OpeningDesk::new(size);
            let rail = |x, y| desk.pinch_rail(x, y);
            let (x, y) = desk.hand(442, 230);
            Self {
                hand: (x, y),
                sample: ((x - 15, y - 15), (x + 15, y + 15)),
                ready: desk.hand(349, 230),
                ready_colour: DESK_GOLD,
                options: desk.footer(970, 682),
                outgoing: (rail(360, 225), rail(367, 255)),
                on_deck: (rail(601, 225), rail(609, 255)),
                hover_colour: POINTED,
                face: rail(696, 240),
                help: rail(780, 533),
                back: rail(939, 682),
                back_fill: rail(843, 681),
                normal: rail(454, 432),
                pinch_hit: rail(696, 432),
            }
        } else {
            let at = |x: i64, y: i64| design_point(size, x as f64, y as f64);
            let (x, y) = (1480, 410);
            Self {
                hand: at(x, y),
                sample: (at(x - 15, y - 15), at(x + 15, y + 15)),
                ready: at(1539, 596),
                ready_colour: CONTROL_GOLD,
                options: at(1565, 601),
                outgoing: (at(1132, 505), at(1140, 535)),
                on_deck: (at(1383, 505), at(1391, 535)),
                hover_colour: CONTROL_GOLD,
                face: at(1500, 531),
                help: at(1700, 843),
                back: at(1753, 1003),
                back_fill: at(1654, 1002),
                normal: at(1753, 744),
                pinch_hit: at(1753, 744),
            }
        }
    }
}

/// The rail of seat `NY` (SF when false) at `image`'s size.
fn rail<const NY: bool>(image: &RgbImage) -> Rail {
    let team = if NY { Team::Ny } else { Team::Sf };
    Rail::new(team, image.dimensions())
}

/// Whether `outline` is drawn, and then whether any of its colours is `target`. Python's
/// `outline_has` read the colours with Pillow's `getcolors()`, which lists at most 256
/// and returns `None` past them. An outline box that crowded still shows the art
/// beneath, such as the hand's on the first frame after Options, so its outline is not
/// drawn yet. Python raised there and ended the run; every part that reads such a box
/// fails instead, so the route's wait goes on grabbing (#155).
fn outline_colours_include(
    image: &RgbImage,
    (from, to): (Point, Point),
    target: [u8; 3],
) -> Option<bool> {
    getcolors(image, (from.0, from.1, to.0, to.1), 256).map(|colours| colours.contains(&target))
}

/// Whether `outline` is drawn with `target` among its colours.
fn outline_has(image: &RgbImage, outline: (Point, Point), target: [u8; 3]) -> bool {
    outline_colours_include(image, outline, target) == Some(true)
}

/// Whether `outline` is drawn without `target`. A box that is not drawn yet fails
/// here too, never passing as an outline lacking `target`.
fn outline_lacks(image: &RgbImage, outline: (Point, Point), target: [u8; 3]) -> bool {
    outline_colours_include(image, outline, target) == Some(false)
}

/// The parts below are Python's closures split at their `and`s. A point off the frame
/// raises, as Python's `getpixel` did; an outline not drawn yet fails its part.
fn hand<const NY: bool>(image: &RgbImage) -> Result<bool> {
    let (from, to) = rail::<NY>(image).sample;
    Ok(more_colours_than(image, from, to, 50))
}

fn selected<const NY: bool>(image: &RgbImage) -> Result<bool> {
    let rail = rail::<NY>(image);
    shows(image, rail.ready, rail.ready_colour)
}

fn outgoing_gold<const NY: bool>(image: &RgbImage) -> Result<bool> {
    Ok(outline_has(image, rail::<NY>(image).outgoing, DESK_GOLD))
}

fn back_fill<const NY: bool>(image: &RgbImage) -> Result<bool> {
    shows(image, rail::<NY>(image).back_fill, PANEL)
}

fn rail_closed<const NY: bool>(image: &RgbImage) -> Result<bool> {
    Ok(!back_fill::<NY>(image)?)
}

fn unselected<const NY: bool>(image: &RgbImage) -> Result<bool> {
    Ok(!selected::<NY>(image)?)
}

fn outgoing_focus<const NY: bool>(image: &RgbImage) -> Result<bool> {
    Ok(outline_has(image, rail::<NY>(image).outgoing, FOCUS))
}

fn on_deck_outline<const NY: bool>(image: &RgbImage) -> Result<bool> {
    let rail = rail::<NY>(image);
    Ok(outline_has(image, rail.on_deck, rail.hover_colour))
}

fn on_deck_unhovered<const NY: bool>(image: &RgbImage) -> Result<bool> {
    let rail = rail::<NY>(image);
    Ok(outline_lacks(image, rail.on_deck, rail.hover_colour))
}

fn outgoing_unfocused<const NY: bool>(image: &RgbImage) -> Result<bool> {
    Ok(outline_lacks(image, rail::<NY>(image).outgoing, FOCUS))
}

fn help_paper<const NY: bool>(image: &RgbImage) -> Result<bool> {
    shows(image, rail::<NY>(image).help, PAPER)
}

/// A part that can raise, as Python's closure did on a point off the frame.
type Probe = (&'static str, fn(&RgbImage) -> Result<bool>);

/// One of the capture predicates of Python's `desktop_choice`, for SF, then NY: its
/// parts as the route reads them, and as frame checks, which have no error to give,
/// so a part fails where the route's reading raises.
pub struct Check {
    probes: [&'static [Probe]; 2],
    pub parts: [&'static [Part]; 2],
}

impl Check {
    /// The first of `team`'s parts that `image` fails, read in order and stopping
    /// there, as Python's `and` did, or the error where a part raises.
    pub fn first_failure(&self, team: Team, image: &RgbImage) -> Result<Option<&'static str>> {
        for (name, probe) in self.probes[team.index()] {
            if !probe(image)? {
                return Ok(Some(name));
            }
        }
        Ok(None)
    }
}

/// Grab frames until one passes `team`'s parts of `check`, and keep the last at
/// `path`. A frame on which a part raises ends the wait with that error.
pub fn capture(
    path: &Path,
    check: &Check,
    team: Team,
    grab: impl FnMut() -> Result<RgbImage>,
) -> Result<RgbImage> {
    capture_within(path, check, team, TIMEOUT, grab)
}

/// [`capture`] with a wait of `timeout`.
pub fn capture_within(
    path: &Path,
    check: &Check,
    team: Team,
    timeout: Duration,
    grab: impl FnMut() -> Result<RgbImage>,
) -> Result<RgbImage> {
    wait::try_capture_until(path, None, false, timeout, grab, |image| {
        check.first_failure(team, image)
    })
}

/// [`capture`] after an input, `before` the frame grabbed just before it. That frame
/// is kept beside the capture as `…-before.png`, for `scripts/frame-check` to reject.
pub fn capture_from(
    path: &Path,
    check: &Check,
    team: Team,
    before: &RgbImage,
    grab: impl FnMut() -> Result<RgbImage>,
) -> Result<RgbImage> {
    capture_guarded(path, check, team, before, false, grab)
}

/// [`capture_from`] requiring two identical consecutive grabs that pass `check`, so
/// a queued frame from before the pointer settled cannot appear on the next step.
pub fn capture_settled_from(
    path: &Path,
    check: &Check,
    team: Team,
    before: &RgbImage,
    grab: impl FnMut() -> Result<RgbImage>,
) -> Result<RgbImage> {
    capture_guarded(path, check, team, before, true, grab)
}

fn capture_guarded(
    path: &Path,
    check: &Check,
    team: Team,
    before: &RgbImage,
    settled: bool,
    grab: impl FnMut() -> Result<RgbImage>,
) -> Result<RgbImage> {
    before.save(wait::before_path(path))?;
    wait::try_capture_until(path, Some(before), settled, TIMEOUT, grab, |image| {
        check.first_failure(team, image)
    })
}

/// A check's parts for SF, then NY.
macro_rules! seats {
    ($($name:literal: $part:ident),+) => {
        Check {
            probes: [&[$(($name, $part::<false>)),+], &[$(($name, $part::<true>)),+]],
            parts: [
                &[$(($name, |image| $part::<false>(image).unwrap_or(false))),+],
                &[$(($name, |image| $part::<true>(image).unwrap_or(false))),+],
            ],
        }
    };
}

/// `hand_ready`: the hand shows more than 50 colours, with the PH rail closed and
/// the hand card unselected (#174).
pub const HAND: Check = seats!(
    "hand": hand,
    "rail closed": rail_closed,
    "unselected": unselected
);
/// The selected face's ready point: `selected.png` and `returned.png`.
pub const SELECTED: Check = seats!("selected": selected);
/// `rail_ready`.
pub const RAIL: Check = seats!(
    "outgoing outline gold": outgoing_gold,
    "Back to hand panel": back_fill
);
/// The reopened rail with no hover on the On Deck face, before hovering it for
/// symbol help (#174).
pub const RAIL_IDLE: Check = seats!(
    "outgoing outline gold": outgoing_gold,
    "Back to hand panel": back_fill,
    "On Deck unhovered": on_deck_unhovered
);
/// `keyboard-focus.png`: the outgoing outline has keyboard focus.
pub const KEYBOARD_FOCUS: Check = seats!("outgoing focus": outgoing_focus);
/// `on_deck_help`.
pub const ON_DECK_HELP: Check = seats!(
    "On Deck outline": on_deck_outline,
    "outgoing unfocused": outgoing_unfocused,
    "help paper": help_paper
);
