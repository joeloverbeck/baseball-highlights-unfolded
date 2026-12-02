//! `scripts/native-buy-round --start-game`: inspect both public Dugouts and start
//! Game 2 from the completed Expert Buy Round, through both manager seats and, unless
//! `--seats-only`, the ordinary X11 window at 1080 × 720 and 3840 × 2160.
//!
//! Python's `scripts/native_game_start.py`, readable at commit `ca9a65f`, defined what
//! is checked: the fixture's remaining public Dugout cards and drawn hands, a read-only
//! Dugout inspection, Start Game 2 offered only to SF, and one committed game start.
use crate::{
    buy_round::{self, FIXTURE, HANDS, position, purchase},
    checks::{DUGOUT_PAPER, PANEL_COLOUR, Part, pixel, point},
    desktop::{self, Geometry},
    json::array,
    run::{Run, quit_all},
    seat::{ManagerSeat, Target, named, revision, truthy},
    source::{Executable, evidence_directory},
    stadium::BOARD,
    wait,
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path, path::PathBuf, process::ExitCode};
use unfolded_dev_tools::digest;

const LAUNCHER: &str = "scripts/native-buy-round --start-game";
const TEAMS: [&str; 2] = ["sf", "ny"];
const SIZES: [(u32, u32); 2] = [(1080, 720), (3840, 2160)];

