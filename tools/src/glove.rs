//! `scripts/native-glove`: both Glove fixtures, the practice position and game two,
//! through the manager seats and the ordinary X11 window at 1080 × 720 and
//! 3840 × 2160, for each of the two outcomes SF can cancel.
//!
//! Ported from `scripts/native_glove.py`, which defines what is checked: public
//! inspection and hand privacy, each preview's projection, one commitment through
//! the seat, stale and wrong-seat refusals, reopening and recovery, and on the
//! desktop the observer's refusal, help, previews that leave the live desk alone,
//! keyboard travel, the primary Use Glove click and the resolved stadium. Its points
//! are the selected 1920 × 1080 match study's, as `design_point` scales them.
use crate::{
    buy_round::{self, Run, quit_all},
    checks::{
        Bounds, GOLD, Part, design_point, design_rect, more_colours_than, pixel, same_within,
    },
    desktop::{self, Desktop},
    pillow::crop_resize,
    seat::{self, ManagerSeat, Target, named, python_indented, truthy},
    source::{Executable, evidence_directory},
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use unfolded_dev_tools::digest;
use unfolded_seat_protocol::{Request, Status};

const LAUNCHER: &str = "scripts/native-glove";
const SIZES: [(u32, u32); 2] = [(1080, 720), (3840, 2160)];
const COMMIT: &str = "commit-glove-target";

/// The Glove outcome cards' paper.
const OUTCOME_PAPER: [u8; 3] = [235, 214, 176];
const BOARD: [u8; 3] = [21, 40, 47];
const HELP: [[u8; 3]; 2] = [[248, 238, 217], [237, 220, 186]];
const PANEL: [u8; 3] = [32, 56, 62];
const FRAME: [u8; 3] = [81, 107, 101];
const FOCUS: [u8; 3] = [255, 242, 205];
/// Base centres at Home in the match study, as `native_stadium.BASE_POINTS`.
const BASE_POINTS: [(f64, f64); 4] = [
    (651.0, 550.0),
    (556.0, 482.0),
    (461.0, 550.0),
    (556.0, 629.0),
];

/// A match-study box, `(left, top, right, bottom)`, as Python's `design_rect` takes it.
pub type Study = (f64, f64, f64, f64);
/// What a native preview must leave alone: the stadium, score and runners.
pub const LIVE: Study = (0.0, 0.0, 1073.0, 1040.0);
/// The park, which must not move while the Glove resolves.
pub const PARK: Study = (42.0, 158.0, 1070.0, 440.0);
/// The rendered stadium, which both seats must see alike once SF commits.
pub const STADIUM: Study = (39.0, 155.0, 1073.0, 758.0);

/// The client box of `study` at `size`.
pub fn study(size: (u32, u32), (left, top, right, bottom): Study) -> Bounds {
    design_rect(size, left, top, right, bottom)
}

/// A hit box SF can cancel with Glove: Python's `box`, 1 or 2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitBox(u8);

impl HitBox {
    pub const BOTH: [Self; 2] = [Self(1), Self(2)];

    pub fn number(self) -> u8 {
        self.0
    }

    /// Its place in anything listed box by box: 0 or 1.
    fn index(self) -> usize {
        usize::from(self.0 - 1)
    }

    /// The box SF lets stand.
    fn other(self) -> Self {
        Self(3 - self.0)
    }

    /// How far right of box 1's its column lies in the match study.
    fn offset(self) -> f64 {
        f64::from(self.0 - 1) * 392.0
    }

    /// Its outcome card, or its Use Glove action with `commit`: Python's
    /// `choice_point`.
    pub fn point(self, size: (u32, u32), commit: bool) -> (i64, i64) {
        design_point(
            size,
            1310.0 + self.offset(),
            if commit { 632.0 } else { 470.0 },
        )
    }

    /// The manager-seat component that previews it.
    pub fn component(self) -> String {
        format!("glove-hit-box-{}", self.0)
    }
}

/// The pixel at match-study point `(x, y)`.
fn study_pixel(image: &RgbImage, x: f64, y: f64) -> Option<[u8; 3]> {
    pixel(image, design_point(image.dimensions(), x, y))
}

/// Any of the five pixels from two above to two below match-study `(x, y)` is one
/// of `colours`.
fn border_at(image: &RgbImage, x: f64, y: f64, colours: &[[u8; 3]]) -> bool {
    let (x, y) = design_point(image.dimensions(), x, y);
    (-2..=2).any(|offset| pixel(image, (x, y + offset)).is_some_and(|p| colours.contains(&p)))
}

fn faces_visible(image: &RgbImage) -> bool {
    [138.0, 974.0]
        .into_iter()
        .all(|x| border_at(image, x, 806.0, &[FRAME, FOCUS, GOLD]))
}

pub fn no_choices(image: &RgbImage) -> bool {
    [1140.0, 1532.0]
        .into_iter()
        .all(|x| study_pixel(image, x, 366.0) != Some(OUTCOME_PAPER))
}

/// The park's art is drawn: its box, shrunk to 32 × 16 as Pillow shrinks it, has
/// more than 16 colours. Python's `native_stadium.harbor_rendered`,
/// `image.crop(park).resize((32, 16)).getcolors(16) is None`.
fn stadium_rendered(image: &RgbImage) -> bool {
    let park = study(image.dimensions(), STADIUM);
    more_colours_than(&crop_resize(image, park, (32, 16)), (0, 0), (32, 16), 16)
}

/// Both outcome cards on paper, box `selected` (or neither) stroked and its action
/// gold, the other's action the panel's.
pub fn selection_is(image: &RgbImage, selected: Option<HitBox>) -> bool {
    HitBox::BOTH.into_iter().all(|card| {
        let (chosen, delta) = (selected == Some(card), card.offset());
        study_pixel(image, 1140.0 + delta, 357.0) == Some(OUTCOME_PAPER)
            && border_at(
                image,
                1310.0 + delta,
                348.0,
                &[if chosen { GOLD } else { OUTCOME_PAPER }],
            )
            && study_pixel(image, 1140.0 + delta, 648.0) == Some(if chosen { GOLD } else { PANEL })
    })
}

/// [`selection_is`] for box `SELECTED`, or neither for 0.
fn selection<const SELECTED: u8>(image: &RgbImage) -> bool {
    selection_is(image, (SELECTED > 0).then_some(HitBox(SELECTED)))
}

/// A blue pawn on `base`: at least 20 of the 11 × 11 pixels around the base,
/// raised 2.2 study pixels, are clearly blue. Python's `pawn_at`.
pub fn pawn_at(image: &RgbImage, base: usize) -> bool {
    let (x, y) = BASE_POINTS[base - 1];
    let (x, y) = design_point(image.dimensions(), x, y - 2.2);
    let blue = (y - 5..y + 6)
        .flat_map(|row| (x - 5..x + 6).map(move |column| (column, row)))
        .filter(|&point| {
            let [red, green, blue] = pixel(image, point).unwrap_or([0, 0, 0]).map(i32::from);
            blue > green + 35 && green > red + 35
        })
        .count();
    blue >= 20
}

fn help_at(image: &RgbImage, x: f64, y: f64) -> bool {
    study_pixel(image, x, y).is_some_and(|colour| HELP.contains(&colour))
}

fn keyboard<const TARGET: u8>(image: &RgbImage) -> bool {
    border_at(image, 1310.0 + HitBox(TARGET).offset(), 342.0, &[FOCUS])
}

fn focus_moved<const BOX: u8>(image: &RgbImage) -> bool {
    let next = if BOX == 1 { 342.0 } else { 603.0 };
    selection_is(image, Some(HitBox(BOX))) && border_at(image, 1702.0, next, &[FOCUS])
}

fn resolved<const BOX: u8>(image: &RgbImage) -> bool {
    stadium_rendered(image)
        && no_choices(image)
        && !pawn_at(image, 2)
        && pawn_at(image, 1) == (BOX == 2)
}

/// The parts every regulation desk capture waits for before its own `ready`, as
/// Python's `capture_review`: the resized client can show both faces before it
/// paints the lower board.
macro_rules! review {
    ($ready:expr) => {
        &[
            ("lower board", |image| {
                study_pixel(image, 18.0, 1030.0) == Some(BOARD)
            }),
            ("both faces", faces_visible),
            ("stadium", stadium_rendered),
            ("ready", $ready),
        ]
    };
}

pub const NO_CHOICES: &[Part] = &[("no choices", no_choices)];
pub const FACES_VISIBLE: &[Part] = &[("both faces", faces_visible)];
pub const STADIUM_RENDERED: &[Part] = &[("stadium", stadium_rendered)];
pub const NY_PENDING: &[Part] = review!(no_choices);
/// Both outcomes offered, neither previewed.
pub const PENDING: &[Part] = review!(selection::<0>);
/// `SELECTED[n - 1]`: box `n` previewed.
pub const SELECTED: [&[Part]; 2] = [review!(selection::<1>), review!(selection::<2>)];
pub const BATTER_HELP: &[Part] =
    review!(|image| { border_at(image, 974.0, 800.0, &[FOCUS]) && help_at(image, 1055.0, 265.0) });
pub const BATTER_DISMISSED: &[Part] = review!(|image| !help_at(image, 1055.0, 265.0));
pub const DEFENDER_HELP: &[Part] = review!(|image| help_at(image, 506.0, 266.0));
/// Python's bare `selection_is(image, None)`, which the game-two route waits on
/// without `capture_review`'s other parts.
pub const SELECTION_NONE: &[Part] = &[("selection", selection::<0>)];
/// `SELECTION_OF[n - 1]`: Python's bare `selection_is(image, n)`.
pub const SELECTION_OF: [&[Part]; 2] = [
    &[("selection", selection::<1>)],
    &[("selection", selection::<2>)],
];

/// The parts of Python's bare `selection_is(image, selected)`.
pub fn selection_shown(selected: Option<HitBox>) -> &'static [Part] {
    selected.map_or(SELECTION_NONE, |selected| SELECTION_OF[selected.index()])
}
/// `KEYBOARD[n - 1]`: keyboard focus on box `n`.
pub const KEYBOARD: [&[Part]; 2] = [review!(keyboard::<1>), review!(keyboard::<2>)];
/// `FOCUS_MOVED[n - 1]`: box `n` selected and focus moved on to the next control.
pub const FOCUS_MOVED: [&[Part]; 2] = [review!(focus_moved::<1>), review!(focus_moved::<2>)];
/// `RESOLVED[n - 1]`: box `n` cancelled, the stadium drawn with the right runners.
pub const RESOLVED: [&[Part]; 2] = [review!(resolved::<1>), review!(resolved::<2>)];

