//! `scripts/native-buy-round --game-one`: Expert game one through the desktop and both
//! manager seats. `--opening` runs here; the other cases are still
//! `scripts/native_game_one.py`'s (#128–#131).
//!
//! Ported from `scripts/native_game_one.py`, which defines what is checked. The desk
//! layout comes from [`OpeningDesk`], an independent reading of the accepted design
//! review, never from the game's layout code.
use crate::{
    buy_round::{Run, at, list, plain, position, quit_all},
    checks::{Bounds, Part, first_failure, pixel, round, same_within, scale},
    desktop::{self, Desktop, GAME_SIZE, xdotool},
    seat::{ManagerSeat, Target, Transcript, listed, revision, truthy},
    source::{Executable, evidence_directory},
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, ensure};
use image::{RgbImage, imageops};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use unfolded_dev_tools::digest;
use unfolded_seat_protocol::{Request, Status};

const LAUNCHER: &str = "scripts/native-buy-round --game-one";
const TEAMS: [&str; 2] = ["sf", "ny"];
/// The clients `--size` names.
const SIZE_NAMES: [&str; 5] = [
    "1080x720",
    "1280x800",
    "3840x2160",
    "3756x2074",
    "3440x1440",
];

#[derive(clap::Args)]
pub struct Args {
    /// The audited owner-local art collection (default local/issue-43/assets)
    #[arg(long)]
    assets: Option<PathBuf>,
    /// An existing desktop build to use instead of building
    #[arg(long)]
    executable: Option<PathBuf>,
    /// Exercise the opening desk, its inspections and the Visitor opener
    #[arg(long, required = true)]
    opening: bool,
    /// Client size for a focused case (default 1080x720). Repeat it with --opening to
    /// check several sizes on one build
    #[arg(long, value_parser = SIZE_NAMES)]
    size: Vec<String>,
    /// Resume desktop verification from completed manager evidence
    #[arg(long, value_name = "EVIDENCE")]
    replay_from: Option<PathBuf>,
}

/// What the manager seats recorded for the desktop to replay: Python's `OpeningReplay`.
pub struct OpeningReplay {
    pub initial_position: Value,
    pub initial: Vec<u8>,
    pub pending_digest: String,
    pub opener_digest: String,
    pub offers: Vec<Value>,
}