/// A public Dugout's five cards, by identity and instance.
type Cards = [(&'static str, u64); 5];

/// Physical cards in the issue #8 fixture after the recorded demotions and signings.
const DUGOUTS: [Cards; 2] = [
    [
        ("ST-002", 43),
        ("ST-005", 102),
        ("ST-008", 46),
        ("ST-011", 54),
        ("ST-014", 7),
    ],
    [
        ("ST-050", 107),
        ("ST-057", 110),
        ("ST-058", 47),
        ("ST-059", 58),
        ("ST-060", 81),
    ],
];

/// Python's `club_panel`: the club panel's colour at (0.04, 0.26).
fn club_panel(image: &RgbImage) -> bool {
    pixel(image, point(image.dimensions(), 0.04, 0.26)) == Some(PANEL_COLOUR)
}

/// The table below the matchup footer at (0.50, 0.95): in strip 8 of a 3840 × 2160
/// frame, where an undrawn fresh window is still black (#189). Kept separate from
/// `club_panel` so `!club_panel` in [`DUGOUT_FACES`] and [`STARTED`] cannot accept
/// a half-drawn frame whose club panel is present.
fn lower_board(image: &RgbImage) -> bool {
    pixel(image, point(image.dimensions(), 0.50, 0.95)) == Some(BOARD)
}

/// Python's `gold`: Start Game 2 lit at (0.43, 0.68), a threshold rather than the
/// exact [`GOLD`](crate::checks::GOLD).
fn start_lit(image: &RgbImage) -> bool {
    pixel(image, point(image.dimensions(), 0.43, 0.68))
        .is_some_and(|[red, green, blue]| red > 200 && green > 150 && blue < 150)
}

/// The rest of Python's `dugout_faces`: none of the five slots shows the table.
fn five_faces(image: &RgbImage) -> bool {
    [0.134, 0.317, 0.5, 0.683, 0.866].into_iter().all(|x| {
        pixel(image, point(image.dimensions(), x, 0.45))
            .is_some_and(|colour| ![BOARD, PANEL_COLOUR, [64, 94, 99]].contains(&colour))
    })
}

/// SF's matchup: `club_panel(image) and gold(image) == True`, and, since #189, the
/// bottom strip drawn.
pub const MATCHUP_SF: &[Part] = &[
    ("club panel", club_panel),
    ("gold start", start_lit),
    ("lower board", lower_board),
];
/// NY's matchup: `club_panel(image) and gold(image) == False`, and, since #189, the
/// bottom strip drawn.
pub const MATCHUP_NY: &[Part] = &[
    ("club panel", club_panel),
    ("no gold start", |image| !start_lit(image)),
    ("lower board", lower_board),
];
/// Close Dugout drawn: its paper at (0.40, 0.87), left of its label, where the
/// complete panel offers it at both supported sizes.
fn close_offered(image: &RgbImage) -> bool {
    pixel(image, point(image.dimensions(), 0.40, 0.87)) == Some(DUGOUT_PAPER)
}

/// Both closed-panel Inspect Dugout buttons gone: the table at (0.04, 0.72) and
/// (0.96, 0.72), beside their labels, where the buttons' paper or hover gold lingers
/// while the panel is still being drawn (#142).
fn inspect_gone(image: &RgbImage) -> bool {
    [0.04, 0.96]
        .into_iter()
        .all(|x| pixel(image, point(image.dimensions(), x, 0.72)) == Some(BOARD))
}

/// Python's `dugout_faces`, its one condition split into named parts, and, since
/// #142, the complete panel: five faces alone can be painted over the closed panel's
/// buttons, so a hover or click comparison against that frame would fail. The
/// `--game-two` route waits on it too, for each Dugout it opens.
pub const DUGOUT_FACES: &[Part] = &[
    ("club panel hidden", |image| !club_panel(image)),
    ("five faces", five_faces),
    ("close dugout", close_offered),
    ("inspect controls gone", inspect_gone),
];
/// Python's `club_panel`, for a closed Dugout, NY still waiting and `--game-two`'s
/// matchup readiness, and, since #189, the bottom strip drawn.
pub const CLUB_PANEL: &[Part] = &[("club panel", club_panel), ("lower board", lower_board)];
/// Game 2 started: `not club_panel(image)`.
pub const STARTED: &[Part] = &[("club panel hidden", |image| !club_panel(image))];

#[derive(clap::Args)]
pub struct Args {
    /// The audited owner-local art collection
    #[arg(long)]
    assets: Option<PathBuf>,
    /// An existing desktop build to use instead of building
    #[arg(long)]
    executable: Option<PathBuf>,
    /// Exercise only the two manager seats
    #[arg(long)]
    seats_only: bool,
}

pub fn run(args: Args) -> Result<ExitCode> {
    if !args.seats_only {
        desktop::check_display(LAUNCHER, (3840, 2160))?;
    }
    let executable = Executable::select(args.executable.as_deref(), None)?;
    let evidence = evidence_directory("baseball-game-start.")?;
    println!("Evidence {}", evidence.display());
    executable.record(&evidence)?;
    let path = &executable.path;
    fs::write(
        evidence.join("executable.sha256"),
        format!("{}  {}\n", digest(path)?, path.display()),
    )?;
    fs::write(
        evidence.join("fixture.sha256"),
        format!("{}  {FIXTURE}\n", digest(&buy_round::fixture())?),
    )?;
    let run = Run {
        executable: path,
        assets: args.assets.as_deref(),
        evidence,
    };
    let started = exercise_seats(&run)?;
    println!(
        "Both manager seats inspected both public Dugouts. SF started once with the expected private hands."
    );
    if !args.seats_only {
        for size in SIZES {
            exercise_native(&run, size, &started)?;
        }
        println!(
            "Native X11 Dugout inspection and Game 2 start passed at 1080 × 720 and 3840 × 2160."
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// Python's `card_keys`: each card's identity and instance, in order. A card without
/// them fails, as Python's `KeyError` did.
pub fn card_keys<'a>(cards: impl IntoIterator<Item = &'a Value>) -> Result<Vec<(&'a str, u64)>> {
    cards
        .into_iter()
        .map(|card| {
            Ok((
                card["identity"]
                    .as_str()
                    .with_context(|| format!("A card has no identity: {card}"))?,
                card["instance"]
                    .as_u64()
                    .with_context(|| format!("A card has no instance: {card}"))?,
            ))
        })
        .collect()
}

/// Complete the Buy Round, inspect both Dugouts from both seats and start Game 2 as
/// SF; return the started save's digest.
fn exercise_seats(run: &Run) -> Result<String> {
    let evidence = &run.evidence;
    let save = evidence.join("series.json");
    let fixture = buy_round::fixture();
    fs::copy(&fixture, &save).with_context(|| format!("Cannot read {}", fixture.display()))?;
    let mut seats = run.open_seats(&save, &TEAMS)?;
    seats[0].activate(Target::Choice("buy-first-sf"))?;
    purchase(
        |target| seats[0].activate(target),
        "FA-065",
        "ST-004",
        "FA-067",
    )?;
    purchase(
        |target| seats[1].activate(target),
        "FA-067",
        "ST-056",
        "FA-068",
    )?;
    fs::copy(&save, evidence.join("completed-buy-round.json"))?;
    for (index, seat) in seats.iter_mut().enumerate() {
        inspect_seat(seat, index, &save)?;
    }
    seats[0].activate(Target::Choice("start-game-two"))?;
    for (index, seat) in seats.iter_mut().enumerate() {
        let reply = seat.observe()?;
        let view = &reply["observation"];
        ensure!(
            view["standing"] == json!({"game": 2, "home": "new_york", "wins": [0, 1]}),
            "Game 2 must enter the advertised matchup"
        );
        ensure!(
            view["acting_manager"] == "san_francisco",
            "SF must play first"
        );
        let hand = card_keys(array(&view["rosters"][index]["hand"], "hand")?)?;
        ensure!(
            hand == HANDS[index],
            "{} did not draw the exact modified opening hand",
            TEAMS[index]
        );
        ensure!(
            view["rosters"][1 - index]
                .as_object()
                .is_some_and(|roster| !roster.contains_key("hand")),
            "The opponent's hand was disclosed"
        );
        ensure!(
            named(&reply, Target::Choice("start-game-two")).is_none(),
            "Game 2 can be started again"
        );
        let starts = array(&view["events"], "events")?
            .iter()
            .filter(|event| event["event"] == "game_started")
            .count();
        ensure!(starts == 1, "Expected one committed game start");
    }
    let started = digest(&save)?;
    quit_all(seats)?;
    Ok(started)
}

/// Python's `inspect_seat`: the upcoming game, SF's sole start action, and each
/// public Dugout opened and closed without changing the decision or the save.
fn inspect_seat(seat: &mut ManagerSeat, index: usize, save: &Path) -> Result<()> {
    let before = seat.observe()?;
    let view = &before["observation"];
    let revision = revision(&before)?;
    let unchanged = digest(save)?;
    ensure!(
        view["next_game"]
            == json!({"game": 2, "home": "new_york", "first_player": "san_francisco", "wins": [0, 1]}),
        "Both managers must see the upcoming host, first player, and series wins"
    );
    ensure!(
        view["acting_manager"] == "san_francisco",
        "SF is entitled to start Game 2"
    );
    let start = named(&before, Target::Choice("start-game-two"));
    ensure!(
        if index == 0 {
            start.is_some_and(|start| start["label"] == "Start Game 2")
        } else {
            start.is_none()
        },
        "The sole start action must be labeled Start Game 2 and available only to SF"
    );
    // Python sent these at the first observation's revision, without `activate`'s
    // reachability check: each must leave the decision and the save unchanged.
    let mut inspect = |name: &str| -> Result<Value> {
        seat.press(revision, Target::Component(name))?;
        let read = seat.observe()?;
        ensure!(
            read["observation"] == *view
                && read["revision"] == before["revision"]
                && digest(save)? == unchanged,
            "{name} changed the decision or save"
        );
        Ok(read)
    };
    let rosters = array(&view["rosters"], "rosters")?;
    for ((team, roster), cards) in TEAMS.iter().zip(rosters).zip(&DUGOUTS) {
        ensure!(
            roster["lineup"] == 10 && roster["active"] == 15 && roster["minor_leagues"] == 1,
            "{team} must have ten in Lineup, five in Dugout and one outside its active roster"
        );
        ensure!(!truthy(&roster["hand"]), "A hand appeared before the draw");
        let dugout = card_keys(
            array(&roster["dugout"], "Dugout")?
                .iter()
                .map(|player| &player["card"]),
        )?;
        ensure!(
            dugout == cards,
            "{team} Dugout did not contain the exact five remaining public cards"
        );
        let opened = inspect(&format!("open-dugout-{team}"))?;
        ensure!(
            opened["table"]["dugout_inspection"]
                == json!({"seat": roster["seat"], "players": roster["dugout"]}),
            "Opening {team} did not show the correct public faces in order"
        );
        let components: BTreeSet<_> = array(&opened["table"]["controls"], "controls")?
            .iter()
            .map(|control| control["component"].as_str())
            .collect();
        ensure!(
            components == BTreeSet::from([Some("close-dugout")]),
            "The {team} Dugout should offer only the close control"
        );
        ensure!(
            inspect("close-dugout")?["table"]["dugout_inspection"].is_null(),
            "{team} Dugout stayed open"
        );
    }
    Ok(())
}

/// Repeat the inspection and the start through the NY and SF windows at `size`; SF's
/// start must save `expected`, the digest the seats started.
fn exercise_native(run: &Run, size: (u32, u32), expected: &str) -> Result<()> {
    let evidence = &run.evidence;
    let label = format!("{}x{}", size.0, size.1);
    let save = evidence.join(format!("native-{label}.json"));
    fs::copy(evidence.join("completed-buy-round.json"), &save)?;
    let before = digest(&save)?;
    let at = |x, y| point(size, x, y);
    for team in ["ny", "sf"] {
        let log = evidence.join(format!("{label}-{team}.log"));
        let desktop = run.launch(&save, &log, team)?;
        // Python read the geometry once, right after the synchronous resize.
        desktop.resize_sync(size)?;
        let Geometry {
            report, size: got, ..
        } = desktop.geometry()?;
        fs::write(
            evidence.join(format!("{label}-{team}-geometry.txt")),
            format!("{report}\n"),
        )?;
        ensure!(got == size, "Client did not acquire {size:?} bounds");
        let path = |name: &str| evidence.join(format!("{label}-{team}-{name}.png"));
        let capture =
            |name: &str, parts: &[Part]| desktop.capture_when(size, &path(name), parts, None);
        // The wait after an input that should change the display refuses checks that
        // held on the frame before it. The passive and still-waiting captures expect
        // no change.
        let after = |name: &str, parts: &[Part], input: &dyn Fn() -> Result<()>| {
            desktop.capture_after(size, &path(name), parts, input)
        };
        capture(
            "matchup",
            if team == "sf" { MATCHUP_SF } else { MATCHUP_NY },
        )?;
        for (pile, x) in [("sf", 0.19), ("ny", 0.81)] {
            let initial = after(&format!("{pile}-dugout"), DUGOUT_FACES, &|| {
                desktop.click(at(x, 0.72), 1)
            })?;
            desktop.click(at(0.86, 0.47), 1)?;
            let passive = capture(&format!("{pile}-passive"), DUGOUT_FACES)?;
            ensure!(
                passive == initial,
                "Hover or click changed the five-card Dugout display"
            );
            ensure!(
                digest(&save)? == before,
                "Native public viewing changed the save"
            );
            after(&format!("{pile}-closed"), CLUB_PANEL, &|| {
                desktop.click(at(0.50, 0.87), 1)
            })?;
        }
        if team == "ny" {
            desktop.click(at(0.50, 0.68), 1)?;
            capture("still-waiting", CLUB_PANEL)?;
            ensure!(digest(&save)? == before, "NY activated SF's Start Game 2");
        } else {
            // Started is judged against the frame before the first click; the second
            // click checks that a repeat cannot start the game again.
            after("started", STARTED, &|| {
                desktop.click(at(0.50, 0.68), 1)?;
                wait::for_digest(&save, expected, "the same Game 2 as the manager replay")?;
                desktop.click(at(0.50, 0.68), 1)
            })?;
            ensure!(
                digest(&save)? == expected,
                "Starting twice changed the committed save"
            );
            ensure!(
                !position(&save)?["opening"].is_null(),
                "The native window didn't enter Game 2"
            );
        }
        desktop.close()?;
    }
    Ok(())
}