#[derive(clap::Args)]
pub struct Args {
    /// Path to the audited owner-local collection
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Use an already built desktop executable
    #[arg(long, alias = "binary")]
    executable: Option<PathBuf>,
}

/// The two positions that open at SF's pending Glove decision against Mickey Maris.
#[derive(Clone, Copy, PartialEq)]
enum Fixture {
    /// `--review-glove`, which the game creates at a missing save.
    Practice,
    /// The reviewed game-two continuation, played up to the Glove.
    GameTwo,
}

impl Fixture {
    fn name(self) -> &'static str {
        match self {
            Self::Practice => "practice",
            Self::GameTwo => "game-two",
        }
    }

    /// The launch mode, as Python's `launch_args` completes it: a position that
    /// names no review mode runs in the Buy Round's.
    fn mode(self) -> &'static [&'static str] {
        match self {
            Self::Practice => &["--review-glove"],
            Self::GameTwo => buy_round::MODE,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Practice => "Baseball Highlights / Glove Review",
            Self::GameTwo => buy_round::TITLE,
        }
    }

    fn practice(self) -> bool {
        self == Self::Practice
    }

    /// The SF player whose Glove face NY's batter meets.
    fn defender(self) -> &'static str {
        if self.practice() {
            "Rookie Natural"
        } else {
            "Frankie Foxx"
        }
    }

    fn defender_marks(self) -> &'static [&'static str] {
        if self.practice() {
            &["A"]
        } else {
            &["S", "PH"]
        }
    }

    /// NY's projected score after cancelling box 1 and after cancelling box 2.
    fn projected(self) -> [u64; 2] {
        if self.practice() { [4, 3] } else { [1, 0] }
    }

    /// SF's score throughout.
    fn sf_score(self) -> u64 {
        u64::from(self.practice())
    }

    /// SF's own threat, waiting for NY's response: the hit and its target.
    fn threat(self) -> (&'static str, &'static str) {
        if self.practice() {
            ("single", "ST-001")
        } else {
            ("double", "FA-065")
        }
    }
}