pub fn run(args: Args) -> Result<ExitCode> {
    let mut chosen: Vec<(u32, u32)> = Vec::new();
    let named = if args.size.is_empty() {
        vec!["1080x720".to_owned()]
    } else {
        args.size
    };
    for name in named {
        let (width, height) = name.split_once('x').context("A size is WIDTHxHEIGHT")?;
        let size = (width.parse()?, height.parse()?);
        if !chosen.contains(&size) {
            chosen.push(size);
        }
    }
    if chosen.len() > 1 && args.replay_from.is_some() {
        eprintln!(
            "error: Repeat --size only with --opening or --save-case, without --replay-from\n\n\
             Usage: baseball-tools game-one [OPTIONS] --opening"
        );
        return Ok(ExitCode::from(2));
    }
    let largest = (
        chosen.iter().map(|size| size.0).max().unwrap_or_default(),
        chosen.iter().map(|size| size.1).max().unwrap_or_default(),
    );
    // Python's `max(largest, GAME_SIZE)` compares the tuples, not each axis.
    desktop::check_display(LAUNCHER, largest.max(GAME_SIZE))?;
    let selected = Executable::select(args.executable.as_deref(), args.replay_from.as_deref())?;
    let root = evidence_directory("baseball-native-game-one-")?;
    println!("Game one evidence {}", root.display());
    selected.record(&root)?;
    let executable = selected.retain(&root)?.path;
    let assets = args
        .assets
        .unwrap_or_else(|| PathBuf::from("local/issue-43/assets"));
    let assets = assets
        .canonicalize()
        .or_else(|_| std::path::absolute(&assets))?;
    let manifest = assets.join("SHA256SUMS");
    let retained_manifest = root.join("assets.sha256");
    let listed_art =
        fs::read(&manifest).with_context(|| format!("Cannot read {}", manifest.display()))?;
    fs::write(&retained_manifest, listed_art)?;
    let digests = [digest(&executable)?, digest(&retained_manifest)?];
    fs::write(
        root.join("inputs.sha256"),
        format!(
            "{}  {}\n{}  {}\n",
            digests[0],
            executable.display(),
            digests[1],
            manifest.display()
        ),
    )?;
    if let Some(earlier) = &args.replay_from {
        let inputs = earlier.join("inputs.sha256");
        ensure!(
            inputs.is_file(),
            "Missing game-one input digests in {}",
            earlier.display()
        );
        let text = fs::read_to_string(&inputs)?;
        let recorded: Vec<&str> = text
            .lines()
            .map(|line| line.split("  ").next().unwrap_or_default())
            .collect();
        ensure!(
            recorded == digests,
            "Replay evidence requires the recorded executable and asset manifest. \
             Run the case without --replay-from to record fresh manager evidence."
        );
    }
    ensure!(
        args.replay_from.is_none(),
        "The opening case records fresh manager evidence"
    );
    let run = Run {
        executable: &executable,
        assets: Some(&assets),
        evidence: root.clone(),
    };
    // Seed 2 offers Derek Belanger (Average and PH) in slot 6, the longest two-row
    // symbol help (#98), at every size. The full route keeps seed 0.
    let (seed, visitor) = (2, 1);
    let route = root.join(format!("seed-{seed}"));
    fs::create_dir(&route)?;
    let trace = replay_managers(&run, &route, seed, 1 - visitor)?;
    for &(width, height) in &chosen {
        let client = root.join(format!("{width}x{height}"));
        replay_desktop(&run, &client, (width, height), visitor, &trace, "sf")?;
    }
    ensure!(
        [digest(&executable)?, digest(&manifest)?] == digests,
        "The executable and collection manifest must stay fixed throughout the replay"
    );
    let clients: Vec<String> = chosen.iter().map(|(w, h)| format!("{w}x{h}")).collect();
    println!(
        "Opening desk matched the manager save at {}.",
        clients.join(", ")
    );
    Ok(ExitCode::SUCCESS)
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
/// return a fresh settled observation, the whole reply.
pub fn activate(seat: &mut ManagerSeat, target: Target<&str>) -> Result<Value> {
    seat.activate(target)?;
    seat.observe()
}

/// Rest the seat's pointer on `component` at `revision`.
fn point(seat: &mut ManagerSeat, revision: u64, component: &str) -> Result<Value> {
    let request = Request::Point {
        revision,
        component: Some(component.to_owned()),
        choice: None,
    };
    seat.request(&request, Status::Pointed)
}

/// Seat `index` sees its own six faces and nothing of the opponent's hand or On Deck.
pub fn check_private(reply: &Value, index: usize) -> Result<()> {
    let view = at(reply, "/observation")?;
    let other = at(view, &format!("/rosters/{}", 1 - index))?;
    let own_faces = list(view, &format!("/rosters/{index}/hand"))?
        .iter()
        .map(|card| Ok(format!("inspect-{}", plain(at(card, "/identity")?))))
        .collect::<Result<BTreeSet<_>>>()?;
    let mut other_serials = if index == 0 { 46..61 } else { 1..16 };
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
    for (name, team) in [("sf", "san_francisco"), ("ny", "new_york")] {
        let inspected = activate(seat, Target::Component(&format!("inspect-{name}-dugout")))?;
        ensure!(
            *at(&inspected, "/table/dugout_inspection")? == json!({"seat": team, "players": []}),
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
/// inspections, `reserve_index` reserving its third card and the other keeping six,
/// and the Visitor's opener.
pub fn replay_managers(
    run: &Run,
    root: &Path,
    seed: u64,
    reserve_index: usize,
) -> Result<OpeningReplay> {
    let save = root.join("managers.json");
    let other_index = 1 - reserve_index;
    let transcript = Transcript::create(&root.join("seats.jsonl"))?;
    let seed = seed.to_string();
    let open = |index: usize, seeded: bool| {
        let mode: &[&str] = if seeded { &["--seed", &seed] } else { &[] };
        run.open_seat_in(mode, &transcript, root, &save, TEAMS[index])
    };

    let mut seats = vec![open(0, true)?, open(1, false)?];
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
    for (index, seat) in seats.iter_mut().enumerate() {
        check_private(&replies[index], index)?;
        read_piles(seat, &save, &views[index], None)?;
    }
    let reserve = &mut seats[reserve_index];
    let hand = list(
        &views[reserve_index],
        &format!("/rosters/{reserve_index}/hand"),
    )?;
    let card = hand
        .get(2)
        .context("The reserving hand has no third card")?;
    let exact = plain(at(card, "/identity")?);
    let face = format!("inspect-{exact}");
    let choice = format!("set-on-deck-{exact}");
    let before = digest(&save)?;
    let first = reserve.observe()?;
    point(reserve, revision(&first)?, &face)?;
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
    point(reserve, revision(&confirmed)?, &other_face)?;
    let hovered = reserve.observe()?;
    ensure!(
        at(&hovered, "/table/hand_inspection/card")? == other
            && names(&hovered, "choice")?.contains(&choice),
        "The card being read must be independent of the selected player"
    );
    read_piles(reserve, &save, &views[reserve_index], None)?;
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
    for (index, seat) in seats.iter_mut().enumerate() {
        check_private(&pending_replies[index], index)?;
        let view = at(&pending_replies[index], "/observation")?;
        ensure!(
            *at(view, &format!("/rosters/{reserve_index}/on_deck_count"))? == 1,
            "Both managers should see the public On Deck count"
        );
        let reserved = (index == reserve_index).then_some(card);
        read_piles(seat, &save, view, reserved)?;
    }
    let pending_views = pending_replies
        .iter()
        .map(|reply| at(reply, "/observation").cloned())
        .collect::<Result<Vec<_>>>()?;
    quit_all(seats)?;

    let mut seats = vec![open(0, false)?, open(1, false)?];
    let reopened = seats
        .iter_mut()
        .map(|seat| at(&seat.observe()?, "/observation").cloned())
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        reopened == pending_views,
        "Reopen must reproduce both views during setup"
    );
    activate(&mut seats[other_index], Target::Choice("keep-six"))?;
    let visitor = if *at(&views[0], "/standing/home")? == "new_york" {
        "san_francisco"
    } else {
        "new_york"
    };
    for (index, seat) in seats.iter_mut().enumerate() {
        let reply = seat.observe()?;
        check_private(&reply, index)?;
        let view = at(&reply, "/observation")?;
        let acting = *at(view, "/seat")? == visitor;
        ensure!(
            *at(view, "/acting_manager")? == visitor
                && view.get("opening_setup").is_none()
                && at(view, &format!("/rosters/{}", 1 - index))?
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

impl Window<'_> {
    /// `capture(bounds, name, …)`: wait until every part holds and keep the frame.
    fn capture(&self, name: &str, parts: &[Part]) -> Result<RgbImage> {
        let path = self.root.join(format!("{name}.png"));
        self.desktop.capture_when(self.size, &path, parts, None)
    }

    /// Python's `settled_buy_help`: capture once the Buy Row's help rail matches the
    /// previous grab and every part holds.
    fn settled_help(&self, name: &str, parts: &[Part]) -> Result<RgbImage> {
        let (left, top, right, bottom) = OpeningDesk::new(self.size).buy_help_rail();
        let mut previous: Option<RgbImage> = None;
        let path = self.root.join(name);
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

    /// The route's local `move`: rest the pointer at `(x, y)`, then 0.14 s.
    fn hover(&self, (x, y): (i64, i64)) -> Result<()> {
        let window = self.desktop.window.to_string();
        let (x, y) = (x.to_string(), y.to_string());
        xdotool(&["mousemove", "--window", &window, &x, &y, "sleep", "0.14"]).map(drop)
    }

    fn click(&self, point: (i64, i64)) -> Result<()> {
        self.desktop.click(point, 1)
    }

    /// `xdotool key --clearmodifiers KEY`, then `pause` seconds when given.
    fn key(&self, key: &str, pause: Option<&str>) -> Result<()> {
        let mut keys = vec!["--clearmodifiers", key];
        keys.extend(pause.map(|pause| ["sleep", pause]).into_iter().flatten());
        self.desktop.key(&keys)
    }
}

fn wait_for_digest(save: &Path, expected: &str, description: &str) -> Result<()> {
    wait_for(description, TIMEOUT, || {
        Ok((digest(save)? == expected).then_some(()))
    })
}

/// The ordinary window at `size` on a copy of the managers' opening: hover, select,
/// read the Buy Row's help at every offer and with the keyboard, both Dugouts, Set
/// On Deck, My On Deck after reopening, the other manager keeping six and the
/// Visitor's opener. Seat `1 - visitor_index` reserves.
pub fn replay_desktop(
    run: &Run,
    root: &Path,
    size: (u32, u32),
    visitor_index: usize,
    expected: &OpeningReplay,
    home: &str,
) -> Result<()> {
    let reserve_index = 1 - visitor_index;
    fs::create_dir(root)?;
    let save = root.join("desktop.json");
    fs::write(&save, &expected.initial)?;
    let (width, height) = size;
    let scale = scale(size);
    let desk = OpeningDesk::new(size);
    let open = |index: usize, label: &str| -> Result<Window<'_>> {
        let log = root.join(format!("{label}.log"));
        let launch = run.game(&[], TITLE, &save, &log).seat(TEAMS[index]);
        let desktop = Desktop::launch(launch.origin((0, 0)).startup(STARTUP_TIMEOUT))?;
        desktop.resize_to(
            size,
            Some((0, 0)),
            &format!("({width}, {height}) opening client"),
        )?;
        Ok(Window {
            desktop,
            root,
            size,
        })
    };
    let set_on_deck = set_on_deck(&desk);
    // Hand help and the chosen face's outline, read on the hand grid.
    let chosen_outline = desk.hand(815, 230);

    let window = open(reserve_index, "reserve")?;
    ensure!(
        fs::read(&save)? == expected.initial,
        "Opening must preserve the exact starting record"
    );
    let opening = window.capture("opening-disabled", ON_DECK_DISABLED)?;
    check_home_marker(&opening, home, &format!("{width} × {height} opening"))?;
    let before = digest(&save)?;
    window.hover(desk.hand(441, 222))?;
    let read = window.capture("hover-without-selection", HAND_HELP)?;
    ensure!(
        at_point(&read, set_on_deck) == DISABLED,
        "Hover must leave Set On Deck disabled"
    );
    if size == SIZES[0] {
        // The first three Tab stops are the top three faces. Enter selects the
        // focused face, with the same pending revision as a click.
        for _ in 0..3 {
            window.key("Tab", Some("0.14"))?;
        }
        window.key("Return", None)?;
    } else {
        window.click(desk.hand(908, 228))?;
    }
    let selected = window.capture("opening-selected", ON_DECK_LIT)?;
    ensure!(
        at_point(&selected, chosen_outline) == GOLD,
        "The chosen face needs a visible outline"
    );
    window.hover(desk.hand(441, 222))?;
    let read = window.capture("selection-with-other-hover", HAND_HELP)?;
    ensure!(
        at_point(&read, chosen_outline) == GOLD && at_point(&read, set_on_deck) == GOLD,
        "Reading another card must leave the selection and footer action visible"
    );
    window.hover(desk.footer(440, 659))?;
    window.capture("selection-without-hover", HAND_HELP_CLOSED)?;

    window.click(desk.readings(94, 543))?;
    window.capture("buy-row", BUY_ROW)?;
    window.hover(desk.buy_row(672, 501))?;
    let (price_left, _) = desk.buy_row(774, 386);
    let market = window.capture("lower-row-buy-help", LOWER_ROW_HELP)?;
    for badge_y in [111, 386] {
        let (start, row) = desk.buy_row(774, badge_y);
        let (end, _) = desk.buy_rail(818, badge_y);
        let last = (start..end)
            .filter(|&x| at_point(&market, (x, row)) == PRICE)
            .max();
        ensure!(
            last.is_some_and(|last| end - last - 1 >= round(12.0 * scale) - 1),
            "The price badge must clear the deck panel and the lower-row tooltip"
        );
    }
    let outline = outline_pixels(&market).into_iter().max();
    ensure!(
        outline.is_some_and(|outline| price_left - outline - 1 >= round(2.0 * scale) - 1),
        "The price badge must also clear the hovered face's outline"
    );
    // Every offer's symbol help fits its rows (#98). The pointer first leaves the
    // faces so a capture cannot read the previous offer's help.
    let away = desk.buy_row(795, 240);
    let clear_buy_help = || -> Result<()> {
        window.hover(away)?;
        window.settled_help("buy-help-cleared.png", BUY_HELP_CLEARED)?;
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
        let shown = window.settled_help(&format!("buy-help-slot-{slot}.png"), rows)?;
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
    let focused = window.settled_help("buy-help-keyboard.png", BUY_HELP_SHOWN)?;
    check_buy_help_fits(&focused, &desk, slot, at(last, "/player")?)?;
    let hovered = helps.get(&slot).context("The last offer was not hovered")?;
    ensure!(
        same_within(&focused, hovered, desk.buy_help_rail()),
        "Keyboard focus must show the same help as hovering {}",
        plain(at(last, "/player/name")?)
    );
    let back = desk.footer(967, 681);
    window.click(back)?;
    window.capture("after-market-selection", ON_DECK_LIT)?;
    for (x, name) in [(94, "sf-dugout"), (233, "ny-dugout")] {
        window.click(desk.readings(x, 580))?;
        window.capture(name, INSPECTION)?;
        window.click(back)?;
    }
    ensure!(
        digest(&save)? == before,
        "Selection and public inspections must keep the same save"
    );
    window.click(desk.footer(779, 681))?;
    wait_for_digest(
        &save,
        &expected.pending_digest,
        "the exact reserved card and replacement",
    )?;
    window.desktop.close()?;

    let window = open(reserve_index, "reserved-reopened")?;
    window.capture("reserved-hand-reopened", READINGS)?;
    window.click(desk.readings(232, 543))?;
    window.capture("my-on-deck", INSPECTION)?;
    ensure!(
        digest(&save)? == expected.pending_digest,
        "My On Deck inspection changed the pending save"
    );
    window.desktop.close()?;

    let window = open(1 - reserve_index, "keep-reopened")?;
    window.capture("other-manager-reopened", ON_DECK_DISABLED)?;
    window.click(desk.readings(232, 543))?;
    let observer = window.capture("other-on-deck-empty", INSPECTION)?;
    ensure!(
        at_point(&observer, desk.hand(470, 260)) == BACKGROUND,
        "An opponent's On Deck face must stay private"
    );
    window.click(desk.footer(967, 681))?;
    window.click(desk.footer(967, 681))?;
    wait_for_digest(&save, &expected.opener_digest, "the exact Visitor opener")?;
    window.desktop.close()?;

    let window = open(visitor_index, "visitor")?;
    window.capture("visitor-opener", READINGS)?;
    window.capture("play-awaits-selection", ON_DECK_DISABLED)?;
    window.desktop.close()
}

/// The window every game-one desktop shows.
pub const TITLE: &str = "Baseball Highlights / Expert Game 1";
/// The minimum, default and maximized clients of the full route.
pub const SIZES: [(u32, u32); 3] = [(1080, 720), (1280, 800), (3840, 2160)];
/// The owner's maximized client and an aspect wider than it, for focused cases.
pub const WIDE_SIZES: [(u32, u32); 2] = [(3756, 2074), (3440, 1440)];
/// How long a game-one window may take to appear.
pub const STARTUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
pub const PAPER: [u8; 3] = [248, 238, 217];
pub const GOLD: [u8; 3] = [255, 197, 125];
pub const DISABLED: [u8; 3] = [38, 58, 61];
pub const PANEL: [u8; 3] = [23, 50, 56];
pub const BACKGROUND: [u8; 3] = [16, 38, 43];
pub const PRICE: [u8; 3] = [40, 67, 71];
/// The opening header bar in src/tabletop/field/opening.rs.
pub const HEADER: [u8; 3] = [12, 32, 36];
pub const POINTED: [u8; 3] = [167, 214, 201];
/// The alternating paper of the symbol-help rows in src/tabletop/card_help.rs.
pub const HELP_ROW_PAPERS: [[u8; 3]; 2] = [[248, 238, 217], [237, 220, 186]];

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

/// The pixel at `point`, black off the frame, where Python's `getpixel` would raise.
fn at_point(image: &RgbImage, point: (i64, i64)) -> [u8; 3] {
    pixel(image, point).unwrap_or_default()
}

/// The colour at the desk point `place` picks for the frame's own client size.
fn desk_colour(image: &RgbImage, place: fn(&OpeningDesk) -> (i64, i64)) -> [u8; 3] {
    at_point(image, place(&OpeningDesk::new(image.dimensions())))
}

fn set_on_deck(desk: &OpeningDesk) -> (i64, i64) {
    desk.footer(713, 669)
}

/// Hand help, read on the hand grid.
fn help_paper(desk: &OpeningDesk) -> (i64, i64) {
    desk.symbol_help(305, 10)
}

/// The columns of the hovered lower-row face's outline left of its price badge:
/// the route's `outline_pixels`.
pub fn outline_pixels(image: &RgbImage) -> Vec<i64> {
    let desk = OpeningDesk::new(image.dimensions());
    let (start, y) = desk.buy_row(767, 386);
    let (price_left, _) = desk.buy_row(774, 386);
    (start..price_left)
        .filter(|&x| at_point(image, (x, y)) == POINTED)
        .collect()
}

fn help_count(image: &RgbImage) -> usize {
    buy_help_rows(image, &OpeningDesk::new(image.dimensions())).len()
}

/// The captures of `replay_desktop` that wait on Set On Deck disabled.
pub const ON_DECK_DISABLED: &[Part] = &[("Set On Deck disabled", |image| {
    desk_colour(image, set_on_deck) == DISABLED
})];
/// The captures that wait on Set On Deck lit.
pub const ON_DECK_LIT: &[Part] = &[("Set On Deck lit", |image| {
    desk_colour(image, set_on_deck) == GOLD
})];
/// The captures that wait on hand help.
pub const HAND_HELP: &[Part] = &[("hand help", |image| desk_colour(image, help_paper) == PAPER)];
/// `selection-without-hover`: hand help gone.
pub const HAND_HELP_CLOSED: &[Part] = &[("hand help closed", |image| {
    desk_colour(image, help_paper) == BACKGROUND
})];
/// `buy-row`: the Buy Row's deck panel.
pub const BUY_ROW: &[Part] = &[("Buy Row", |image| {
    desk_colour(image, |desk| desk.buy_rail(829, 95)) == PANEL
})];
/// `lower-row-buy-help`: its one lambda split at its `and`.
pub const LOWER_ROW_HELP: &[Part] = &[
    ("help paper", |image| {
        desk_colour(image, |desk| desk.buy_rail(1052, 342)) == PAPER
    }),
    ("hovered outline", |image| !outline_pixels(image).is_empty()),
];
/// A public inspection over the hand: Dugouts and On Deck.
pub const INSPECTION: &[Part] = &[("inspection", |image| {
    desk_colour(image, |desk| desk.footer(888, 669)) == PANEL
})];
/// The club readings beside the hand.
pub const READINGS: &[Part] = &[("readings", |image| {
    desk_colour(image, |desk| desk.readings(42, 537)) == PANEL
})];
/// `settled_buy_help(…, lambda rows: not rows)`.
pub const BUY_HELP_CLEARED: &[Part] = &[("no help", |image| help_count(image) == 0)];
/// `settled_buy_help(…, len(rows) == 1)`, an offer without PH.
pub const BUY_HELP_ONE_ROW: &[Part] = &[("one row", |image| help_count(image) == 1)];
/// `settled_buy_help(…, len(rows) == 2)`, a pinch hitter.
pub const BUY_HELP_TWO_ROWS: &[Part] = &[("two rows", |image| help_count(image) == 2)];
/// `settled_buy_help(…, bool)`, the keyboard's help.
pub const BUY_HELP_SHOWN: &[Part] = &[("help", |image| help_count(image) > 0)];

/// One ink run of the runs row: its columns and how many bright pixels it holds.
struct Ink {
    left: i64,
    right: i64,
    pale: u32,
    gold: u32,
}

/// The opening header's Home marker follows its club's runs, clear of both scores
/// (#97). `home` is `sf` or `ny`.
///
/// The runs row reads as ink runs: two per score ("SF", "0"), then the pennant and
/// **Home** label. Bright score ink is pale (blue 160 or more); bright marker ink is
/// gold. A run holding both means a score and the marker overlap.
pub fn check_home_marker(image: &RgbImage, home: &str, name: &str) -> Result<()> {
    let desk = OpeningDesk::new(image.dimensions());
    let (left, top, right, bottom) = desk.runs_row();
    let unit = desk.scale;
    let mut runs: Vec<Ink> = Vec::new();
    for x in left..right {
        let (mut ink, mut pale, mut gold) = (false, 0, 0);
        for y in top..bottom {
            let colour = at_point(image, (x, y));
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
        pennant == if home == "sf" { 2 } else { 4 },
        "The Home marker must follow {}'s runs. {place}",
        home.to_uppercase()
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
pub fn buy_help_rows(image: &RgbImage, desk: &OpeningDesk) -> Vec<HelpRow> {
    let (x, start) = desk.buy_rail(823, BUY_HELP_SPAN.0);
    let (_, end) = desk.buy_rail(823, BUY_HELP_SPAN.1);
    let mut rows: Vec<HelpRow> = Vec::new();
    for y in start..end {
        let paper = at_point(image, (x, y));
        if !HELP_ROW_PAPERS.contains(&paper) {
            continue;
        }
        match rows.last_mut() {
            Some(row) if row.0 == paper && row.2 == y => row.2 = y + 1,
            _ => rows.push((paper, y, y + 1)),
        }
    }
    rows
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
    let rows = buy_help_rows(image, desk);
    let count = if truthy(at(player, "/pinch_hitter")?) {
        2
    } else {
        1
    };
    ensure!(
        rows.iter()
            .map(|row| row.0)
            .eq(HELP_ROW_PAPERS[..count].iter().copied()),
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
            let ink: Vec<i64> = (left..right)
                .filter(|&x| at_point(image, (x, y)) != paper)
                .collect();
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
