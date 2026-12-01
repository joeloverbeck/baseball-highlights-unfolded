//! `scripts/native-buy-round --game-one`: Expert game one through the desktop and both
//! manager seats: the full route, `--opening`, `--save-case`, `--extra-inning`,
//! `--long-extra-inning` and, in [`earned`], the earned Buy Rounds.
//!
//! Ported from `scripts/native_game_one.py` (deleted in #131), which defined what is
//! checked. The desk layout comes from [`OpeningDesk`], an independent reading of the
//! accepted design review, never from the game's layout code; the regulation and Save
//! desks are the match study's, as the Glove and stadium routes read it.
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
    stadium::{BOARD, SIZES, action_span, check_park, faces_visible, geometry, harbor_rendered},
    wait::{self, TIMEOUT},
};
use anyhow::{Context, Result, bail, ensure};
use image::{RgbImage, imageops};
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
pub struct OpeningReplay {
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
pub fn check_private(reply: &Value, team: Team) -> Result<()> {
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
pub fn replay_managers(
    run: &Run,
    root: &Path,
    seed: u64,
    reserving: Team,
) -> Result<OpeningReplay> {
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

    /// [`capture`](Self::capture) until `check` names no failing part.
    fn take(
        &self,
        name: &str,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        let path = self.root.join(format!("{name}.png"));
        self.desktop.capture_until(self.size, &path, check)
    }

    /// Python's `settled_buy_help`: capture once the Buy Row's help rail matches the
    /// previous grab and every part holds.
    fn settled_help(&self, name: &str, parts: &[Part]) -> Result<RgbImage> {
        let (left, top, right, bottom) = OpeningDesk::new(self.size).buy_help_rail();
        let mut previous: Option<RgbImage> = None;
        let path = self.root.join(format!("{name}.png"));
        self.desktop.capture_until(self.size, &path, |image| {
            let rail = imageops::crop_imm(image, left, top, right - left, bottom - top).to_image();
            let steady = previous.as_ref() == Some(&rail);
            previous = Some(rail);
            if steady {
                first_failure(parts, image)
            } else {
                Some("settled")
            }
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
pub fn replay_desktop(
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
    let opening = window.capture("opening-disabled", ON_DECK_DISABLED)?;
    check_home_marker(&opening, home, &format!("{width} × {height} opening"))?;
    let before = digest(&save)?;
    window.hover(desk.hand(441, 222))?;
    let read = window.capture("hover-without-selection", HAND_HELP)?;
    check_reading(&read, HOVER_DISABLED)?;
    if size == SIZES[0] {
        // The first three Tab stops are the top three faces. Enter selects the
        // focused face, with the same pending revision as a click.
        for _ in 0..3 {
            window.key("Tab", Some("0.14"))?;
        }
        window.key("Return", None)?;
    } else {
        window.desktop.click(desk.hand(908, 228), 1)?;
    }
    let selected = window.capture("opening-selected", ON_DECK_LIT)?;
    check_reading(&selected, CHOSEN_OUTLINE)?;
    window.hover(desk.hand(441, 222))?;
    let read = window.capture("selection-with-other-hover", HAND_HELP)?;
    check_reading(&read, SELECTION_KEPT)?;
    window.hover(desk.footer(440, 659))?;
    window.capture("selection-without-hover", HAND_HELP_CLOSED)?;

    window.desktop.click(desk.readings(94, 543), 1)?;
    window.capture("buy-row", BUY_ROW)?;
    window.hover(desk.buy_row(672, 501))?;
    let market = window.capture("lower-row-buy-help", LOWER_ROW_HELP)?;
    check_price_badges(&market)?;
    // Every offer's symbol help fits its rows (#98). The pointer first leaves the
    // faces so a capture cannot read the previous offer's help.
    let away = desk.buy_row(795, 240);
    let clear_buy_help = || -> Result<()> {
        window.hover(away)?;
        window.settled_help("buy-help-cleared", BUY_HELP_CLEARED)?;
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
        window.hover(desk.buy_row(155 + 258 * (slot - 1).rem_euclid(3), y))?;
        let rows = if truthy(at(player, "/pinch_hitter")?) {
            BUY_HELP_TWO_ROWS
        } else {
            BUY_HELP_ONE_ROW
        };
        let shown = window.settled_help(&format!("buy-help-slot-{slot}"), rows)?;
        check_buy_help_fits(&shown, &desk, slot, player)?;
        helps.insert(slot, shown);
    }
    // Keyboard focus reaches the same help. With nothing focused, the Buy Row's first
    // Tab stops are its offers in slot order.
    clear_buy_help()?;
    let last = expected
        .offers
        .last()
        .context("The Buy Row has no offers")?;
    let slot = at(last, "/slot")?
        .as_i64()
        .context("An offer's slot is no number")?;
    for _ in 0..slot {
        window.key("Tab", Some("0.14"))?;
    }
    let focused = window.settled_help("buy-help-keyboard", BUY_HELP_SHOWN)?;
    check_buy_help_fits(&focused, &desk, slot, at(last, "/player")?)?;
    let hovered = helps.get(&slot).context("The last offer was not hovered")?;
    ensure!(
        same_within(&focused, hovered, desk.buy_help_rail()),
        "Keyboard focus must show the same help as hovering {}",
        plain(at(last, "/player/name")?)
    );
    let back = desk.footer(967, 681);
    window.desktop.click(back, 1)?;
    window.capture("after-market-selection", ON_DECK_LIT)?;
    for (x, name) in [(94, "sf-dugout"), (233, "ny-dugout")] {
        window.desktop.click(desk.readings(x, 580), 1)?;
        window.capture(name, INSPECTION)?;
        window.desktop.click(back, 1)?;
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
    window.capture("reserved-hand-reopened", READINGS)?;
    window.desktop.click(desk.readings(232, 543), 1)?;
    window.capture("my-on-deck", INSPECTION)?;
    ensure!(
        digest(&save)? == expected.pending_digest,
        "My On Deck inspection changed the pending save"
    );
    window.desktop.close()?;

    let window = open(visitor, "keep-reopened")?;
    window.capture("other-manager-reopened", ON_DECK_DISABLED)?;
    window.desktop.click(desk.readings(232, 543), 1)?;
    let observer = window.capture("other-on-deck-empty", INSPECTION)?;
    check_reading(&observer, ON_DECK_PRIVATE)?;
    window.desktop.click(desk.footer(967, 681), 1)?;
    window.desktop.click(desk.footer(967, 681), 1)?;
    wait::for_digest(&save, &expected.opener_digest, "the exact Visitor opener")?;
    window.desktop.close()?;

    let window = open(visitor, "visitor")?;
    window.capture("visitor-opener", READINGS)?;
    window.capture("play-awaits-selection", ON_DECK_DISABLED)?;
    window.desktop.close()
}

/// The window every game-one desktop shows.
pub const TITLE: &str = "Baseball Highlights / Expert Game 1";
/// How long a game-one window may take to appear.
pub const STARTUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
pub const GOLD: [u8; 3] = [255, 197, 125];
pub const DISABLED: [u8; 3] = [38, 58, 61];
pub const PANEL: [u8; 3] = [23, 50, 56];
pub const BACKGROUND: [u8; 3] = [16, 38, 43];
pub const PRICE: [u8; 3] = [40, 67, 71];
/// The opening header bar in src/tabletop/field/opening.rs.
pub const HEADER: [u8; 3] = [12, 32, 36];
pub const POINTED: [u8; 3] = [167, 214, 201];

/// An independent reading of the selected opening desk (#92, D) in window pixels:
/// Python's `OpeningDesk`, which re-derives D's rules from
/// `art/manager-review/wide-layout/REVIEW.md`, not from the game.
///
/// Arguments are positions on the approved 1080 × 720 opening design. Each helper
/// keeps a point in its own region as spare width goes to the park column. At
/// 1080 × 720 every helper returns the approved position.
pub struct OpeningDesk {
    pub scale: f64,
    pub top: f64,
    pub left: f64,
    pub span: f64,
    pub face: f64,
    pub column: f64,
    /// The club readings' left, top and width.
    pub readings_at: (f64, f64, f64),
    pub help_top: f64,
    pub cards_x: f64,
    pub rail_left: f64,
    pub rail_column: f64,
}

/// The Buy Row rail between the Free Agent Deck panel and the club readings.
pub const BUY_HELP_SPAN: (i64, i64) = (132, 477);

impl OpeningDesk {
    pub fn new((width, height): (u32, u32)) -> Self {
        let (width, height) = (f64::from(width), f64::from(height));
        let scale = f64::min(width / 1080.0, height / 720.0);
        let span = f64::max(width / scale, 1080.0);
        let face = (span - 19.0 - 40.0 - 18.0 - 584.0) / 640.0;
        let (face, column, readings_at, help_top, gap) = if face >= 0.95 {
            let face = face.min(1.0);
            let column = span - 77.0 - 640.0 * face;
            let park = f64::min(column * 168.0 / 290.0, 630.0 - 108.0 - 153.0 - 14.0);
            let readings_at = (19.0 + column - 280.0, 108.0 + park + 14.0, 280.0);
            (face, column, readings_at, 108.0 + park + 14.0, 40.0)
        } else {
            let column = 290.0 + span - 1080.0;
            let help_top = 108.0 + f64::min(column * 168.0 / 290.0, 199.0) + 19.0;
            (1.0, column, (18.0, 464.0, column + 4.0), help_top, 46.0)
        };
        let cards_x = 19.0 + column + gap;
        let rail_left = cards_x - 16.0;
        Self {
            scale,
            top: (height - 720.0 * scale) / 2.0,
            left: (width - 1080.0 * scale) / 2.0,
            span,
            face,
            column,
            readings_at,
            help_top,
            cards_x,
            rail_left,
            // Rail columns narrow beside a wide park; their faces keep the hand's size.
            rail_column: f64::min(232.0, (span - 18.0 - rail_left + 10.0) / 3.0 - 10.0),
        }
    }

    fn at(&self, x: f64, y: f64) -> (i64, i64) {
        (round(x * self.scale), round(self.top + y * self.scale))
    }

    /// A point on top-row symbol help, `below_top` units under its upper edge.
    pub fn symbol_help(&self, x: i64, below_top: i64) -> (i64, i64) {
        self.at(x as f64, self.help_top + below_top as f64)
    }

    /// Footer actions right of 680 keep their distance from the right edge.
    pub fn footer(&self, x: i64, y: i64) -> (i64, i64) {
        let x = x as f64;
        self.at(
            if x >= 680.0 {
                x + self.span - 1080.0
            } else {
                x
            },
            y as f64,
        )
    }

    /// A point on the three-by-two hand grid, or on an inspected face beside the park.
    pub fn hand(&self, x: i64, y: i64) -> (i64, i64) {
        self.at(
            self.cards_x + (x - 355) as f64 * self.face,
            109.0 + (y - 109) as f64 * self.face,
        )
    }

    /// A point in the club readings panel and its four inspection buttons.
    pub fn readings(&self, x: i64, y: i64) -> (i64, i64) {
        let (left, top, width) = self.readings_at;
        let button = (width - 34.0) / 2.0;
        let (column, offset) = if x >= 163 {
            (1.0, x - 167)
        } else {
            (0.0, x - 29)
        };
        self.at(
            left + 11.0 + column * (button + 8.0) + offset as f64 * button / 130.0,
            top + y as f64 - 464.0,
        )
    }

    /// The read-only Buy Row keeps its approved offers centred on the 1080 canvas.
    pub fn buy_row(&self, x: i64, y: i64) -> (i64, i64) {
        (
            round(self.left + x as f64 * self.scale),
            round(self.top + y as f64 * self.scale),
        )
    }

    /// The Buy Row's deck, readings and help rail ends with Back to hand once wider
    /// than 1080.
    pub fn buy_rail(&self, x: i64, y: i64) -> (i64, i64) {
        let extra = self.span - 1080.0;
        self.at(x as f64 + extra + extra.min(1.0), y as f64)
    }

    /// The window box of the Buy Row rail between the deck panel and the readings.
    pub fn buy_help_rail(&self) -> Bounds {
        let (left, top) = self.buy_rail(818, BUY_HELP_SPAN.0);
        let (right, bottom) = self.buy_rail(1062, BUY_HELP_SPAN.1);
        (left as u32, top as u32, right as u32, bottom as u32)
    }

    /// A point on the pinch-hit rail beside the park.
    ///
    /// Approved columns are 232 units wide, 242 apart, with a 174-unit face 29 units
    /// in. Points keep their offset from the face's left edge; points on the face
    /// scale with it. Symbol help from y 510 starts two units in from the rail.
    pub fn pinch_rail(&self, x: i64, y: i64) -> (i64, i64) {
        let f = self.face;
        if y >= 510 {
            return self.at(self.rail_left + (x - 339) as f64, y as f64);
        }
        let column = (x - 339).div_euclid(242).clamp(0, 2);
        let mut offset = (x - (339 + 242 * column + 29)) as f64;
        if offset >= 0.0 {
            offset *= f;
        }
        let face_left = self.rail_left
            + column as f64 * (self.rail_column + 10.0)
            + (self.rail_column - 174.0 * f) / 2.0;
        let y = y as f64;
        let y = if y > 394.0 {
            y - 242.0 * (1.0 - f)
        } else if y > 152.0 {
            152.0 + (y - 152.0) * f
        } else {
            y
        };
        self.at(face_left + offset, y)
    }

    /// The header's runs row box: 340 units from x 288, spread with the client (#97).
    pub fn runs_row(&self) -> (i64, i64, i64, i64) {
        let left = 288.0 * self.span / 1080.0;
        (
            round(left * self.scale),
            round(self.top + 19.0 * self.scale),
            round((left + 340.0) * self.scale),
            round(self.top + 47.0 * self.scale),
        )
    }
}

/// The columns `xs` of row `y` whose colour `matches`.
fn columns(
    image: &RgbImage,
    xs: Range<i64>,
    y: i64,
    matches: impl Fn([u8; 3]) -> bool,
) -> Result<Vec<i64>> {
    let mut found = Vec::new();
    for x in xs {
        if matches(getpixel(image, (x, y))?) {
            found.push(x);
        }
    }
    Ok(found)
}

/// A desk point, placed for whatever client size a frame has.
pub type Place = fn(&OpeningDesk) -> (i64, i64);

/// Whether the frame shows `colour` at `place`. A predicate has no error to give, so
/// a point off the frame never matches: a wait times out and a reading fails.
fn shows(image: &RgbImage, place: Place, colour: [u8; 3]) -> bool {
    getpixel(image, place(&OpeningDesk::new(image.dimensions()))).is_ok_and(|seen| seen == colour)
}

const SET_ON_DECK: Place = |desk| desk.footer(713, 669);
/// Hand help, read on the hand grid.
const HELP_PAPER: Place = |desk| desk.symbol_help(305, 10);
/// The chosen face's outline, on the hand grid.
const CHOSEN_FACE: Place = |desk| desk.hand(815, 230);

/// What `replay_desktop` requires of a frame it already captured, named by the
/// message the route fails with.
pub const HOVER_DISABLED: Part = ("Hover must leave Set On Deck disabled", |image| {
    shows(image, SET_ON_DECK, DISABLED)
});
pub const CHOSEN_OUTLINE: Part = ("The chosen face needs a visible outline", |image| {
    shows(image, CHOSEN_FACE, GOLD)
});
pub const SELECTION_KEPT: Part = (
    "Reading another card must leave the selection and footer action visible",
    |image| shows(image, CHOSEN_FACE, GOLD) && shows(image, SET_ON_DECK, GOLD),
);
pub const ON_DECK_PRIVATE: Part = ("An opponent's On Deck face must stay private", |image| {
    shows(image, |desk| desk.hand(470, 260), BACKGROUND)
});

/// Require `reading` of `image`.
pub fn check_reading(image: &RgbImage, (message, holds): Part) -> Result<()> {
    ensure!(holds(image), "{message}");
    Ok(())
}

/// The columns of the hovered lower-row face's outline left of its price badge:
/// the route's `outline_pixels`.
fn outline_pixels(image: &RgbImage) -> Result<Vec<i64>> {
    let desk = OpeningDesk::new(image.dimensions());
    let (start, y) = desk.buy_row(767, 386);
    let (price_left, _) = desk.buy_row(774, 386);
    columns(image, start..price_left, y, |colour| colour == POINTED)
}

/// `lower-row-buy-help`: both price badges clear the deck panel and the lower-row
/// tooltip, and the lower badge the hovered face's outline.
pub fn check_price_badges(market: &RgbImage) -> Result<()> {
    let desk = OpeningDesk::new(market.dimensions());
    for badge_y in [111, 386] {
        let (start, row) = desk.buy_row(774, badge_y);
        let (end, _) = desk.buy_rail(818, badge_y);
        let last = columns(market, start..end, row, |colour| colour == PRICE)?;
        ensure!(
            last.last()
                .is_some_and(|last| end - last - 1 >= round(12.0 * desk.scale) - 1),
            "The price badge must clear the deck panel and the lower-row tooltip"
        );
    }
    let (price_left, _) = desk.buy_row(774, 386);
    let outline = outline_pixels(market)?;
    let outline = outline
        .last()
        .context("The hovered face shows no outline")?;
    ensure!(
        price_left - outline - 1 >= round(2.0 * desk.scale) - 1,
        "The price badge must also clear the hovered face's outline"
    );
    Ok(())
}

/// How many Buy Row help rows the frame shows, if its probe column is on the frame.
fn help_count(image: &RgbImage) -> Option<usize> {
    let rows = buy_help_rows(image, &OpeningDesk::new(image.dimensions()));
    rows.ok().map(|rows| rows.len())
}

/// The captures of `replay_desktop` that wait on Set On Deck disabled.
pub const ON_DECK_DISABLED: &[Part] = &[("Set On Deck disabled", |image| {
    shows(image, SET_ON_DECK, DISABLED)
})];
/// The captures that wait on Set On Deck lit.
pub const ON_DECK_LIT: &[Part] = &[("Set On Deck lit", |image| shows(image, SET_ON_DECK, GOLD))];
/// The captures that wait on hand help.
pub const HAND_HELP: &[Part] = &[("hand help", |image| shows(image, HELP_PAPER, PAPER))];
/// `selection-without-hover`: hand help gone.
pub const HAND_HELP_CLOSED: &[Part] = &[("hand help closed", |image| {
    shows(image, HELP_PAPER, BACKGROUND)
})];
/// `buy-row`: the Buy Row's deck panel.
pub const BUY_ROW: &[Part] = &[("Buy Row", |image| {
    shows(image, |desk| desk.buy_rail(829, 95), PANEL)
})];
/// `lower-row-buy-help`: its one lambda split at its `and`.
pub const LOWER_ROW_HELP: &[Part] = &[
    ("help paper", |image| {
        shows(image, |desk| desk.buy_rail(1052, 342), PAPER)
    }),
    ("hovered outline", |image| {
        outline_pixels(image).is_ok_and(|outline| !outline.is_empty())
    }),
];
/// A public inspection over the hand: Dugouts and On Deck.
pub const INSPECTION: &[Part] = &[("inspection", |image| {
    shows(image, |desk| desk.footer(888, 669), PANEL)
})];
/// The club readings beside the hand.
pub const READINGS: &[Part] = &[("readings", |image| {
    shows(image, |desk| desk.readings(42, 537), PANEL)
})];
/// `settled_buy_help(…, lambda rows: not rows)`.
pub const BUY_HELP_CLEARED: &[Part] = &[("no help", |image| help_count(image) == Some(0))];
/// `settled_buy_help(…, len(rows) == 1)`, an offer without PH.
pub const BUY_HELP_ONE_ROW: &[Part] = &[("one row", |image| help_count(image) == Some(1))];
/// `settled_buy_help(…, len(rows) == 2)`, a pinch hitter.
pub const BUY_HELP_TWO_ROWS: &[Part] = &[("two rows", |image| help_count(image) == Some(2))];
/// `settled_buy_help(…, bool)`, the keyboard's help.
pub const BUY_HELP_SHOWN: &[Part] = &[("help", |image| {
    help_count(image).is_some_and(|rows| rows > 0)
})];

/// One ink run of the runs row: its columns and how many bright pixels it holds.
struct Ink {
    left: i64,
    right: i64,
    pale: u32,
    gold: u32,
}

/// The opening header's Home marker follows its club's runs, clear of both scores
/// (#97).
///
/// The runs row reads as ink runs: two per score ("SF", "0"), then the pennant and
/// **Home** label. Bright score ink is pale (blue 160 or more); bright marker ink is
/// gold. A run holding both means a score and the marker overlap.
pub fn check_home_marker(image: &RgbImage, home: Team, name: &str) -> Result<()> {
    let desk = OpeningDesk::new(image.dimensions());
    let (left, top, right, bottom) = desk.runs_row();
    let unit = desk.scale;
    let mut runs: Vec<Ink> = Vec::new();
    for x in left..right {
        let (mut ink, mut pale, mut gold) = (false, 0, 0);
        for y in top..bottom {
            let colour = getpixel(image, (x, y))?;
            let distance: i32 = (0..3)
                .map(|i| (i32::from(colour[i]) - i32::from(HEADER[i])).abs())
                .sum();
            ink |= distance > 60;
            if colour.iter().max() > Some(&200) {
                if colour[2] >= 160 {
                    pale += 1;
                } else {
                    gold += 1;
                }
            }
        }
        if !ink {
            continue;
        }
        match runs.last_mut() {
            Some(run) if ((x - run.right) as f64) < 5.0 * unit => {
                run.right = x;
                run.pale += pale;
                run.gold += gold;
            }
            _ => runs.push(Ink {
                left: x,
                right: x,
                pale,
                gold,
            }),
        }
    }
    let shown: Vec<String> = runs
        .iter()
        .map(|run| {
            let units = |x: i64| round((x - left) as f64 / unit);
            let kind = if run.gold > 0 { "gold" } else { "pale" };
            format!("({}, {}, '{kind}')", units(run.left), units(run.right))
        })
        .collect();
    let place = format!(
        "{name}: runs row ink [{}] (units from the row's left edge)",
        shown.join(", ")
    );
    ensure!(
        runs.iter().all(|run| run.pale == 0 || run.gold == 0),
        "A score overlaps the Home marker. {place}"
    );
    let marker: Vec<usize> = (0..runs.len()).filter(|&i| runs[i].gold > 0).collect();
    ensure!(
        marker.len() == 2 && marker[1] == marker[0] + 1 && runs.len() == 6,
        "Expected both scores and one pennant and Home label. {place}"
    );
    let (pennant, label) = (marker[0], marker[1]);
    ensure!(
        pennant == if home == Team::Sf { 2 } else { 4 },
        "The Home marker must follow {}'s runs. {place}",
        home.name().to_uppercase()
    );
    ensure!(
        (runs[pennant].left - runs[pennant - 1].right) as f64 >= 6.0 * unit,
        "The pennant must clear its club's runs. {place}"
    );
    if label + 1 < runs.len() {
        ensure!(
            (runs[label + 1].left - runs[label].right) as f64 >= 12.0 * unit,
            "A visible gap must separate Home from the next score. {place}"
        );
    }
    Ok(())
}

/// One paper row of the Buy Row symbol help: its paper and window rows `top..bottom`.
pub type HelpRow = ([u8; 3], i64, i64);

/// The paper rows of the Buy Row symbol help.
///
/// The probe column lies in the frame's left padding, where only the frame's border
/// and the rule between rows interrupt the paper.
pub fn buy_help_rows(image: &RgbImage, desk: &OpeningDesk) -> Result<Vec<HelpRow>> {
    let (x, start) = desk.buy_rail(823, BUY_HELP_SPAN.0);
    let (_, end) = desk.buy_rail(823, BUY_HELP_SPAN.1);
    let mut rows: Vec<HelpRow> = Vec::new();
    for y in start..end {
        let paper = getpixel(image, (x, y))?;
        if !HELP_ROWS.contains(&paper) {
            continue;
        }
        match rows.last_mut() {
            Some(row) if row.0 == paper && row.2 == y => row.2 = y + 1,
            _ => rows.push((paper, y, y + 1)),
        }
    }
    Ok(rows)
}

/// Python's `repr` of [`buy_help_rows`]' list.
fn rows_repr(rows: &[HelpRow]) -> String {
    let rows: Vec<String> = rows
        .iter()
        .map(|([r, g, b], top, bottom)| format!("(({r}, {g}, {b}), {top}, {bottom})"))
        .collect();
    format!("[{}]", rows.join(", "))
}

/// Each symbol row keeps its text, descenders included, clear of the row's edges.
///
/// Upper-row offers open help from y 151 and lower-row offers from y 333, with 68
/// units per symbol (#44). Help for the lower row may grow upward to fit, so its
/// bottom edge stays put above the readings.
pub fn check_buy_help_fits(
    image: &RgbImage,
    desk: &OpeningDesk,
    slot: i64,
    player: &Value,
) -> Result<()> {
    let name = plain(at(player, "/name")?);
    let rows = buy_help_rows(image, desk)?;
    let count = if truthy(at(player, "/pinch_hitter")?) {
        2
    } else {
        1
    };
    ensure!(
        rows.iter()
            .map(|row| row.0)
            .eq(HELP_ROWS[..count].iter().copied()),
        "{name}'s help needs {count} alternating symbol rows, found {}",
        rows_repr(&rows)
    );
    let (_, start) = desk.buy_rail(0, BUY_HELP_SPAN.0);
    let (_, end) = desk.buy_rail(0, BUY_HELP_SPAN.1);
    let (first, last) = (rows[0], rows[rows.len() - 1]);
    ensure!(
        start < first.1 && last.2 < end,
        "{name}'s help must stay between the Free Agent Deck and the readings"
    );
    let tolerance = 3.0 * desk.scale + 1.0;
    if slot <= 3 {
        let (_, edge) = desk.buy_rail(0, 151);
        ensure!(
            ((first.1 - edge).abs() as f64) <= tolerance,
            "{name}'s help must open at the upper offer row"
        );
    } else {
        let (_, edge) = desk.buy_rail(0, 333 + 68 * count as i64);
        ensure!(
            ((last.2 - edge).abs() as f64) <= tolerance,
            "{name}'s help must end above the readings"
        );
    }
    let (left, _) = desk.buy_rail(870, 0);
    let (right, _) = desk.buy_rail(1059, 0);
    let band = round(desk.scale).max(1);
    for (paper, top, bottom) in rows {
        for y in (top..top + band).chain(bottom - band..bottom) {
            let ink = columns(image, left..right, y, |colour| colour != paper)?;
            let edge = |ink: Option<&i64>| ink.map_or("[]".to_owned(), |x| format!("[{x}]"));
            ensure!(
                ink.is_empty(),
                "{name}'s symbol text must clear its row edges; window row {y} of rows \
                 {top}..{bottom} has ink at x {}..{}",
                edge(ink.first()),
                edge(ink.last())
            );
        }
    }
    Ok(())
}

/// The prompts both seats can see once the Visitor Save settles.
pub const GAME_FINAL: &str = "Game one final";
pub const EXTRA_INNING: &str = "Commit an extra-inning card";

/// The Visitor's Save choices.
#[derive(Clone, Copy, PartialEq)]
pub enum Source {
    OnDeck,
    Lineup,
    Decline,
}

impl Source {
    pub const ALL: [Self; 3] = [Self::OnDeck, Self::Lineup, Self::Decline];

    /// The seat's choice.
    pub fn choice(self) -> &'static str {
        match self {
            Self::OnDeck => "visitor-save-on-deck",
            Self::Lineup => "visitor-save-lineup",
            Self::Decline => "decline-visitor-save",
        }
    }

    /// Its source card's match-study x, at y 743.
    fn x(self) -> f64 {
        match self {
            Self::OnDeck => 1251.0,
            Self::Lineup => 1502.0,
            Self::Decline => 1753.0,
        }
    }
}

/// One Visitor Save case: Python's `SaveCase`.
pub struct SaveCase {
    /// The `--save-case` name and evidence directory.
    pub name: &'static str,
    pub source: Source,
    pub runs: [u64; 2],
    /// The prompt both seats see after it: [`GAME_FINAL`] or [`EXTRA_INNING`].
    pub outcome: &'static str,
    /// Whether the Save's source leaves a Glove target to choose before the outcome.
    pub glove: bool,
}

impl SaveCase {
    const fn new(
        name: &'static str,
        source: Source,
        runs: [u64; 2],
        outcome: &'static str,
        glove: bool,
    ) -> Self {
        Self {
            name,
            source,
            runs,
            outcome,
            glove,
        }
    }

    pub fn extra_inning(&self) -> bool {
        self.outcome == EXTRA_INNING
    }
}

/// Every stage reads a case's expected outcome here: the manager seats, the desktop
/// and the checkpoint replay. A tie opens the extra-inning pair (#50;
/// docs/foundation/rules.md, RB 7–9).
pub const SAVE_CASES: [SaveCase; 4] = [
    SaveCase::new("decline", Source::Decline, [5, 4], GAME_FINAL, false),
    SaveCase::new("lineup", Source::Lineup, [5, 2], GAME_FINAL, false),
    SaveCase::new("on-deck", Source::OnDeck, [5, 3], GAME_FINAL, true),
    SaveCase::new("tie", Source::OnDeck, [2, 2], EXTRA_INNING, false),
];

/// A card in an extra-inning hand: its identity, the part `select_extra` names its
/// outline by, as Python's dict did, and whether selecting it offers Pinch hit.
pub type Extra = (&'static str, &'static str, bool);

macro_rules! extra {
    ($identity:literal) => {
        extra!($identity, false)
    };
    ($identity:literal, $pinch:literal) => {
        ($identity, concat!($identity, " outlined"), $pinch)
    };
}

/// Each seat's seed-61 extra-inning hand after the tied Save, SF's then NY's. The
/// manager stage checks both clubs keep a Lineup, so only the printed PH marker
/// decides Pinch hit.
pub const TIE_HANDS: [[Extra; 3]; 2] = [
    [
        extra!("ST-009", false),
        extra!("ST-015", false),
        extra!("ST-013", false),
    ],
    [
        extra!("ST-051", true),
        extra!("ST-059", true),
        extra!("ST-057", false),
    ],
];

/// `member` of each entry of the list at `pointer`, as a list: Python's
/// `[entry[member] for entry in view[…]]`.
fn each(view: &Value, pointer: &str, member: &str) -> Result<Value> {
    let found = list(view, pointer)?
        .iter()
        .map(|entry| at(entry, member).cloned())
        .collect::<Result<_>>()?;
    Ok(Value::Array(found))
}

/// The first index in the list at `pointer` whose `identity` is `identity`: Python's
/// `next(i for i, card in enumerate(…) if card["identity"] == identity)`.
fn index_of(view: &Value, pointer: &str, identity: &str) -> Result<usize> {
    for (index, card) in list(view, pointer)?.iter().enumerate() {
        if *at(card, "/identity")? == identity {
            return Ok(index);
        }
    }
    bail!("{identity} is not in {pointer}")
}

/// The fresh seed-0 desktop: its rendered opening, with the Home marker after NY's
/// runs. Returns the position it saved.
fn check_fresh_desktop(run: &Run) -> Result<Value> {
    let save = run.evidence.join("fresh-desktop.json");
    let log = run.evidence.join("fresh-desktop.log");
    let launch = run.game(&["--seed", "0"], TITLE, &save, &log).seat("sf");
    let mut desktop = Desktop::launch(launch.origin((0, 0)).startup(STARTUP_TIMEOUT))?;
    let path = run.evidence.join("fresh-desktop.png");
    let fresh = desktop.capture_running(GAME_SIZE, &path, FRESH_OPENING)?;
    check_home_marker(&fresh, Team::Ny, "Seed-0 fresh desktop")?;
    desktop.close()?;
    position(&save)
}

/// The full route: the fresh desktop, both seeded openings through the seats and at
/// every client size, regulation through the seats and replayed on the desktop, and
/// each Visitor Save case at every size.
fn play_game_one(run: &Run) -> Result<()> {
    let fresh = check_fresh_desktop(run)?;
    let mut traces = Vec::new();
    for (seed, reserving) in [(0, Team::Ny), (2, Team::Sf)] {
        let route = run.evidence.join(format!("seed-{seed}"));
        fs::create_dir(&route)?;
        traces.push(replay_managers(run, &route, seed, reserving)?);
        ensure!(
            seed != 0 || fresh == traces[0].initial_position,
            "The fresh desktop deal must match the seed-0 manager position"
        );
    }
    // The opening desk runs before regulation so a later case cannot hide it. Seed 0
    // has SF visiting and NY at Home; seed 2 the reverse.
    for (size, seed) in SIZES.into_iter().zip([0, 1, 1]) {
        let (visitor, home) = if seed == 0 {
            (Team::Sf, Team::Ny)
        } else {
            (Team::Ny, Team::Sf)
        };
        let root = client(&run.evidence, size);
        replay_desktop(run, &root, size, visitor, &traces[seed], home)?;
    }
    let regulation = run.evidence.join("regulation");
    fs::create_dir(&regulation)?;
    let initial = Some(traces[0].initial.as_slice());
    let replay = regulation_managers(run, &regulation, initial, false)?;
    for size in SIZES {
        regulation_desktop(run, &client(&regulation, size), size, &replay)?;
    }
    let known = run.evidence.join("regulation-with-reserves");
    fs::create_dir(&known)?;
    let with_reserve = regulation_managers(run, &known, initial, true)?.pending;
    let tied = tied_regulation(run, &run.evidence.join("tied-regulation"), false)?;
    let pending = [&replay.pending, &replay.pending, &with_reserve, &tied];
    for (case, pending) in SAVE_CASES.iter().zip(pending) {
        run_save_case(run, &run.evidence.join(case.name), case, pending, &SIZES)?;
    }
    Ok(())
}

/// What regulation leaves: the opener's save, the controls both seats pressed and
/// the save at the Visitor Save. Python's `(opener, trace, save)`.
pub struct Regulation {
    pub opener: Vec<u8>,
    pub trace: Vec<Click>,
    pub pending: Vec<u8>,
}

/// The seed-0 regulation through both seats under `root`, from `initial` or a fresh
/// seeded deal, both managers reserving with `reserve` or keeping six. It reopens
/// NY's pending Glove and ends at the Visitor Save.
pub fn regulation_managers(
    run: &Run,
    root: &Path,
    initial: Option<&[u8]>,
    reserve: bool,
) -> Result<Regulation> {
    let save = root.join("managers.json");
    if let Some(initial) = initial {
        fs::write(&save, initial)?;
    }
    let transcript = Transcript::create(&root.join("regulation.jsonl"))?;
    let open = |team: Team, directory: &Path, seeded: bool| {
        let mode: &[&str] = if seeded { &["--seed", "0"] } else { &[] };
        run.open_seat_in(mode, &transcript, directory, &save, team.name())
    };
    let mut seats = vec![
        open(Team::Sf, root, initial.is_none())?,
        open(Team::Ny, root, false)?,
    ];
    let mut reserved = [None, None];
    for (team, serial) in TEAMS.into_iter().zip([13, 60]) {
        let seat = &mut seats[team.index()];
        if reserve {
            let identity = format!("ST-{serial:03}");
            activate(seat, Target::Component(&format!("inspect-{identity}")))?;
            let view = activate(seat, Target::Choice(&format!("set-on-deck-{identity}")))?;
            let on_deck = format!("/observation/rosters/{}/on_deck", team.index());
            let card = at(&view, &on_deck)?;
            reserved[team.index()] = (!card.is_null()).then(|| card.clone());
        } else {
            activate(seat, Target::Choice("keep-six"))?;
        }
    }
    let opener = fs::read(&save)?;
    let visitor = seats[0].observe()?;
    activate(&mut seats[0], Target::Component("inspect-ST-002"))?;
    let view = at(&visitor, "/observation")?;
    read_piles(&mut seats[0], &save, view, reserved[0].as_ref())?;
    ensure!(
        names(&seats[0].observe()?, "choice")?.contains("play-ST-002"),
        "Returning from the opening desk must retain the Visitor's selected player"
    );

    // See tests/game_one.rs for the printed-rule expectations on both seed-0 routes.
    let sf = [2, 9, 15, 3, 14, if reserve { 1 } else { 13 }];
    let ny = [58, 46, 51, 52, 53, if reserve { 54 } else { 60 }];
    let mut trace = Vec::new();
    for (sf, ny) in sf.into_iter().zip(ny) {
        for (team, serial) in TEAMS.into_iter().zip([sf, ny]) {
            let identity = format!("ST-{serial:03}");
            let seat = &mut seats[team.index()];
            let save = &save;
            let view = Chooser { seat, team, save }.play(&mut trace, &identity)?;
            let event = at(last(&view, "/events")?, "/event")?;
            ensure!(
                *event == "threats_placed" || *event == "card_played",
                "Expected a settled play or pending Glove for {identity}"
            );
            if serial == 46 {
                reopen_glove(&mut seats, &mut trace, save, || {
                    let reopened = root.join("reopened-glove");
                    fs::create_dir(&reopened)?;
                    open(Team::Ny, &reopened, false)
                })?;
            }
        }
    }

    let choices: BTreeSet<String> = Source::ALL
        .into_iter()
        .filter(|&source| reserve || source != Source::OnDeck)
        .map(|source| source.choice().to_owned())
        .collect();
    let hits = if reserve {
        json!(["single", "single"])
    } else {
        json!(["triple"])
    };
    for (team, seat) in TEAMS.into_iter().zip(&mut seats) {
        let reply = seat.observe()?;
        let view = at(&reply, "/observation")?;
        let settled = || -> Result<bool> {
            for roster in list(view, "/rosters")? {
                if *at(roster, "/hand_count")? != 0 || list(roster, "/in_play")?.len() != 6 {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let offered = if team == Team::Sf {
            choices.clone()
        } else {
            BTreeSet::new()
        };
        ensure!(
            *at(view, "/acting_manager")? == "san_francisco"
                && names(&reply, "choice")? == offered
                && settled()?
                && each(view, "/field/diamonds", "/score")? == json!([5, 2])
                && each(view, "/field/threatened", "/hit")? == hits
                && *at(view, "/game_one_end/status")? == "visitor_save",
            "Regulation must end with only the Visitor eligible to answer Home's hits"
        );
    }
    quit_all(seats)?;
    fs::write(root.join("regulation-controls.json"), controls_json(&trace))?;
    Ok(Regulation {
        opener,
        trace,
        pending: fs::read(&save)?,
    })
}

/// NY's pending Glove after ST-046: SF observes the same field without a choice; NY,
/// reopened by `reopen`, has the same Glove, previews both identical hits without a
/// change to the save and uses its Glove.
fn reopen_glove(
    seats: &mut Vec<ManagerSeat>,
    trace: &mut Vec<Click>,
    save: &Path,
    reopen: impl FnOnce() -> Result<ManagerSeat>,
) -> Result<()> {
    let before = fs::read(save)?;
    let pending = seats[1].observe()?;
    let observer = seats[0].observe()?;
    ensure!(
        at(&pending, "/observation/field")? == at(&observer, "/observation/field")?
            && at(&observer, "/observation/decision")?.is_null()
            && {
                let components = names(&observer, "component")?;
                !components.contains("glove-hit-box-1") && !components.contains("glove-hit-box-2")
            },
        "SF must observe the public field while NY chooses its Glove box"
    );
    seats.pop().context("NY's seat is not open")?.quit()?;
    seats.push(reopen()?);
    let seat = &mut seats[1];
    ensure!(
        at(&seat.observe()?, "/observation")? == at(&pending, "/observation")?
            && fs::read(save)? == before,
        "The returning NY manager must have the same pending Glove"
    );
    let team = Team::Ny;
    let mut ny = Chooser { seat, team, save };
    for number in 1..=2 {
        let component = format!("glove-hit-box-{number}");
        let preview = ny.seat.observe()?;
        let control = seat::first(&preview, &component, &["component"])?
            .with_context(|| format!("No {component} control"))?;
        ensure!(
            text(control, "/label")?.contains(&format!("box {number}.")),
            "The identical printed hits need distinct box labels"
        );
        ny.choose(trace, Target::Component(&component))?;
        ensure!(
            fs::read(save)? == before,
            "A Glove preview changed the live save"
        );
    }
    ny.choose(trace, Target::Choice("commit-glove-target"))?;
    Ok(())
}

/// Replay regulation's trace on the desktop at `size`, both windows side by side
/// when they fit: each face rendered over the anchored park, Play beneath it, NY's
/// Glove reopened, and both seats at the pending Save with the managers' save.
pub fn regulation_desktop(
    run: &Run,
    root: &Path,
    size: (u32, u32),
    replay: &Regulation,
) -> Result<()> {
    let save = desktop_save(root, &replay.opener)?;
    let width = size.0;
    let stadium = geometry(size);
    let desk = OpeningDesk::new(size);
    let open = |team: Team, suffix: &str| {
        let x = if team == Team::Ny && 2 * width + 32 <= 4096 {
            i32::try_from(width + 32)?
        } else {
            0
        };
        let label = format!("{}{suffix}", team.name());
        let description = format!("actual {} {} client", tuple(size), team.name());
        Window::open(
            run,
            root,
            (&save, &[]),
            team.name(),
            &label,
            (size, x),
            &description,
        )
    };
    let mut windows = vec![open(Team::Sf, "")?, open(Team::Ny, "")?];
    let mut face: Option<FaceBox> = None;
    for (step, entry) in (1..).zip(&replay.trace) {
        let name = entry.target.name();
        if name == "glove-hit-box-1" {
            windows.pop().context("NY's window")?.desktop.close()?;
            windows.push(open(Team::Ny, "-reopened-glove")?);
        }
        let window = &windows[entry.seat.index()];
        window.desktop.raise()?;
        let picture = |label: &str| format!("{step:02}-{label}");
        let path = |label: &str| root.join(format!("{}.png", picture(label)));
        let point = if let Some(serial) = name.strip_prefix("inspect-ST-") {
            let hand = format!("/clubs/{}/hand", entry.seat.index());
            let position = position(&save)?;
            let index = index_of(&position, &hand, &format!("ST-{serial}"))?;
            if step == 1 {
                window.capture(&picture("visitor-opener"), READINGS)?;
                let column = i64::try_from(index % 3)?;
                desk.hand(442 + 233 * column, if index < 3 { 230 } else { 498 })
            } else {
                let shown = *stadium.hand_faces.get(index).context("No such face")?;
                face = Some(shown);
                let count = list(&position, &hand)?.len();
                let rendered = window
                    .desktop
                    .capture_until(size, &path("hand"), |image| regulation_hand(image, count))?;
                check_park(&rendered, stadium.park)?;
                shown.center()
            }
        } else if name.starts_with("play-ST-") {
            if step == 2 {
                window.capture(&picture("visitor-play"), ON_DECK_LIT)?;
                desk.footer(780, 682)
            } else {
                let face = face.context("No face was inspected before its play")?;
                // Python's `action_span` reads the stadium's gold, not the desk's.
                let gold = crate::checks::GOLD;
                let span = |image: &RgbImage| action_span(image, face, stadium.scale, gold);
                let rendered = window.desktop.capture_until(size, &path("play"), |image| {
                    span(image).is_none().then_some("Play")
                })?;
                let (start, end) = span(&rendered).context("The play frame shows no Play")?;
                let x = face.center_x();
                window
                    .desktop
                    .move_pointer((x, (face.bottom + start) / 2))?;
                (x, (start + end) / 2)
            }
        } else if let Some(number) = name.strip_prefix("glove-hit-box-") {
            let (before, target) = if number == "1" {
                (glove::PENDING, HitBox::BOTH[0])
            } else {
                (glove::SELECTED[0], HitBox::BOTH[1])
            };
            window.capture(&picture(&format!("before-box-{number}")), before)?;
            target.point(size, false)
        } else {
            ensure!(name == "commit-glove-target", "Unknown control {name}");
            window.capture(&picture("use-glove"), glove::SELECTED[1])?;
            HitBox::BOTH[1].point(size, true)
        };
        window.desktop.click(point, 1)?;
        let description = format!("{} / {}", entry.seat.name(), entry.label);
        wait::for_digest(&save, &entry.save_digest, &description)?;
    }
    for (team, window) in TEAMS.into_iter().zip(&windows) {
        window.desktop.raise()?;
        window.capture(&format!("save-pending-{}", team.name()), SAVE_PENDING)?;
    }
    ensure!(
        fs::read(&save)? == replay.pending,
        "Desktop regulation replay differs from both manager seats"
    );
    Ok(())
}

/// The route's `hand` capture with `count` faces in hand, its one lambda split at its
/// `and`s: those faces framed, the park rendered and the board just below it.
/// Returns the part a frame fails.
pub fn regulation_hand(image: &RgbImage, count: usize) -> Option<&'static str> {
    let stadium = geometry(image.dimensions());
    let (left, _, right, bottom) = stadium.park;
    let below = (i64::from(left + right) / 2, i64::from(bottom) + 2);
    if !faces_visible(image, &stadium.hand_faces[..count.min(6)], stadium.scale) {
        Some("faces")
    } else if !harbor_rendered(image, stadium.park) {
        Some("harbor")
    } else if pixel(image, below) != Some(BOARD) {
        Some("board")
    } else {
        None
    }
}

/// The seed-61 regulation through both seats under `root`, tied 2–2 at the Visitor
/// Save. SF reserves ST-011; NY reserves ST-050 with `home_reserves`, otherwise
/// keeps six. Returns the save.
pub fn tied_regulation(run: &Run, root: &Path, home_reserves: bool) -> Result<Vec<u8>> {
    fs::create_dir(root)?;
    let save = root.join("managers.json");
    let transcript = Transcript::create(&root.join("seats.jsonl"))?;
    let mut seats = vec![
        run.open_seat_in(&["--seed", "61"], &transcript, root, &save, "sf")?,
        run.open_seat_in(&[], &transcript, root, &save, "ny")?,
    ];
    activate(&mut seats[0], Target::Component("inspect-ST-011"))?;
    activate(&mut seats[0], Target::Choice("set-on-deck-ST-011"))?;
    if home_reserves {
        activate(&mut seats[1], Target::Component("inspect-ST-050"))?;
        activate(&mut seats[1], Target::Choice("set-on-deck-ST-050"))?;
    } else {
        activate(&mut seats[1], Target::Choice("keep-six"))?;
    }
    let closer = if home_reserves { 51 } else { 50 };
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, closer)] {
        for (seat, serial) in seats.iter_mut().zip([sf, ny]) {
            seat.play(&format!("ST-{serial:03}"), activate)?;
            let reply = seat.observe()?;
            let decision = at(&reply, "/observation/decision")?;
            if !truthy(decision) {
                continue;
            }
            match at(decision, "/decision")?.as_str() {
                Some("glove") => {
                    activate(seat, Target::Component("glove-hit-box-1"))?;
                    activate(seat, Target::Choice("commit-glove-target"))?;
                }
                Some("remove_runners") => {
                    activate(seat, Target::Choice("commit-runner-targets"))?;
                }
                _ => {}
            }
        }
    }
    quit_all(seats)?;
    Ok(fs::read(&save)?)
}

/// Both seats on one save: a new case directory `root` with its `managers.json` and
/// the `seats.jsonl` both seats write.
struct Table<'a> {
    run: &'a Run<'a>,
    root: PathBuf,
    save: PathBuf,
    transcript: Transcript,
}

impl<'a> Table<'a> {
    /// Create `root`, its save holding `position`.
    fn create(run: &'a Run<'a>, root: &Path, position: &[u8]) -> Result<Self> {
        fs::create_dir(root)?;
        Self::within(run, root, position)
    }

    /// [`create`](Self::create) in the existing directory `root`.
    fn within(run: &'a Run<'a>, root: &Path, position: &[u8]) -> Result<Self> {
        let save = root.join("managers.json");
        fs::write(&save, position)?;
        let transcript = Transcript::create(&root.join("seats.jsonl"))?;
        let root = root.to_owned();
        Ok(Self {
            run,
            root,
            save,
            transcript,
        })
    }

    /// `team`'s seat, its log `<team>-agent.log` under `root`.
    fn open(&self, team: &str) -> Result<ManagerSeat> {
        let Self { run, root, .. } = self;
        run.open_seat_in(&[], &self.transcript, root, &self.save, team)
    }

    /// SF's seat, then NY's.
    fn both(&self) -> Result<[ManagerSeat; 2]> {
        Ok([self.open("sf")?, self.open("ny")?])
    }
}

/// `case`'s Visitor Save from `pending` through both seats under `root`: privacy, the
/// read-only piles, the exact On Deck reading, the Glove target when there is one,
/// the runs, wins and prompt both seats see, and reopening. Returns the save at the
/// Glove target, when there is one, and the committed save.
pub fn visitor_save_managers(
    run: &Run,
    root: &Path,
    pending: &[u8],
    case: &SaveCase,
) -> Result<Checkpoint> {
    let table = Table::create(run, root, pending)?;
    let save = table.save.clone();
    let mut seats = table.both()?;
    let [sf, ny] = &mut seats;
    let visitor = at(&sf.observe()?, "/observation")?.clone();
    let home = at(&ny.observe()?, "/observation")?.clone();
    // Python's `.get`: a missing or null face is None.
    let on_deck = |view: &Value, index: usize| -> Result<Option<Value>> {
        let found = at(view, &format!("/rosters/{index}"))?.get("on_deck");
        Ok(found.filter(|card| !card.is_null()).cloned())
    };
    let reserved = on_deck(&visitor, 0)?;
    ensure!(
        at(&home, "/rosters/0")?.get("on_deck").is_none() && at(&home, "/decision")?.is_null(),
        "Home may not see Visitor's reserved face or choose a Save"
    );
    let position = position(&save)?;
    let blind = at(last(&position, "/clubs/0/lineup")?, "/identity")?;
    let leaked = format!("\"identity\": \"{}\"", plain(blind));
    for seat in [&mut *sf, &mut *ny] {
        ensure!(
            !python_json(&seat.observe()?.to_string())?.contains(&leaked),
            "The top Lineup identity leaked before the Save"
        );
    }
    read_piles(sf, &save, &visitor, reserved.as_ref())?;
    read_piles(ny, &save, &home, on_deck(&home, 1)?.as_ref())?;
    if let Some(reserved) = reserved.as_ref().filter(|card| truthy(card)) {
        let reading = activate(sf, Target::Component("inspect-save-on-deck"))?;
        ensure!(
            at(&reading, "/table/visitor_save_inspection/card")? == reserved
                && fs::read(&save)? == pending,
            "Inspect the exact On Deck player without committing"
        );
    }
    let mut current = activate(sf, Target::Choice(case.source.choice()))?;
    let mut glove = None;
    if truthy(at(&current, "/observation/field/glove_pending")?) {
        let target = fs::read(&save)?;
        activate(sf, Target::Component("glove-hit-box-2"))?;
        read_piles(sf, &save, at(&current, "/observation")?, None)?;
        ensure!(
            names(&sf.observe()?, "choice")?.contains("commit-glove-target")
                && fs::read(&save)? == target,
            "The Glove selection and pending Save must survive inspections"
        );
        ensure!(
            names(&ny.observe()?, "choice")?.is_empty(),
            "Home cannot choose the Save's target"
        );
        current = activate(sf, Target::Choice("commit-glove-target"))?;
        glove = Some(target);
    }
    ensure!(
        glove.is_some() == case.glove,
        "The Save must leave a Glove target exactly when expected"
    );
    let result = at(&current, "/observation")?.clone();
    let extra = case.extra_inning();
    let home_reply = ny.observe()?;
    let prompt = |reply: &Value| -> Result<bool> {
        Ok(*at(reply, "/table/stadium/prompt")? == case.outcome)
    };
    let wins = if extra { json!([0, 0]) } else { json!([1, 0]) };
    ensure!(
        each(&result, "/field/diamonds", "/score")? == json!(case.runs)
            && *at(&result, "/standing/wins")? == wins
            && !truthy(at(&result, "/field/threatened")?)
            && prompt(&current)?
            && prompt(&home_reply)?
            && at(&home_reply, "/observation/field")? == at(&result, "/field")?,
        "Both seats must see the expected runs, wins and outcome"
    );
    if extra {
        check_tie(
            &visitor,
            &result,
            reserved.as_ref(),
            [&current, &home_reply],
        )?;
    }
    let committed = fs::read(&save)?;
    let mut reopened = table.open("sf")?;
    ensure!(
        *at(&reopened.observe()?, "/observation")? == result && fs::read(&save)? == committed,
        "Reopening must keep the final result and save bytes"
    );
    reopened.quit()?;
    quit_all(seats.into())?;
    Ok(Checkpoint {
        pending: pending.to_vec(),
        glove,
        committed,
    })
}

/// The cycle-only Save from the tie: the Visitor's pre-Save field had no threats and
/// a runner on each diamond, both diamonds stay, the reserved card reaches the
/// Dugout, and each seat, SF's then NY's reply, holds exactly its expected hand and
/// a Lineup.
fn check_tie(
    visitor: &Value,
    result: &Value,
    reserved: Option<&Value>,
    replies: [&Value; 2],
) -> Result<()> {
    let field = at(visitor, "/field")?;
    let runners = || -> Result<bool> {
        for diamond in list(field, "/diamonds")? {
            if !list(diamond, "/bases")?.iter().any(truthy) {
                return Ok(false);
            }
        }
        Ok(true)
    };
    ensure!(
        !truthy(at(field, "/threatened")?)
            && runners()?
            && at(result, "/field/diamonds")? == at(field, "/diamonds")?
            && Some(at(last(result, "/rosters/0/dugout")?, "/card")?) == reserved,
        "The cycle-only Save must move the card and preserve both tied diamonds"
    );
    for (team, reply) in TEAMS.into_iter().zip(replies) {
        let view = at(reply, "/observation")?;
        let mut hand = BTreeMap::new();
        for entry in list(view, "/decision/hand")? {
            let pinch = at(entry, "/pinch_hitter")?.clone();
            hand.insert(plain(at(entry, "/card/identity")?), pinch);
        }
        let expected = TIE_HANDS[team.index()]
            .map(|(identity, _, pinch)| (identity.to_owned(), Value::Bool(pinch)));
        ensure!(
            hand == BTreeMap::from(expected)
                && truthy(at(view, &format!("/rosters/{}/lineup", team.index()))?),
            "{} must hold its expected extra-inning hand and keep a Lineup",
            team.name().to_uppercase()
        );
    }
    Ok(())
}

/// A manager checkpoint: the save the desktop starts from, the save at a Visitor
/// Save's Glove target when the Save leaves one, and the committed save. For a
/// Visitor Save it starts before the Save; for the first extra pair, at the reveal.
pub struct Checkpoint {
    pub pending: Vec<u8>,
    pub glove: Option<Vec<u8>>,
    pub committed: Vec<u8>,
}

/// Python's `write_save_checkpoint`: the Glove target's save when there is one, then
/// `pending.json`. The committed save is the managers' own `managers.json`.
fn write_save_checkpoint(root: &Path, pending: &[u8], glove: Option<&[u8]>) -> Result<()> {
    if let Some(glove) = glove {
        fs::write(root.join("glove.json"), glove)?;
    }
    // Publish the pending position last so a restart can identify a complete manager run.
    publish(
        &root.join("pending.json.tmp"),
        &root.join("pending.json"),
        pending,
    )
}

/// Write `bytes` to `temporary`, then move it to `path`, so `path` appears whole.
fn publish(temporary: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    fs::write(temporary, bytes)?;
    Ok(fs::rename(temporary, path)?)
}

/// A completed manager checkpoint in `root`, with a Glove target's save when
/// `needs_glove`; each save distinct and not empty.
pub fn read_save_checkpoint(root: &Path, needs_glove: bool) -> Result<Checkpoint> {
    let (pending, committed, glove) = (
        root.join("pending.json"),
        root.join("managers.json"),
        root.join("glove.json"),
    );
    ensure!(
        pending.is_file() && committed.is_file() && (!needs_glove || glove.is_file()),
        "Missing completed manager evidence in {}",
        root.display()
    );
    let (pending, committed) = (fs::read(pending)?, fs::read(committed)?);
    let glove = if needs_glove {
        Some(fs::read(glove)?)
    } else {
        None
    };
    ensure!(
        !pending.is_empty()
            && !committed.is_empty()
            && pending != committed
            && glove
                .as_ref()
                .is_none_or(|glove| !glove.is_empty() && *glove != pending && *glove != committed),
        "Incomplete manager checkpoint in {}",
        root.display()
    );
    Ok(Checkpoint {
        pending,
        glove,
        committed,
    })
}

/// Copy `source`'s completed manager checkpoint, and its `choices.json` when
/// `with_choices`, to a new `root` and announce it.
fn restore_save_checkpoint(
    source: &Path,
    root: &Path,
    needs_glove: bool,
    with_choices: bool,
) -> Result<Checkpoint> {
    let checkpoint = read_save_checkpoint(source, needs_glove)?;
    fs::create_dir(root)?;
    fs::write(root.join("managers.json"), &checkpoint.committed)?;
    if with_choices {
        fs::write(root.join(CHOICES), fs::read(source.join(CHOICES))?)?;
    }
    write_save_checkpoint(root, &checkpoint.pending, checkpoint.glove.as_deref())?;
    println!("Replaying manager evidence from {}", source.display());
    Ok(checkpoint)
}

/// `case` from `pending` through the seats under `root`, then on the desktop at each
/// of `sizes`.
fn run_save_case(
    run: &Run,
    root: &Path,
    case: &SaveCase,
    pending: &[u8],
    sizes: &[(u32, u32)],
) -> Result<()> {
    let checkpoint = visitor_save_managers(run, root, pending, case)?;
    write_save_checkpoint(root, &checkpoint.pending, checkpoint.glove.as_deref())?;
    for &size in sizes {
        visitor_save_desktop(run, &client(root, size), size, case, &checkpoint)?;
    }
    Ok(())
}

/// `case`'s Visitor Save from the checkpoint's pending save on the desktop at `size`:
/// the Save's sources, the On Deck help, the source clicked, the Glove target when
/// there is one, and the result in the Visitor's window and in Home's reopened
/// window, each matching the managers' saves.
fn visitor_save_desktop(
    run: &Run,
    root: &Path,
    size: (u32, u32),
    case: &SaveCase,
    checkpoint: &Checkpoint,
) -> Result<()> {
    let committed = &checkpoint.committed;
    let save = desktop_save(root, &checkpoint.pending)?;
    let at = |x, y| design_point(size, x, y);
    let description = format!("actual {} Save client", tuple(size));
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
    let window = open(Team::Sf, "visitor")?;
    window.capture("sources", SAVE_SOURCES)?;
    if case.source == Source::OnDeck {
        window.desktop.move_pointer(at(1250.0, 525.0))?;
        window.capture("on-deck-help", SAVE_ON_DECK_HELP)?;
    }
    window.desktop.click(at(case.source.x(), 743.0), 1)?;
    let next = checkpoint.glove.as_ref().unwrap_or(committed);
    wait::for_save(&save, next, case.source.choice())?;
    if let Some(glove) = &checkpoint.glove {
        SAVE_GLOVE.choose(&window, &save, glove, committed)?;
    }
    capture_result(&window, "visitor", Team::Sf, &save, case, committed)?;
    drop(window);
    let window = open(Team::Ny, "home-reopened")?;
    capture_result(&window, "home", Team::Ny, &save, case, committed)?;
    ensure!(
        fs::read(&save)? == *committed,
        "Reopening the result changed the save"
    );
    Ok(())
}

/// The Save's result in `team`'s window: the final Scorebook, or after a tie the
/// extra-inning commitment, where selecting each card offers Pinch hit only for a
/// PH-marked card and leaves the save alone.
fn capture_result(
    window: &Window,
    label: &str,
    team: Team,
    save: &Path,
    case: &SaveCase,
    committed: &[u8],
) -> Result<()> {
    if !case.extra_inning() {
        window.capture(&format!("{label}-final"), SAVE_FINAL)?;
        return Ok(());
    }
    // The extra-inning desk lacks the regulation features capture_review waits for.
    window.capture(
        &format!("{label}-extra-commitment"),
        EXTRA_COMMITMENT_OPENED,
    )?;
    for card in TIE_HANDS[team.index()] {
        let (identity, _, pinch) = card;
        let image = select_extra(window, save, team, card, &format!("{label}-{identity}-"))?;
        let desk = ExtraDesk::new(image.dimensions());
        let (expected, offered) = if pinch {
            (PANEL, "available")
        } else {
            (DISABLED, "disabled")
        };
        ensure!(
            getpixel(&image, desk.pinch_hit())? == expected,
            "Pinch hit must be {offered} with {identity} selected"
        );
    }
    ensure!(
        fs::read(save)? == committed,
        "{label} selections changed the extra-inning save"
    );
    Ok(())
}

/// Select `card` in `team`'s extra-inning hand, the captures named `prefix…`: the
/// face's outline and Commit from hand appear, and the save stays. Returns the
/// selected frame.
fn select_extra(
    window: &Window,
    save: &Path,
    team: Team,
    (identity, outlined, _): Extra,
    prefix: &str,
) -> Result<RgbImage> {
    let before = fs::read(save)?;
    let hand = format!("/clubs/{}/hand", team.index());
    let slot = index_of(&position(save)?, &hand, identity)?;
    let path = |name: &str| window.root.join(format!("{prefix}{name}.png"));
    let size = window.size;
    let unselected = window
        .desktop
        .capture_until(size, &path("before-select"), |_| None)?;
    window
        .desktop
        .click(ExtraDesk::new(size).face_point(slot), 1)?;
    // Wait for this face's outline: after an earlier selection, Commit from hand is
    // already gold.
    let grab = || window.desktop.frame(size);
    let selected = path("selected");
    let image = wait::capture_until(
        &selected,
        Some(&unselected),
        false,
        TIMEOUT,
        grab,
        |image| {
            if extra_outlined(image) != [slot] {
                Some(outlined)
            } else if !extra_shows(image, ExtraDesk::commit, GOLD) {
                Some("Commit from hand available")
            } else {
                None
            }
        },
    )?;
    ensure!(
        fs::read(save)? == before,
        "Selecting {identity} changed the save"
    );
    Ok(image)
}

/// `--extra-inning`: the first extra pair's manager checkpoint, fresh or copied from
/// `earlier`, then the desktop at `size`.
fn extra_inning(run: &Run, earlier: Option<&Path>, size: (u32, u32)) -> Result<()> {
    let checkpoint = run.evidence.join("extra-inning");
    if let Some(earlier) = earlier {
        restore_save_checkpoint(&earlier.join("extra-inning"), &checkpoint, false, false)?;
    } else {
        fs::create_dir(&checkpoint)?;
        extra_inning_managers(run, &checkpoint)?;
    }
    extra_inning_desktop(run, &client(&run.evidence, size), size, &checkpoint)
}

/// Seed 61's tie through the seats under `root`, then NY seals ST-059 from each
/// source in turn while SF's complete reply stays the same. After the On Deck pinch
/// hit SF reveals ST-009 and NY's Glove cancels the first single, 3–2. The
/// checkpoint is that reveal's save and the settled save.
fn extra_inning_managers(run: &Run, root: &Path) -> Result<()> {
    // Keep NY's known Glove for the pair. ST-051 closes regulation in its place.
    let tied = root.join("tied.json");
    fs::write(&tied, tied_regulation(run, &root.join("regulation"), true)?)?;
    {
        let transcript = Transcript::create(&root.join("visitor-save.jsonl"))?;
        let mut sf = run.open_seat_in(&[], &transcript, root, &tied, "sf")?;
        let view = activate(&mut sf, Target::Choice("decline-visitor-save"))?;
        ensure!(
            each(at(&view, "/observation")?, "/field/diamonds", "/score")? == json!([2, 2]),
            "Seed 61 must reach extra innings at 2–2"
        );
        sf.quit()?;
    }
    let tied = fs::read(&tied)?;
    let (_, sf, expected) = seal(run, root, &tied, Sealed::Hand, None)?;
    sf.quit()?;
    let (table, mut sf, _) = seal(run, root, &tied, Sealed::OnDeck, Some(&expected))?;
    let revealed = extra_play(&mut sf, "ST-009", None)?;
    ensure!(
        at(&revealed, "/observation/decision")?.is_null() && names(&revealed, "choice")?.is_empty(),
        "SF cannot select NY's Glove target"
    );
    let pending = fs::read(&table.save)?;
    sf.quit()?;

    let mut ny = table.open("ny")?;
    let view = at(&ny.observe()?, "/observation")?.clone();
    let decision = at(&view, "/decision")?;
    let [batter, defender] = list(&view, "/field/extra_pair")?.as_slice() else {
        bail!("The seat reported an extra pair that is not two cards");
    };
    let aimed = || -> Result<bool> {
        let targets = list(decision, "/targets")?;
        Ok(targets.len() == 2
            && targets
                .iter()
                .try_fold(true, |all, target| -> Result<bool> {
                    Ok(all && at(target, "/target/card")? == batter)
                })?)
    };
    ensure!(
        *at(batter, "/identity")? == "ST-009"
            && *at(defender, "/identity")? == "ST-050"
            && *at(decision, "/decision")? == "glove"
            && aimed()?,
        "NY must choose between SF's two revealed singles"
    );
    for (role, card) in [("defender", defender), ("batter", batter)] {
        let component = format!("inspect-glove-{role}");
        let inspected = activate(&mut ny, Target::Component(&component))?;
        let reading = at(&inspected, "/table/glove_inspection")?;
        ensure!(
            truthy(reading) && at(reading, "/card")? == card && fs::read(&table.save)? == pending,
            "Wrong card or changed save for {role} inspection"
        );
    }
    activate(&mut ny, Target::Component("glove-hit-box-1"))?;
    let result = activate(&mut ny, Target::Choice("commit-glove-target"))?;
    ensure!(
        each(at(&result, "/observation")?, "/field/diamonds", "/score")? == json!([3, 2]),
        "SF must win 3–2 after NY cancels the first single"
    );
    ny.quit()?;
    let committed = fs::read(&table.save)?;
    let (_, sf, _) = seal(run, root, &tied, Sealed::Lineup, Some(&expected))?;
    sf.quit()?;
    // The checkpoint is complete after the three privacy comparisons and the Glove route.
    fs::write(root.join("managers.json"), &committed)?;
    write_save_checkpoint(root, &pending, None)
}

/// Where NY's sealed ST-059 comes from: the hand, or a pinch hit from On Deck or the
/// Lineup. Python's `source`, which names its case directory.
#[derive(Clone, Copy, PartialEq)]
enum Sealed {
    Hand,
    OnDeck,
    Lineup,
}

impl Sealed {
    fn name(self) -> &'static str {
        match self {
            Self::Hand => "hand",
            Self::OnDeck => "on-deck",
            Self::Lineup => "lineup",
        }
    }
}

/// NY seals ST-059 from `source` on a copy of `tied` in `root/<source>` while SF
/// waits, and SF's complete reply equals `expected` when given. Returns the case's
/// table, SF reopened on the sealed save, and that reply.
fn seal<'a>(
    run: &'a Run,
    root: &Path,
    tied: &[u8],
    source: Sealed,
    expected: Option<&Value>,
) -> Result<(Table<'a>, ManagerSeat, Value)> {
    let name = source.name();
    let table = Table::create(run, &root.join(name), tied)?;
    let mut seats = table.both()?;
    let [sf, ny] = &mut seats;
    let before = sf.observe()?;
    activate(ny, Target::Component("inspect-ST-059"))?;
    if source != Sealed::Hand {
        activate(ny, Target::Component("pinch-hit-options"))?;
    }
    ensure!(
        sf.observe()? == before && fs::read(&table.save)? == tied,
        "Inspecting a private choice changed the other seat or save"
    );
    let choice = match source {
        Sealed::Hand => "commit-extra-ST-059".to_owned(),
        _ => format!("pinch-hit-{name}"),
    };
    let waiting = activate(ny, Target::Choice(&choice))?;
    ensure!(
        at(&waiting, "/observation/decision")?.is_null() && names(&waiting, "choice")?.is_empty(),
        "NY must wait after sealing its commitment"
    );
    let outstanding = sf.observe()?;
    let view = at(&outstanding, "/observation")?;
    ensure!(
        *at(view, "/extra_commitments")? == json!([false, true])
            && !at(view, "/field")?
                .as_object()
                .context("The seat reported a field that is not an object")?
                .contains_key("extra_pair"),
        "SF saw a card before sealing its own choice"
    );
    ensure!(
        expected.is_none_or(|expected| outstanding == *expected),
        "{name} changed the complete SF observation"
    );
    let sealed = fs::read(&table.save)?;
    quit_all(seats.into())?;
    let mut sf = table.open("sf")?;
    ensure!(
        sf.observe()? == outstanding && fs::read(&table.save)? == sealed,
        "Reopening after {name} changed the outstanding seat or save"
    );
    Ok((table, sf, outstanding))
}

/// The checkpoint's reveal on the desktop at `size` under `root`: SF only observes
/// it; NY's Glove offers both singles, selecting the first leaves the save, and Use
/// Glove settles the managers' 3–2 save and its Scorebook.
fn extra_inning_desktop(run: &Run, root: &Path, size: (u32, u32), checkpoint: &Path) -> Result<()> {
    let Checkpoint {
        pending, committed, ..
    } = read_save_checkpoint(checkpoint, false)?;
    let save = desktop_save(root, &pending)?;
    let description = format!("actual extra-inning client {}", tuple(size));
    let open = |team: Team| {
        let seat = team.name();
        Window::open(run, root, (&save, &[]), seat, seat, (size, 0), &description)
    };
    let window = open(Team::Sf)?;
    window.capture("visitor-observes-joint-reveal", EXTRA_REVEAL)?;
    ensure!(
        fs::read(&save)? == pending,
        "Visitor observation changed the pending reveal"
    );
    drop(window);
    let window = open(Team::Ny)?;
    EXTRA_GLOVE.choose(&window, &save, &pending, &committed)?;
    window.capture("settled-scorebook", EXTRA_SETTLED)?;
    Ok(())
}

/// `--long-extra-inning`'s cases: the 7–7 refill, a later blind pinch hit and the
/// 16–14 finish.
#[derive(Clone, Copy, PartialEq, clap::ValueEnum)]
pub enum Late {
    Recycle,
    PinchHit,
    Finish,
}

impl Late {
    /// The case's argument, as its evidence directory and success line name it.
    fn name(self) -> &'static str {
        match self {
            Self::Recycle => "recycle",
            Self::PinchHit => "pinch-hit",
            Self::Finish => "finish",
        }
    }
}

/// The finish's pairs after the 10–10 tie, SF's card then NY's.
const FINISH_PAIRS: [[Extra; 2]; 7] = [
    [extra!("ST-012"), extra!("ST-058")],
    [extra!("ST-014"), extra!("ST-060")],
    [extra!("ST-013"), extra!("ST-049")],
    [extra!("ST-009"), extra!("ST-057")],
    [extra!("ST-008"), extra!("ST-046")],
    [extra!("ST-001"), extra!("ST-060")],
    [extra!("ST-015"), extra!("ST-058")],
];
/// The finish's save digest after each manager choice, in a checkpoint.
const CHOICES: &str = "choices.json";

/// `--long-extra-inning case`: its manager checkpoint, fresh or copied from
/// `earlier`, then the desktop at `size`.
fn long_extra(run: &Run, earlier: Option<&Path>, case: Late, size: (u32, u32)) -> Result<()> {
    let name = format!("long-extra-{}", case.name());
    let checkpoint = run.evidence.join(&name);
    if let Some(earlier) = earlier {
        let finish = case == Late::Finish;
        restore_save_checkpoint(&earlier.join(&name), &checkpoint, false, finish)?;
    } else {
        fs::create_dir(&checkpoint)?;
        late_extra_managers(run, &checkpoint, case)?;
    }
    late_extra_desktop(run, &client(&run.evidence, size), size, &checkpoint, case)
}

/// `seat` commits `card`, from its hand or as a pinch hit from `source`. Returns
/// the seat's reply after the commitment.
fn extra_play(seat: &mut ManagerSeat, card: &str, source: Option<&str>) -> Result<Value> {
    activate(seat, Target::Component(&format!("inspect-{card}")))?;
    let Some(source) = source else {
        return activate(seat, Target::Choice(&format!("commit-extra-{card}")));
    };
    activate(seat, Target::Component("pinch-hit-options"))?;
    activate(seat, Target::Choice(&format!("pinch-hit-{source}")))
}

/// The observation of `seat`'s reply to `card`'s [`extra_play`].
fn extra_view(seat: &mut ManagerSeat, card: &str, source: Option<&str>) -> Result<Value> {
    Ok(at(&extra_play(seat, card, source)?, "/observation")?.clone())
}

/// Seed 61's tie through the seats under `root`, then SF declines the Save and the
/// extra pairs run. The two seed-61 routes start from the same legal regulation tie.
/// The long route supplies the earned final position. The other route exercises a
/// blind PH against an empty Lineup after one manager has already sealed their
/// choice. The checkpoint's pending save is the desktop's start.
fn late_extra_managers(run: &Run, root: &Path, case: Late) -> Result<()> {
    let table = Table::within(
        run,
        root,
        &tied_regulation(run, &root.join("regulation"), false)?,
    )?;
    let save = &table.save;
    let mut seats = table.both()?;
    let [sf, ny] = &mut seats;
    activate(sf, Target::Choice("decline-visitor-save"))?;
    let pinch = case == Late::PinchHit;
    if pinch {
        extra_play(sf, "ST-013", None)?;
        extra_play(ny, "ST-051", None)?;
    }
    extra_play(sf, "ST-015", None)?;
    extra_play(ny, "ST-059", Some("lineup"))?;
    for base in if pinch { &[1, 2][..] } else { &[2] } {
        activate(ny, Target::Component(&format!("runner-base-{base}")))?;
    }
    activate(ny, Target::Choice("commit-runner-targets"))?;
    let lineup = Some("lineup");
    let mut pending = Vec::new();
    if pinch {
        for (sf_card, ny_card, source) in [
            ("ST-009", "ST-057", None),
            ("ST-001", "ST-058", None),
            ("ST-008", "ST-055", None),
            ("ST-014", "ST-049", lineup),
            ("ST-008", "ST-060", None),
            ("ST-006", "ST-046", lineup),
            ("ST-014", "ST-059", lineup),
        ] {
            extra_play(sf, sf_card, source)?;
            extra_play(ny, ny_card, None)?;
            if sf_card == "ST-006" {
                activate(ny, Target::Component("glove-hit-box-1"))?;
                activate(ny, Target::Choice("commit-glove-target"))?;
            }
        }
        extra_play(ny, "ST-046", None)?;
        let before = at(&sf.observe()?, "/observation")?.clone();
        let club = at(&before, "/rosters/0")?;
        ensure!(
            *at(club, "/lineup")? == 0 && list(club, "/dugout")?.len() == 2,
            "SF must start the blind PH with a two-card Dugout and empty Lineup"
        );
        pending = fs::read(save)?;
        let after = extra_view(sf, "ST-012", lineup)?;
        let seen = list(&before, "/events")?.len();
        let events = list(&after, "/events")?.get(seen..).unwrap_or_default();
        // Python's `events[i]`: a missing event fails.
        let event = |index: usize| events.get(index).context("list index out of range");
        ensure!(
            *at(event(0)?, "/event")? == "pinch_hit"
                && *at(event(0)?, "/recycled")? == 2
                && *at(event(1)?, "/event")? == "extra_pair_revealed",
            "The sealed SF pinch hitter must recycle the Dugout and reveal with NY"
        );
    } else {
        let mut after = Value::Null;
        for (sf_card, ny_card) in [
            ("ST-009", "ST-057"),
            ("ST-013", "ST-051"),
            ("ST-008", "ST-055"),
            ("ST-014", "ST-049"),
            ("ST-001", "ST-058"),
        ] {
            extra_play(sf, sf_card, (sf_card == "ST-014").then_some("lineup"))?;
            pending = fs::read(save)?;
            after = extra_view(ny, ny_card, (ny_card == "ST-058").then_some("lineup"))?;
        }
        ensure!(
            each(&after, "/field/diamonds", "/score")? == json!([7, 7]),
            "The first late recycle must follow the 7–7 pair"
        );
        let events = list(&after, "/events")?;
        let recent = &events[events.len().saturating_sub(3)..];
        ensure!(
            each(&Value::Array(recent.to_vec()), "", "/from")?
                == json!(["dugout", "played_extra_cards", "dugout"]),
            "The 7–7 draw must use both SF recycle pools and the NY Dugout"
        );
        if case == Late::Finish {
            extra_play(sf, "ST-006", Some("on-deck"))?;
            extra_play(ny, "ST-059", None)?;
            pending = fs::read(save)?;
            let mut digests = Vec::new();
            for cards in FINISH_PAIRS {
                for (seat, (card, ..)) in [&mut *sf, &mut *ny].into_iter().zip(cards) {
                    after = extra_view(seat, card, None)?;
                    digests.push(format!("\"{}\"", digest(save)?));
                }
            }
            ensure!(
                each(&after, "/field/diamonds", "/score")? == json!([16, 14])
                    && each(&after, "/revenue", "/total")? == json!([18, 19]),
                "The long route must finish SF 16–14 with $18 and $19 in revenue"
            );
            // Python's `json.dumps(digests)` on one line.
            fs::write(root.join(CHOICES), format!("[{}]\n", digests.join(", ")))?;
        }
    }
    quit_all(seats.into())?;
    write_save_checkpoint(root, &pending, None)
}

/// The checkpoint's pending save on the desktop at `size` under `root`. The finish
/// replays each manager choice in SF's and NY's windows side by side, reading SF's
/// Dugout at 10–10 and the previous pair's help at 13–13. The other cases blindly
/// pinch hit in one window, check the recycle in progress and settle it.
fn late_extra_desktop(
    run: &Run,
    root: &Path,
    size: (u32, u32),
    checkpoint: &Path,
    case: Late,
) -> Result<()> {
    let Checkpoint {
        pending, committed, ..
    } = read_save_checkpoint(checkpoint, false)?;
    let save = desktop_save(root, &pending)?;
    let desk = ExtraDesk::new(size);
    let open = |team: Team, x: u32| {
        let description = format!("actual {} × {} {} client", size.0, size.1, team.name());
        let at = (size, i32::try_from(x)?);
        Window::open(
            run,
            root,
            (&save, &[]),
            team.name(),
            team.name(),
            at,
            &description,
        )
    };
    if case == Late::Finish {
        let digests: Vec<Value> =
            serde_json::from_str(&fs::read_to_string(checkpoint.join(CHOICES))?)?;
        ensure!(
            digests.len() == 2 * FINISH_PAIRS.len(),
            "Incomplete final continuation trace"
        );
        let windows = [open(Team::Sf, 0)?, open(Team::Ny, size.0 + 32)?];
        check_reading_header(&save, &windows[0])?;
        let mut step = 0;
        for cards in FINISH_PAIRS {
            if cards.map(|(card, ..)| card) == ["ST-001", "ST-060"] {
                check_previous_pair_help(&save, &windows[1])?;
            }
            for ((team, window), card) in TEAMS.into_iter().zip(&windows).zip(cards) {
                window.desktop.raise()?;
                let prefix = format!("{step:02}-{}-", team.name());
                window.capture(&format!("{prefix}hand"), EXTRA_TICKET_READY)?;
                select_extra(window, &save, team, card, &prefix)?;
                window
                    .desktop
                    .click(desk.at(desk.width - 130.0, 678.0), 1)?;
                let seat = team.name().to_uppercase();
                let description = format!("{seat} {} matches manager choice {}", card.0, step + 1);
                let expected = digests[step].as_str().unwrap_or_default();
                wait::for_digest(&save, expected, &description)?;
                step += 1;
            }
        }
        for (team, window) in TEAMS.into_iter().zip(windows) {
            window.capture(&format!("{}-final", team.name()), FINAL_TICKETS)?;
            window.desktop.close()?;
        }
    } else {
        let recycle = case == Late::Recycle;
        let (team, card) = if recycle {
            (Team::Ny, extra!("ST-058"))
        } else {
            (Team::Sf, extra!("ST-012"))
        };
        let window = open(team, 0)?;
        window.capture("before-recycle", EXTRA_TICKET_READY)?;
        select_extra(&window, &save, team, card, "")?;
        window
            .desktop
            .click(desk.at(desk.width - 338.0, 678.0), 1)?;
        window.capture("blind-pinch-hit", BLIND_PINCH_HIT)?;
        window.desktop.click(design_point(size, 1753.0, 741.0), 1)?;
        wait::for_save(&save, &committed, "recycle matches manager save")?;
        window.capture("in-progress", RECYCLE_IN_PROGRESS)?;
        if recycle {
            // The legal ticket works while the face-down packets are moving.
            select_extra(&window, &save, team, extra!("ST-059"), "")?;
        } else {
            let id = window.desktop.window.to_string();
            window.desktop.key(&["--window", &id, "space"])?;
        }
        let settled = if recycle {
            RECYCLE_SETTLED
        } else {
            PINCH_HIT_SETTLED
        };
        window.capture("settled", settled)?;
        window.desktop.close()?;
    }
    ensure!(
        fs::read(&save)? == committed,
        "Native final position differs from the manager checkpoint"
    );
    Ok(())
}

/// At 10–10, SF's Dugout inspection draws the opening header with two-digit runs (#97).
fn check_reading_header(save: &Path, window: &Window) -> Result<()> {
    let before = digest(save)?;
    let desk = ExtraDesk::new(window.size);
    let hand_left = 30.0 + desk.field + 26.0;
    let nav = ((desk.width - hand_left - 46.0) / 4.0).floor().min(149.0);
    window.desktop.raise()?;
    window.capture("sf-10-10", EXTRA_TICKET_READY)?;
    let dugout = desk.at(hand_left + 2.0 * (nav + 8.0) + nav / 2.0, 166.0);
    window.desktop.click(dugout, 1)?;
    let inspection = window.capture("sf-dugout-10-10", DUGOUT_HEADER)?;
    check_home_marker(&inspection, Team::Ny, "SF Dugout at 10–10")?;
    window
        .desktop
        .click(OpeningDesk::new(window.size).footer(971, 682), 1)?;
    window.capture("after-sf-dugout-10-10", EXTRA_TICKET_READY)?;
    ensure!(
        digest(save)? == before,
        "Reading SF's Dugout changed the 10–10 save"
    );
    Ok(())
}

/// At 13–13 in NY's window, hovering each public thumbnail of the previous pair
/// shows the same Average runner help as NY's private ST-056, and a private hover
/// does not pass for a thumbnail's.
fn check_previous_pair_help(save: &Path, window: &Window) -> Result<()> {
    let (desk, help) = (ExtraDesk::new(window.size), PairHelp::new(window.size));
    let before = fs::read(save)?;
    window.desktop.raise()?;
    let capture = |label: &str, parts| window.capture(&format!("13-13-ny-{label}"), parts);
    let clear = |label: &str| {
        window.desktop.move_pointer((8, 10))?;
        capture(label, HELP_CLEARED)
    };
    clear("idle")?;
    window.desktop.move_pointer(desk.face_point(1))?;
    let private = capture("private-help", PRIVATE_HELP)?;
    clear("before-average-help")?;
    // The third private card ST-056 has the same sole Average symbol as the public pair.
    window.desktop.move_pointer(desk.face_point(2))?;
    let average = pillow::crop(&capture("average-help", AVERAGE_HELP)?, help.help_box);
    for (index, team) in TEAMS.into_iter().enumerate() {
        let showing = THUMBNAIL_HELP[index];
        ensure!(
            first_failure(showing, &private).is_some(),
            "Private hand hover must fail the public-thumbnail check"
        );
        let seat = team.name();
        clear(&format!("before-{seat}-thumbnail"))?;
        window.desktop.move_pointer(help.thumbnails[index])?;
        let public = capture(&format!("{seat}-thumbnail-help"), showing)?;
        ensure!(
            pillow::crop(&public, help.help_box) == average,
            "The {} public card must show the same Average runner help as ST-056",
            seat.to_uppercase()
        );
    }
    ensure!(
        fs::read(save)? == before,
        "Reading a public thumbnail changed the save"
    );
    Ok(())
}

/// Where NY's 13–13 desk shows hand help and the previous pair's thumbnails:
/// Python's `check_previous_pair_help` points, in window pixels.
struct PairHelp {
    /// The help's first symbol row.
    first: (i64, i64),
    /// The help's second symbol row, on the second paper only when two rows show.
    second: (i64, i64),
    /// SF's and NY's thumbnail outlines, and the thumbnails themselves.
    outlines: [(i64, i64); 2],
    thumbnails: [(i64, i64); 2],
    help_box: (i64, i64, i64, i64),
}

impl PairHelp {
    fn new(size: (u32, u32)) -> Self {
        let desk = ExtraDesk::new(size);
        let left = desk.field + 56.0;
        let face = ((desk.width - left - 46.0) / 3.0).floor();
        let top = 220.0 + round(face * 1.393) as f64;
        let thumbnail_top = 143.0 + round(desk.field * 7.0 / 12.0) as f64;
        let ((help_left, help_top), (right, bottom)) =
            (desk.at(left, top), desk.at(desk.width - 22.0, top + 60.0));
        let rows = |x, ys: [f64; 2]| ys.map(|y| desk.at(x, thumbnail_top + y));
        Self {
            first: desk.at(left + 4.0, top + 12.0),
            second: desk.at(left + 4.0, top + 42.0),
            outlines: rows(26.0, [56.0, 111.0]),
            thumbnails: rows(44.0, [53.0, 108.0]),
            help_box: (help_left, help_top, right, bottom),
        }
    }
}

/// The pixel at `place` on the frame's [`PairHelp`].
fn help_pixel(image: &RgbImage, place: fn(&PairHelp) -> (i64, i64)) -> Option<[u8; 3]> {
    pixel(image, place(&PairHelp::new(image.dimensions())))
}

/// Whether a pixel `found` on the frame is not `colour`: a point off the frame
/// fails, as Pillow's `IndexError` did.
fn differs(found: Option<[u8; 3]>, colour: [u8; 3]) -> bool {
    found.is_some_and(|found| found != colour)
}

/// The help's first row on paper, its second row not the second paper: one row of
/// help, as ST-056's sole Average symbol shows.
fn average_help(image: &RgbImage) -> bool {
    help_pixel(image, |help| help.first) == Some(PAPER)
        && differs(help_pixel(image, |help| help.second), HELP_ROWS[1])
}

/// [`average_help`] with thumbnail `INDEX`'s outline gold and the other's not.
fn showing_target<const INDEX: usize>(image: &RgbImage) -> bool {
    let help = PairHelp::new(image.dimensions());
    let outline = help.outlines.map(|point| pixel(image, point));
    average_help(image)
        && outline[INDEX] == Some(SKIP_GOLD)
        && differs(outline[1 - INDEX], SKIP_GOLD)
}

/// Python's `extra_skip_color`.
fn skip_colour(image: &RgbImage) -> Option<[u8; 3]> {
    let desk = ExtraDesk::new(image.dimensions());
    pixel(image, desk.at(30.0 + desk.field - 91.0, 77.0))
}

/// `extra_ticket_ready`: Commit from hand disabled.
fn ticket_ready(image: &RgbImage) -> bool {
    extra_shows(image, ExtraDesk::commit, DISABLED)
}

/// After the recycle: no skip gold, and Commit from hand gold when `SELECTED`, else
/// disabled.
fn recycle_settled<const SELECTED: bool>(image: &RgbImage) -> bool {
    let commit = if SELECTED { GOLD } else { DISABLED };
    differs(skip_colour(image), SKIP_GOLD) && extra_shows(image, ExtraDesk::commit, commit)
}

/// `extra_ticket_ready`, as the late extra-inning desk waits for each ticket.
pub const EXTRA_TICKET_READY: &[Part] = &[("ready", ticket_ready)];
/// `blind-pinch-hit`: the Scorebook's gold border at match-study (1142, 345).
pub const BLIND_PINCH_HIT: &[Part] = &[("ready", |image| {
    glove::border_at(image, 1142.0, 345.0, &[SKIP_GOLD])
})];
/// `in-progress`: the ticket ready while the skip gold marks the recycle.
pub const RECYCLE_IN_PROGRESS: &[Part] = &[("ready", |image| {
    ticket_ready(image) && skip_colour(image) == Some(SKIP_GOLD)
})];
/// The recycle's `settled`: ST-059 selected.
pub const RECYCLE_SETTLED: &[Part] = &[("ready", recycle_settled::<true>)];
/// The blind pinch hit's `settled`, after Space.
pub const PINCH_HIT_SETTLED: &[Part] = &[("ready", recycle_settled::<false>)];
/// `sf-dugout-10-10`: the opening header bar at the desk's (10, 30).
pub const DUGOUT_HEADER: &[Part] = &[("ready", |image| {
    pixel(image, OpeningDesk::new(image.dimensions()).at(10.0, 30.0)) == Some(HEADER)
})];
/// `*-final`: Scorebook paper at match-study (1142, 363) and (1142, 458), and not at
/// (1142, 575).
pub const FINAL_TICKETS: &[Part] = &[("ready", |image| {
    let ticket = |y| glove::study_pixel(image, 1142.0, y);
    ticket(363.0) == Some(SCOREBOOK_PAPER)
        && ticket(458.0) == Some(SCOREBOOK_PAPER)
        && differs(ticket(575.0), SCOREBOOK_PAPER)
})];
/// The 13–13 `clear`: the ticket ready and no help on the first row.
pub const HELP_CLEARED: &[Part] = &[("ready", |image| {
    ticket_ready(image) && differs(help_pixel(image, |help| help.first), PAPER)
})];
/// `private-help`: two help rows.
pub const PRIVATE_HELP: &[Part] = &[("ready", |image| {
    help_pixel(image, |help| help.first) == Some(PAPER)
        && help_pixel(image, |help| help.second) == Some(HELP_ROWS[1])
})];
/// `average-help`: ST-056's one row.
pub const AVERAGE_HELP: &[Part] = &[("ready", average_help)];
/// `sf-thumbnail-help` and `ny-thumbnail-help`: one row with that thumbnail outlined.
pub const THUMBNAIL_HELP: [&[Part]; 2] = [
    &[("ready", showing_target::<0>)],
    &[("ready", showing_target::<1>)],
];

/// An independent reading of the extra-inning desk: Python's `extra_desk`. The desk
/// is at most 1280 units of the 1080 × 720 design wide, centred in the window.
pub struct ExtraDesk {
    /// The desk's width in design units.
    pub width: f64,
    /// The field's width in design units.
    pub field: f64,
    scale: f64,
    left: f64,
    top: f64,
}

impl ExtraDesk {
    pub fn new((width, height): (u32, u32)) -> Self {
        let (width, height) = (f64::from(width), f64::from(height));
        let scale = f64::min(width / 1080.0, height / 720.0);
        let desk = f64::min(width / scale, 1280.0);
        Self {
            width: desk,
            field: 328.0 + round((desk - 1080.0) * 0.53) as f64,
            scale,
            left: (width - desk * scale) / 2.0,
            top: (height - 720.0 * scale) / 2.0,
        }
    }

    /// The window point of desk point `(x, y)`.
    pub fn at(&self, x: f64, y: f64) -> (i64, i64) {
        (
            round(self.left + x * self.scale),
            round(self.top + y * self.scale),
        )
    }

    /// Hand face `slot`'s left edge and width in desk units: Python's
    /// `extra_face_span`.
    pub fn face(&self, slot: usize) -> (f64, f64) {
        let left = self.field + 56.0;
        let span = self.width - left - 22.0;
        let face = ((span - 24.0) / 3.0).floor();
        let inset = ((span - 3.0 * face - 24.0) / 2.0).floor();
        (left + inset + (face + 12.0) * slot as f64, face)
    }

    /// The middle of hand face `slot`: Python's `extra_face_point`.
    pub fn face_point(&self, slot: usize) -> (i64, i64) {
        let (left, face) = self.face(slot);
        self.at(left + face / 2.0, 300.0)
    }

    /// Where Commit from hand's colour is read.
    pub fn commit(&self) -> (i64, i64) {
        self.at(self.width - 225.0, 666.0)
    }

    /// Where Pinch hit's colour is read.
    pub fn pinch_hit(&self) -> (i64, i64) {
        self.at(self.width - 410.0, 666.0)
    }
}

/// Whether `place` on the frame's extra-inning desk shows `colour`. A predicate has
/// no error to give, so a point off the frame never matches.
fn extra_shows(image: &RgbImage, place: fn(&ExtraDesk) -> (i64, i64), colour: [u8; 3]) -> bool {
    pixel(image, place(&ExtraDesk::new(image.dimensions()))) == Some(colour)
}

/// The hand slots whose gold selection outline, 3 to 6 desk units outside the face,
/// the frame shows.
pub fn extra_outlined(image: &RgbImage) -> Vec<usize> {
    let desk = ExtraDesk::new(image.dimensions());
    (0..3)
        .filter(|&slot| pixel(image, desk.at(desk.face(slot).0 - 4.5, 300.0)) == Some(GOLD))
        .collect()
}

/// Whether the extra-inning heading starts at its margin and spans `prompt`'s width.
/// Each heading character advances 16 desk units, so a prompt one character longer
/// or shorter misses the tolerance at every client size.
fn extra_prompt_is(image: &RgbImage, prompt: &str) -> bool {
    let desk = ExtraDesk::new(image.dimensions());
    let (left, top) = desk.at(desk.field + 56.0, 92.0);
    let (right, bottom) = desk.at(desk.width - 22.0, 116.0);
    let heading = pillow::crop(image, (left, top, right, bottom));
    // Pillow's `convert("L")`, thresholded above 200, then the ink's `getbbox`.
    let ink = heading.enumerate_pixels().filter_map(|(x, _, colour)| {
        let [r, g, b] = colour.0.map(u32::from);
        ((r * 19595 + g * 38470 + b * 7471 + 0x8000) >> 16 > 200).then_some(x)
    });
    let (first, end) = ink.fold((u32::MAX, 0), |(first, end), x| {
        (first.min(x), end.max(x + 1))
    });
    let characters = prompt.chars().count() as f64;
    first < end
        && f64::from(first) / desk.scale < 6.0
        && (f64::from(end - first) / desk.scale - 16.0 * characters).abs() < 3.0
}

/// More than 50 colours within 20 pixels of the middle of each hand face.
fn extra_hand_painted(image: &RgbImage) -> bool {
    let desk = ExtraDesk::new(image.dimensions());
    (0..3).all(|slot| {
        let (x, y) = desk.face_point(slot);
        more_colours_than(image, (x - 20, y - 20), (x + 20, y + 20), 50)
    })
}

/// The unselected commitment desk, named so a timeout reports the missing part.
pub const EXTRA_COMMITMENT_OPENED: &[Part] = &[
    ("commitment prompt", |image| {
        extra_prompt_is(image, EXTRA_INNING)
    }),
    ("three painted hand faces", extra_hand_painted),
    ("Commit from hand disabled", |image| {
        extra_shows(image, ExtraDesk::commit, DISABLED)
    }),
    ("Pinch hit disabled", |image| {
        extra_shows(image, ExtraDesk::pinch_hit, DISABLED)
    }),
];

/// The fresh desktop's `opening_rendered`, split at its `and`.
pub const FRESH_OPENING: &[Part] = &[
    ("readings", |image| {
        shows(image, |desk| desk.readings(42, 537), PANEL)
    }),
    ("Set On Deck disabled", |image| {
        shows(image, SET_ON_DECK, DISABLED)
    }),
];
/// `save-pending-*`: no Glove choices and a runner on first.
pub const SAVE_PENDING: &[Part] = review!(|image| no_choices(image) && pawn_at(image, 1));
/// `sources`: the Save's source cards painted, more than 50 colours on the back.
pub const SAVE_SOURCES: &[Part] = review!(|image| {
    let size = image.dimensions();
    let start = design_point(size, 1452.0, 427.0);
    more_colours_than(image, start, design_point(size, 1552.0, 597.0), 50)
});
/// `on-deck-help`: help paper beside the hovered On Deck source.
pub const SAVE_ON_DECK_HELP: &[Part] =
    review!(|image| glove::study_pixel(image, 1700.0, 843.0) == Some(PAPER));
/// The match-study rows of the Glove actions: Python's `action_y` on the Visitor
/// Save's desk and on the first extra pair's.
const SAVE_ACTION_ROW: u16 = 736;
const EXTRA_ACTION_ROW: u16 = 803;

/// Python's `selection_is(image, BOX or None, action_y=ROW)`, 0 for neither box.
fn targets<const ROW: u16, const BOX: usize>(image: &RgbImage) -> bool {
    let selected = BOX.checked_sub(1).map(|index| HitBox::BOTH[index]);
    glove::selection_at(image, selected, f64::from(ROW))
}

/// The final Scorebook's paper at match-study (1142, 363).
fn final_scorebook(image: &RgbImage) -> bool {
    glove::study_pixel(image, 1142.0, 363.0) == Some(SCOREBOOK_PAPER)
}

/// `glove-pending`: both Save targets offered, neither selected.
pub const SAVE_GLOVE_PENDING: &[Part] = review!(targets::<SAVE_ACTION_ROW, 0>);
/// `glove-selected`: the second Save target selected.
pub const SAVE_GLOVE_SELECTED: &[Part] = review!(targets::<SAVE_ACTION_ROW, 2>);
/// `*-final`: the final Scorebook.
pub const SAVE_FINAL: &[Part] = review!(final_scorebook);

/// The extra-inning desktop's `take`: [`review!`] whose `ready` first needs the
/// Scorebook's gold border at match-study (300, 786).
macro_rules! scorebook {
    ($ready:expr) => {
        review!(|image| {
            glove::border_at(image, 300.0, 786.0, &[crate::checks::GOLD]) && $ready(image)
        })
    };
}
/// `visitor-observes-joint-reveal`: SF has no Glove choices.
pub const EXTRA_REVEAL: &[Part] = scorebook!(no_choices);
/// `home-glove`: both singles offered, neither selected.
pub const EXTRA_GLOVE_PENDING: &[Part] = scorebook!(targets::<EXTRA_ACTION_ROW, 0>);
/// `home-glove-selected`: the first single selected.
pub const EXTRA_GLOVE_SELECTED: &[Part] = scorebook!(targets::<EXTRA_ACTION_ROW, 1>);
/// `settled-scorebook`: the settled Scorebook's paper.
pub const EXTRA_SETTLED: &[Part] = scorebook!(final_scorebook);

/// One desk's Glove choice on the desktop, Python's Visitor Save and extra-inning
/// steps: the pending and selected captures, the match-study row the projections
/// end above, the target, the confirmation's match-study point, and the messages
/// for a save the selection changed and for the wait for the settled save.
struct GloveSteps {
    captures: [(&'static str, &'static [Part]); 2],
    floor: f64,
    target: HitBox,
    confirm: (f64, f64),
    messages: [&'static str; 2],
}

const SAVE_GLOVE: GloveSteps = GloveSteps {
    captures: [
        ("glove-pending", SAVE_GLOVE_PENDING),
        ("glove-selected", SAVE_GLOVE_SELECTED),
    ],
    floor: 745.0,
    target: HitBox::BOTH[1],
    confirm: (1702.0, 720.0),
    messages: ["Selecting a Save target changed the save", "Use Glove"],
};

const EXTRA_GLOVE: GloveSteps = GloveSteps {
    captures: [
        ("home-glove", EXTRA_GLOVE_PENDING),
        ("home-glove-selected", EXTRA_GLOVE_SELECTED),
    ],
    floor: 779.0,
    target: HitBox::BOTH[0],
    confirm: (1310.0, EXTRA_ACTION_ROW as f64),
    messages: [
        "Glove selection changed the save before confirmation",
        "the manager's settled extra-inning save",
    ],
};

impl GloveSteps {
    /// Capture both targets and check their projections, select the target and
    /// require that `save` still holds `held`, then confirm and wait for `settled`.
    fn choose(&self, window: &Window, save: &Path, held: &[u8], settled: &[u8]) -> Result<()> {
        let [(pending, unselected), (selected, chosen)] = self.captures;
        let [changed, settling] = self.messages;
        check_save_projections(&window.capture(pending, unselected)?, self.floor)?;
        let point = self.target.point(window.size, false);
        window.desktop.click(point, 1)?;
        window.capture(selected, chosen)?;
        ensure!(fs::read(save)? == held, "{changed}");
        let (x, y) = self.confirm;
        window.desktop.click(design_point(window.size, x, y), 1)?;
        wait::for_save(save, settled, settling)
    }
}

/// Neither Glove preview has a confirmation button in this frame. Find the bottom of
/// each paper card at its inner left edge and look for projection ink below it, down
/// to match-study row `action_top`.
pub fn check_save_projections(image: &RgbImage, action_top: f64) -> Result<()> {
    let size = image.dimensions();
    for (number, offset) in [(1, 0.0), (2, 392.0)] {
        let (edge_x, top) = design_point(size, 1130.0 + offset, 365.0);
        let (_, limit) = design_point(size, 0.0, action_top);
        let mut bottom = top - 1;
        for y in top..limit {
            if getpixel(image, (edge_x, y))? == SCOREBOOK_PAPER {
                bottom = y;
            }
        }
        ensure!(
            bottom >= top,
            "Missing Glove projection card for box {number}"
        );
        let (left, _) = design_point(size, 1137.0 + offset, 0.0);
        let (right, _) = design_point(size, 1490.0 + offset, 0.0);
        // Pillow's `crop` refuses a box that ends above its start.
        ensure!(
            limit >= bottom + 2,
            "Coordinate 'lower' is less than 'upper'"
        );
        let below = pillow::crop(image, (left, bottom + 2, right, limit));
        // The projection uses dark warm ink against the cool blue-green board.
        ensure!(
            !below.pixels().any(|colour| {
                let [red, green, blue] = colour.0;
                blue < green && green < red && red < 65
            }),
            "Glove projection text spills below box {number}"
        );
    }
    Ok(())
}