pub fn run(args: Args) -> Result<ExitCode> {
    let evidence = evidence_directory("baseball-native-glove.")?;
    println!("Native Glove evidence in {}", evidence.display());
    desktop::check_display(LAUNCHER, SIZES[1])?;
    let executable = Executable::select(args.executable.as_deref(), None)?;
    executable.record(&evidence)?;
    let game = &executable.path;
    fs::write(
        evidence.join("inputs.sha256"),
        format!("{}  {}\n", digest(game)?, game.display()),
    )?;
    let assets = args.assets.as_deref();
    for fixture in [Fixture::Practice, Fixture::GameTwo] {
        let setup = Run {
            executable: game,
            assets,
            evidence: evidence.join(fixture.name()),
        };
        fs::create_dir(&setup.evidence)?;
        let pending = prepare_pending(&setup, fixture)?;
        for target in HitBox::BOTH {
            let branch = Branch {
                run: Run {
                    executable: game,
                    assets,
                    evidence: setup.evidence.join(format!("box-{}", target.number())),
                },
                fixture,
                target,
                pending: &pending,
            };
            fs::create_dir(&branch.run.evidence)?;
            let committed = branch.check_seats()?;
            for size in SIZES {
                let desktop = branch.run.evidence.join(format!("{}x{}", size.0, size.1));
                fs::create_dir(&desktop)?;
                branch.review_desktop(&desktop, size, &committed)?;
            }
        }
    }
    println!("Both Glove fixtures, both outcomes, both seats, reopen and recovery passed");
    Ok(ExitCode::SUCCESS)
}

/// A value as Python's f-string writes it: a string without its quotes.
fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// Python's `native_game_two.purchase`: sign the card in market slot five, demote
/// `demotion` and pass.
fn purchase(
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
    let instance = plain(&card["instance"]);
    let signed = seat.activate(Target::Choice(&format!("sign-5-{instance}")))?;
    let events = signed["events"].as_array();
    ensure!(
        events
            .and_then(|events| events.last())
            .map(|event| &event["card"])
            == Some(&card)
            && signed["offers"][4]["player"]["card"]["identity"] == replacement,
        "Expected to sign {identity} and reveal {replacement}"
    );
    let demoted = signed["decision"]["eligible"]
        .as_array()
        .and_then(|eligible| eligible.iter().find(|card| card["identity"] == demotion))
        .with_context(|| format!("{demotion} is missing from the eligible demotions"))?;
    let instance = plain(&demoted["instance"]);
    seat.activate(Target::Component(&format!("inspect-{demotion}")))?;
    seat.activate(Target::Choice(&format!("demote-{demotion}-{instance}")))?;
    seat.activate(Target::Choice("pass")).map(drop)
}

/// Python's `native_game_two.play`: inspect the card in hand, then play it.
fn play(seat: &mut ManagerSeat, identity: &str) -> Result<()> {
    seat.activate(Target::Component(&format!("inspect-{identity}")))?;
    seat.activate(Target::Choice(&format!("play-{identity}")))
        .map(drop)
}

/// Open the fixture at SF's pending Glove decision and return that save.
fn prepare_pending(run: &Run, fixture: Fixture) -> Result<Vec<u8>> {
    let save = run.evidence.join("pending-source.json");
    let teams: &[&str] = match fixture {
        Fixture::Practice => &["sf"],
        Fixture::GameTwo => {
            let path = buy_round::fixture();
            fs::copy(&path, &save).with_context(|| format!("Cannot read {}", path.display()))?;
            &["sf", "ny"]
        }
    };
    let mut seats = run.open_seats_in(fixture.mode(), "manager-setup.jsonl", &save, teams)?;
    if let [sf, ny] = &mut seats[..] {
        sf.activate(Target::Choice("buy-first-sf"))?;
        purchase(sf, "FA-065", "ST-004", "FA-067")?;
        purchase(ny, "FA-067", "ST-056", "FA-068")?;
        sf.activate(Target::Choice("start-game-two"))?;
        play(sf, "ST-013")?;
        play(ny, "FA-067")?;
        play(sf, "FA-065")?;
    }
    ensure!(
        truthy(&seats[0].observe()?["observation"]["field"]["glove_pending"]),
        "The fixture must open at a pending Glove decision"
    );
    quit_all(seats)?;
    Ok(fs::read(&save)?)
}

/// Require `commit-glove-target` at `revision` to be refused for `reason`.
fn expect_refused(seat: &mut ManagerSeat, revision: u64, reason: &str) -> Result<()> {
    match seat.press(revision, Target::Choice(COMMIT)) {
        Ok(_) => bail!("{COMMIT} took effect when it should have been refused"),
        Err(error) => {
            let error = format!("{error:#}");
            ensure!(
                error.to_lowercase().contains(reason),
                "{COMMIT} failed for a different reason: {error}"
            );
            Ok(())
        }
    }
}

/// One outcome SF cancels from one fixture's pending Glove.
struct Branch<'a> {
    run: Run<'a>,
    fixture: Fixture,
    target: HitBox,
    pending: &'a [u8],
}

impl Branch<'_> {
    /// Check the pending Glove and commit this branch through the manager seats;
    /// return the committed save.
    fn check_seats(&self) -> Result<Vec<u8>> {
        let (run, fixture, target) = (&self.run, self.fixture, self.target);
        let save = run.evidence.join("manager.json");
        fs::write(&save, self.pending)?;
        let unchanged = || -> Result<bool> { Ok(fs::read(&save)? == self.pending) };
        let mode = fixture.mode();
        let mut seats = run.open_seats_in(mode, "manager.jsonl", &save, &["sf", "ny"])?;
        let [sf, ny] = &mut seats[..] else {
            unreachable!("two seats opened")
        };
        let (start, observer) = (sf.observe()?, ny.observe()?);
        let (view, other) = (&start["observation"], &observer["observation"]);
        let revision = seat::revision(&start)?;
        // Python's `other["decision"]` raised on a missing member.
        let decision = other
            .get("decision")
            .context("NY's observation has no decision")?;
        ensure!(
            view["field"] == other["field"] && decision.is_null(),
            "NY must see the same public field and wait for SF"
        );
        ensure!(
            [&start, &observer]
                .into_iter()
                .enumerate()
                .all(|(index, reply)| reply["observation"]["rosters"][1 - index]
                    .get("hand")
                    .is_none()),
            "The public Glove matchup must preserve hand privacy"
        );
        ensure!(
            named(&start, Target::Choice(COMMIT)).is_none(),
            "Use Glove must wait for a selected outcome"
        );
        ensure!(
            HitBox::BOTH
                .iter()
                .all(|box_| named(&observer, Target::Component(&box_.component())).is_none()),
            "NY must have no Glove outcome control"
        );

        let defender = fixture.defender();
        for (seat, initial) in [(&mut *sf, &start), (&mut *ny, &observer)] {
            for (component, name, team, marks) in [
                (
                    "inspect-glove-batter",
                    "Mickey Maris",
                    "new_york",
                    &["A"][..],
                ),
                (
                    "inspect-glove-defender",
                    defender,
                    "san_francisco",
                    fixture.defender_marks(),
                ),
            ] {
                let face = named(initial, Target::Component(component));
                ensure!(
                    face.and_then(|face| face["label"].as_str())
                        .is_some_and(|label| label.contains(name)),
                    "{name} needs a public readable face"
                );
                let number = |value: &Value| value.as_f64().unwrap_or(f64::NAN);
                let viewport = &initial["table"]["stadium"]["viewport"];
                let (park_x, park_y, width, height) = (
                    number(&viewport[0]),
                    number(&viewport[1]),
                    number(&viewport[2]),
                    number(&viewport[3]),
                );
                let position = &face.context("no face")?["position"];
                let (face_x, face_y) = (number(&position[0]), number(&position[1]));
                ensure!(
                    face_y > park_y + height
                        && (face_x < park_x + width / 2.0) == (team == "san_francisco"),
                    "{name} should be below the park in the {team} slot"
                );
                seat.request(
                    &Request::Point {
                        revision,
                        component: Some(component.to_owned()),
                        choice: None,
                    },
                    Status::Pointed,
                )?;
                let read = seat.observe()?;
                let disclosure = &read["table"]["glove_inspection"];
                let shown: Option<Vec<_>> = disclosure["symbols"].as_array().map(|symbols| {
                    symbols
                        .iter()
                        .map(|symbol| symbol["mark"].as_str())
                        .collect()
                });
                let marks: Vec<_> = marks.iter().copied().map(Some).collect();
                ensure!(
                    truthy(disclosure)
                        && disclosure["name"] == name
                        && disclosure["team"] == team
                        && shown == Some(marks),
                    "The public face must explain the actual symbols for {name}"
                );
                ensure!(
                    read["observation"] == initial["observation"] && unchanged()?,
                    "Public inspection changed the game"
                );
                seat.request(
                    &Request::Key {
                        key: "Escape".to_owned(),
                        revision,
                        focused: None,
                    },
                    Status::Pressed,
                )?;
                ensure!(
                    seat.observe()?["table"]["glove_inspection"].is_null(),
                    "Escape must dismiss the public face help"
                );
            }
        }

        let projected = fixture.projected();
        for (box_, hit) in HitBox::BOTH.into_iter().zip(["single", "home run"]) {
            let action = box_.component();
            let label = named(&start, Target::Component(&action))
                .and_then(|option| option["label"].as_str())
                .unwrap_or("");
            let (landing, survives, occupancy) = if box_ == HitBox(1) {
                ("Mickey Maris scores.", "home run", "Bases empty")
            } else {
                (
                    "Mickey Maris reaches first.",
                    "single",
                    "First / Mickey Maris (Average)",
                )
            };
            let words = [
                format!("Mickey Maris's {hit}"),
                format!("Survives: {survives}"),
                landing.to_owned(),
                format!(
                    "Projected  NY {}  /  SF {}",
                    projected[box_.index()],
                    fixture.sf_score()
                ),
                occupancy.to_owned(),
            ];
            ensure!(
                words.iter().all(|word| label.contains(word.as_str())),
                "Preview {} should explain this exact projection: {label}",
                box_.number()
            );
            if fixture.practice() {
                ensure!(
                    label.contains("Veteran Cyborg scores from second."),
                    "The practice preview must identify the runner scoring from second"
                );
            }
            let preview = sf.press(revision, Target::Component(&action))?;
            ensure!(
                preview["observation"] == *view
                    && preview["revision"] == revision
                    && preview["table"]["stadium"]["viewport"]
                        == start["table"]["stadium"]["viewport"]
                    && unchanged()?,
                "The preview changed the live state"
            );
            ensure!(
                named(&preview, Target::Choice(COMMIT)).is_some(),
                "A preview must offer a separate Use Glove action"
            );
        }

        // Re-select the branch, then commit exactly once with its original revision.
        sf.press(revision, Target::Component(&target.component()))?;
        ensure!(
            ny.observe()?["observation"] == *other,
            "SF's preview changed NY's view"
        );
        let committed = sf.press(revision, Target::Choice(COMMIT))?;
        let seen = ny.observe()?;
        let last = committed["observation"].clone();
        let field = &last["field"];
        ensure!(
            *field == seen["observation"]["field"] && !truthy(&field["glove_pending"]),
            "Both seats must see the same resolved field"
        );
        // Python's `sf_diamond, ny_diamond = field["diamonds"]` needs exactly two.
        let [sf_diamond, ny_diamond] = field["diamonds"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        else {
            bail!("The resolved field must hold exactly two diamonds");
        };
        let bases: Vec<Value> = ny_diamond["bases"]
            .as_array()
            .map(|bases| {
                bases
                    .iter()
                    .map(|runner| {
                        if truthy(runner) {
                            runner["card"]["identity"].clone()
                        } else {
                            Value::Null
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let maris = if target == HitBox(1) {
            Value::Null
        } else {
            json!("FA-067")
        };
        ensure!(
            sf_diamond["score"] == fixture.sf_score()
                && ny_diamond["score"] == projected[target.index()]
                && bases == [maris, Value::Null, Value::Null],
            "The selected branch produced the wrong runs or bases"
        );
        let (hit, identity) = fixture.threat();
        let threats: Vec<_> = field["threatened"]
            .as_array()
            .map(|threats| {
                threats
                    .iter()
                    .map(|threat| (&threat["hit"], &threat["target"]["card"]["identity"]))
                    .collect()
            })
            .unwrap_or_default();
        ensure!(
            threats == [(&json!(hit), &json!(identity))],
            "The Glove player's own threat must wait for the response"
        );
        let events = last["events"].as_array().map_or(&[][..], Vec::as_slice);
        let events = &events[events.len().saturating_sub(3)..];
        let names: Vec<_> = events.iter().map(|event| &event["event"]).collect();
        let numbers: Vec<_> = events
            .iter()
            .take(2)
            .map(|event| &event["threat"]["target"]["number"])
            .collect();
        ensure!(
            names
                == [
                    &json!("glove_cancelled"),
                    &json!("hit_resolved"),
                    &json!("threats_placed")
                ]
                && numbers == [&json!(target.number()), &json!(target.other().number())],
            "The scorecard must identify one cancellation and the surviving hit"
        );
        let status: Vec<&str> = seen["table"]["stadium"]["recent_plays"]
            .as_array()
            .map(|lines| lines.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        ensure!(
            status
                .iter()
                .any(|line| line.contains("used Glove to cancel Mickey Maris's"))
                && status
                    .iter()
                    .any(|line| line.starts_with("Mickey Maris hit"))
                && status
                    .iter()
                    .any(|line| line.contains(&format!("{defender} now threatens"))),
            "The resolved panel must show what happened and the next threat"
        );
        ensure!(
            seen["table"]["stadium"]["viewport"] == start["table"]["stadium"]["viewport"],
            "The viewport moved after resolution"
        );
        let committed_bytes = fs::read(&save)?;
        expect_refused(sf, revision, "revision")?;
        ensure!(
            fs::read(&save)? == committed_bytes && committed_bytes != self.pending,
            "A stale activation changed the save"
        );
        expect_refused(ny, seat::revision(&committed)?, "unavailable")?;
        quit_all(seats)?;

        let mut seats = run.open_seats_in(mode, "manager-reopen.jsonl", &save, &["sf"])?;
        let reopened = &mut seats[0];
        let result = reopened.observe()?;
        ensure!(
            result["observation"] == last,
            "Reopen lost the committed field"
        );
        expect_refused(reopened, seat::revision(&result)?, "unavailable")?;
        ensure!(
            fs::read(&save)? == committed_bytes,
            "Repeated activation changed the save"
        );
        quit_all(seats)?;

        let recovered = run.evidence.join("recovered.json");
        let source = save.to_str().context("The save path is not Unicode")?;
        let recover = [mode, &["--recover-from", source]].concat();
        let mut seats =
            run.open_seats_in(&recover, "manager-recover.jsonl", &recovered, &["sf"])?;
        let restored = seats[0].observe()?;
        ensure!(
            restored["observation"] == *view
                && restored["revision"] == revision
                && named(&restored, Target::Choice(COMMIT)).is_none(),
            "Recovery must reopen the same pending choice with previews cleared"
        );
        quit_all(seats)?;
        ensure!(
            fs::read(&save)? == committed_bytes,
            "Recovery changed the original committed save"
        );
        Ok(committed_bytes)
    }

    /// Launch `seat`'s window on `save`, its log `{stage}-{seat}.log`, then size it
    /// to `size` and focus it: Python's `desktop_window`.
    fn window(
        &self,
        evidence: &Path,
        save: &Path,
        seat: &str,
        size: (u32, u32),
        stage: &str,
    ) -> Result<Desktop> {
        let log = evidence.join(format!("{stage}-{seat}.log"));
        let (mode, title) = (self.fixture.mode(), self.fixture.title());
        let desktop = self.run.launch_in(mode, title, save, &log, seat)?;
        let (width, height) = size;
        let description = format!("an actual {width} × {height} X11 client");
        desktop.resize_to(size, Some((0, 0)), &description)?;
        desktop.focus()?;
        Ok(desktop)
    }

    fn review_desktop(&self, evidence: &Path, size: (u32, u32), committed: &[u8]) -> Result<()> {
        let target = self.target;
        let pending = self.pending;
        let save = evidence.join("desktop.json");
        fs::write(&save, pending)?;
        let saved = || fs::read(&save).with_context(|| format!("Cannot read {}", save.display()));
        let capture = |desktop: &Desktop, name: &str, parts: &[Part]| {
            desktop.capture_when(size, &evidence.join(name), parts, None)
        };
        let commit = target.point(size, true);

        let ny = self.window(evidence, &save, "ny", size, "pending")?;
        capture(&ny, "ny-pending.png", NY_PENDING)?;
        ny.click(commit, 1)?;
        ensure!(
            saved()? == pending,
            "NY's native window accepted an SF decision"
        );
        ny.close()?;

        let sf = self.window(evidence, &save, "sf", size, "pending")?;
        let opening = capture(&sf, "sf-pending.png", PENDING)?;
        ensure!(
            pawn_at(&opening, 2) == self.fixture.practice(),
            "The initial second-base runner is incorrect"
        );
        sf.key(&["Tab"])?;
        capture(&sf, "sf-batter-help.png", BATTER_HELP)?;
        sf.key(&["Escape"])?;
        capture(&sf, "sf-batter-dismissed.png", BATTER_DISMISSED)?;
        sf.click(design_point(size, 138.0, 913.0), 1)?;
        capture(&sf, "sf-defender-help.png", DEFENDER_HELP)?;
        sf.focus()?;
        let live = study(size, LIVE);
        for (step, selected) in [target, target.other(), target].into_iter().enumerate() {
            sf.click(selected.point(size, false), 1)?;
            let name = format!("sf-preview-{}.png", step + 1);
            let image = capture(&sf, &name, SELECTED[selected.index()])?;
            ensure!(
                same_within(&opening, &image, live),
                "A native preview changed the stadium, score or runners"
            );
            ensure!(
                saved()? == pending,
                "A native preview wrote to the committed save"
            );
        }
        sf.close()?;

        let sf = self.window(evidence, &save, "sf", size, "reopen")?;
        capture(&sf, "sf-reopened-pending.png", PENDING)?;
        ensure!(
            saved()? == pending,
            "The pending Glove changed after reopening"
        );
        for focused in (target.number()..=2).rev().map(HitBox) {
            sf.key(&["shift+Tab"])?;
            let name = format!("sf-keyboard-box-{}.png", focused.number());
            capture(&sf, &name, KEYBOARD[focused.index()])?;
        }
        sf.key(&["Return"])?;
        capture(&sf, "sf-selected.png", SELECTED[target.index()])?;
        ensure!(saved()? == pending, "Keyboard preview committed Glove");
        sf.key(&["Tab"])?;
        let moved = FOCUS_MOVED[target.index()];
        capture(&sf, "sf-selected-with-focus-moved.png", moved)?;
        ensure!(
            saved()? == pending,
            "Traveling away from the selection changed Glove"
        );
        sf.click(commit, 3)?;
        ensure!(saved()? == pending, "Secondary click committed Glove");
        sf.click(commit, 1)?;
        wait_for("the primary Use Glove action", TIMEOUT, || {
            Ok((saved()? != pending).then_some(()))
        })?;
        ensure!(
            saved()? == committed,
            "Manager-seat and native commits differ"
        );
        sf.click(commit, 1)?;
        ensure!(
            saved()? == committed,
            "A repeated native click changed the save"
        );
        let after = capture(&sf, "sf-resolved.png", RESOLVED[target.index()])?;
        ensure!(
            same_within(&opening, &after, study(size, PARK)),
            "The native stadium moved while resolving the Glove"
        );
        sf.close()?;

        let ny = self.window(evidence, &save, "ny", size, "resolved")?;
        let observer = capture(&ny, "ny-resolved.png", RESOLVED[target.index()])?;
        let stadium = study(size, STADIUM);
        ensure!(
            same_within(&after, &observer, stadium),
            "NY saw a different rendered stadium after the commitment"
        );
        ensure!(
            saved()? == committed,
            "Reopening the observing seat changed the save"
        );
        ny.close()?;

        let point = |(x, y): (i64, i64)| json!([x, y]);
        let (left, top, right, bottom) = stadium;
        let geometry = [
            ("client", json!([size.0, size.1])),
            ("stadium", json!([left, top, right, bottom])),
            ("batter", point(design_point(size, 974.0, 913.0))),
            ("defender", point(design_point(size, 138.0, 913.0))),
            (
                "outcomes",
                json!(HitBox::BOTH.map(|box_| point(box_.point(size, false)))),
            ),
            (
                "use_glove",
                json!(HitBox::BOTH.map(|box_| point(box_.point(size, true)))),
            ),
        ];
        fs::write(evidence.join("geometry.json"), python_indented(&geometry)?)?;
        Ok(())
    }
}
