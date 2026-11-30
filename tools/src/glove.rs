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
    checks::{Bounds, Part, crop_resize, design_point, design_rect, pixel, same_within},
    desktop::{self, Desktop, Launch},
    seat::{self, ManagerSeat, Transcript, truthy},
    source::{Executable, root},
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use unfolded_dev_tools::digest;
use unfolded_seat_protocol::{Request, Status};

const LAUNCHER: &str = "scripts/native-glove";
const SIZES: [(u32, u32); 2] = [(1080, 720), (3840, 2160)];
const FIXTURE: &str = "tests/fixtures/expert-game-two-start.json";
const COMMIT: &str = "commit-glove-target";

const PAPER: [u8; 3] = [235, 214, 176];
const GOLD: [u8; 3] = [245, 199, 122];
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

/// The pixel at match-study point `(x, y)`.
fn at(image: &RgbImage, x: f64, y: f64) -> Option<[u8; 3]> {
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

fn no_choices(image: &RgbImage) -> bool {
    [1140.0, 1532.0]
        .into_iter()
        .all(|x| at(image, x, 366.0) != Some(PAPER))
}

/// The park's art is drawn: its box, shrunk to 32 × 16 as Pillow shrinks it, has
/// more than 16 colours. Python's `native_stadium.harbor_rendered`.
fn stadium_rendered(image: &RgbImage) -> bool {
    let park = design_rect(image.dimensions(), 39.0, 155.0, 1073.0, 758.0);
    let colours: HashSet<_> = crop_resize(image, park, (32, 16))
        .pixels()
        .map(|pixel| pixel.0)
        .collect();
    colours.len() > 16
}

/// Both outcome cards on paper, box `selected` (or neither, 0) stroked and its
/// action gold, the other's action the panel's.
fn selection_is(image: &RgbImage, selected: u8) -> bool {
    [(1, 0.0), (2, 392.0)].into_iter().all(|(card, delta)| {
        let chosen = selected == card;
        at(image, 1140.0 + delta, 357.0) == Some(PAPER)
            && border_at(
                image,
                1310.0 + delta,
                348.0,
                &[if chosen { GOLD } else { PAPER }],
            )
            && at(image, 1140.0 + delta, 648.0) == Some(if chosen { GOLD } else { PANEL })
    })
}

fn selection<const SELECTED: u8>(image: &RgbImage) -> bool {
    selection_is(image, SELECTED)
}

/// A blue pawn on `base`: at least 20 of the 11 × 11 pixels around the base,
/// raised 2.2 study pixels, are clearly blue.
fn pawn_at(image: &RgbImage, base: usize) -> bool {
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
    at(image, x, y).is_some_and(|colour| HELP.contains(&colour))
}

fn keyboard<const TARGET: u8>(image: &RgbImage) -> bool {
    border_at(
        image,
        1310.0 + f64::from(TARGET - 1) * 392.0,
        342.0,
        &[FOCUS],
    )
}

fn focus_moved<const BOX: u8>(image: &RgbImage) -> bool {
    let next = if BOX == 1 { 342.0 } else { 603.0 };
    selection_is(image, BOX) && border_at(image, 1702.0, next, &[FOCUS])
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
                at(image, 18.0, 1030.0) == Some(BOARD)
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
/// `SELECTED[n]`: box `n` previewed, or neither for 0.
pub const SELECTED: [&[Part]; 3] = [
    review!(selection::<0>),
    review!(selection::<1>),
    review!(selection::<2>),
];
pub const BATTER_HELP: &[Part] =
    review!(|image| { border_at(image, 974.0, 800.0, &[FOCUS]) && help_at(image, 1055.0, 265.0) });
pub const BATTER_DISMISSED: &[Part] = review!(|image| !help_at(image, 1055.0, 265.0));
pub const DEFENDER_HELP: &[Part] = review!(|image| help_at(image, 506.0, 266.0));
/// `KEYBOARD[n - 1]`: keyboard focus on box `n`.
pub const KEYBOARD: [&[Part]; 2] = [review!(keyboard::<1>), review!(keyboard::<2>)];
/// `FOCUS_MOVED[n - 1]`: box `n` selected and focus moved on to the next control.
pub const FOCUS_MOVED: [&[Part]; 2] = [review!(focus_moved::<1>), review!(focus_moved::<2>)];
/// `RESOLVED[n - 1]`: box `n` cancelled, the stadium drawn with the right runners.
pub const RESOLVED: [&[Part]; 2] = [review!(resolved::<1>), review!(resolved::<2>)];

/// Box `target`'s outcome card, or its Use Glove action with `commit`.
fn choice_point(size: (u32, u32), target: u8, commit: bool) -> (i64, i64) {
    let x = 1310.0 + f64::from(target - 1) * 392.0;
    design_point(size, x, if commit { 632.0 } else { 470.0 })
}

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
    /// names no review mode runs in `--review-buy-round`.
    fn mode(self) -> &'static str {
        match self {
            Self::Practice => "--review-glove",
            Self::GameTwo => "--review-buy-round",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Practice => "Baseball Highlights / Glove Review",
            Self::GameTwo => "Baseball Highlights / Expert Buy Round",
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
    let evidence = tempfile::Builder::new()
        .prefix("baseball-native-glove.")
        .rand_bytes(8)
        .tempdir()?
        .keep();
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
        let directory = evidence.join(fixture.name());
        fs::create_dir(&directory)?;
        let pending = prepare_pending(game, assets, &directory, fixture)?;
        for target in [1, 2] {
            let branch = Branch {
                executable: game,
                assets,
                evidence: directory.join(format!("box-{target}")),
                fixture,
                target,
                pending: &pending,
            };
            fs::create_dir(&branch.evidence)?;
            let committed = branch.check_seats()?;
            for size in SIZES {
                let desktop = branch.evidence.join(format!("{}x{}", size.0, size.1));
                fs::create_dir(&desktop)?;
                branch.review_desktop(&desktop, size, &committed)?;
            }
        }
    }
    println!("Both Glove fixtures, both outcomes, both seats, reopen and recovery passed");
    Ok(ExitCode::SUCCESS)
}

fn open_seat(
    executable: &Path,
    save: &Path,
    assets: Option<&Path>,
    evidence: &Path,
    transcript: &Transcript,
    name: &str,
    mode: &[&str],
) -> Result<ManagerSeat> {
    let command = seat::command(executable, save, name, mode, assets);
    let log = evidence.join(format!("{name}-agent.log"));
    ManagerSeat::open(command, name, &log, transcript)
}

fn activate(revision: u64, kind: &str, name: &str) -> Request {
    let name = Some(name.to_owned());
    match kind {
        "component" => Request::Activate {
            revision,
            component: name,
            choice: None,
        },
        _ => Request::Activate {
            revision,
            component: None,
            choice: name,
        },
    }
}

/// The on-screen control whose `kind` (`component` or `choice`) is `name`.
fn control<'a>(reply: &'a Value, kind: &str, name: &str) -> Option<&'a Value> {
    reply["table"]["controls"]
        .as_array()?
        .iter()
        .find(|item| item[kind] == name && truthy(&item["on_screen"]))
}

/// Python's `native_game_two.activate`: observe, require the control on screen,
/// activate it at the observed revision and return the new observation.
fn choose(seat: &mut ManagerSeat, label: &str, kind: &str, name: &str) -> Result<Value> {
    let before = seat.observe()?;
    let reachable = before["table"]["controls"]
        .as_array()
        .and_then(|controls| controls.iter().find(|item| item[kind] == name))
        .is_some_and(|item| truthy(&item["on_screen"]));
    ensure!(reachable, "{label} cannot reach {kind} {name}");
    let request = activate(revision_of(&before)?, kind, name);
    let after = seat.request(&request, Status::Activated)?;
    Ok(after["observation"].clone())
}

fn revision_of(reply: &Value) -> Result<u64> {
    reply["revision"]
        .as_u64()
        .context("The seat's reply has no revision")
}

/// A value as Python's f-string writes it: a string without its quotes.
fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// Sign the card in market slot five, demote `demotion` and pass.
fn purchase(
    seat: &mut ManagerSeat,
    label: &str,
    identity: &str,
    demotion: &str,
    replacement: &str,
) -> Result<()> {
    let market = choose(seat, label, "component", "inspect-slot-5")?;
    let card = market["offers"][4]["player"]["card"].clone();
    ensure!(
        card["identity"] == identity,
        "Expected {identity} in slot five"
    );
    let instance = plain(&card["instance"]);
    let signed = choose(seat, label, "choice", &format!("sign-5-{instance}"))?;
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
    choose(seat, label, "component", &format!("inspect-{demotion}"))?;
    choose(
        seat,
        label,
        "choice",
        &format!("demote-{demotion}-{instance}"),
    )?;
    choose(seat, label, "choice", "pass").map(drop)
}

fn play(seat: &mut ManagerSeat, label: &str, identity: &str) -> Result<()> {
    choose(seat, label, "component", &format!("inspect-{identity}"))?;
    choose(seat, label, "choice", &format!("play-{identity}")).map(drop)
}

/// Open the fixture at SF's pending Glove decision and return that save.
fn prepare_pending(
    executable: &Path,
    assets: Option<&Path>,
    evidence: &Path,
    fixture: Fixture,
) -> Result<Vec<u8>> {
    let save = evidence.join("pending-source.json");
    let mode = [fixture.mode()];
    if fixture == Fixture::GameTwo {
        let path = root().join(FIXTURE);
        fs::copy(&path, &save).with_context(|| format!("Cannot read {}", path.display()))?;
    }
    let transcript = Transcript::create(&evidence.join("manager-setup.jsonl"))?;
    let mut sf = open_seat(
        executable,
        &save,
        assets,
        evidence,
        &transcript,
        "sf",
        &mode,
    )?;
    let mut ny = None;
    if fixture == Fixture::GameTwo {
        let mut seat = open_seat(
            executable,
            &save,
            assets,
            evidence,
            &transcript,
            "ny",
            &mode,
        )?;
        choose(&mut sf, "sf", "choice", "buy-first-sf")?;
        purchase(&mut sf, "sf", "FA-065", "ST-004", "FA-067")?;
        purchase(&mut seat, "ny", "FA-067", "ST-056", "FA-068")?;
        choose(&mut sf, "sf", "choice", "start-game-two")?;
        play(&mut sf, "sf", "ST-013")?;
        play(&mut seat, "ny", "FA-067")?;
        play(&mut sf, "sf", "FA-065")?;
        ny = Some(seat);
    }
    ensure!(
        truthy(&sf.observe()?["observation"]["field"]["glove_pending"]),
        "The fixture must open at a pending Glove decision"
    );
    // The Python harness closed its seats in reverse order of opening.
    if let Some(ny) = ny {
        ny.quit()?;
    }
    sf.quit()?;
    Ok(fs::read(&save)?)
}

/// Require `commit-glove-target` at `revision` to be refused for `reason`.
fn refused(seat: &mut ManagerSeat, revision: u64, reason: &str) -> Result<()> {
    match seat.request(&activate(revision, "choice", COMMIT), Status::Activated) {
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
    executable: &'a Path,
    assets: Option<&'a Path>,
    evidence: PathBuf,
    fixture: Fixture,
    /// The hit box SF cancels, 1 or 2.
    target: u8,
    pending: &'a [u8],
}

impl Branch<'_> {
    fn seat(
        &self,
        save: &Path,
        transcript: &Transcript,
        name: &str,
        mode: &[&str],
    ) -> Result<ManagerSeat> {
        open_seat(
            self.executable,
            save,
            self.assets,
            &self.evidence,
            transcript,
            name,
            mode,
        )
    }

    /// Check the pending Glove and commit this branch through the manager seats;
    /// return the committed save.
    fn check_seats(&self) -> Result<Vec<u8>> {
        let (fixture, target) = (self.fixture, self.target);
        let save = self.evidence.join("manager.json");
        fs::write(&save, self.pending)?;
        let unchanged = || -> Result<bool> { Ok(fs::read(&save)? == self.pending) };
        let mode = [fixture.mode()];
        let transcript = Transcript::create(&self.evidence.join("manager.jsonl"))?;
        let mut sf = self.seat(&save, &transcript, "sf", &mode)?;
        let mut ny = self.seat(&save, &transcript, "ny", &mode)?;
        let (start, observer) = (sf.observe()?, ny.observe()?);
        let (view, other) = (&start["observation"], &observer["observation"]);
        let revision = revision_of(&start)?;
        ensure!(
            view["field"] == other["field"] && other["decision"].is_null(),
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
            control(&start, "choice", COMMIT).is_none(),
            "Use Glove must wait for a selected outcome"
        );
        ensure!(
            control(&observer, "component", "glove-hit-box-1").is_none()
                && control(&observer, "component", "glove-hit-box-2").is_none(),
            "NY must have no Glove outcome control"
        );

        let defender = fixture.defender();
        for (seat, initial) in [(&mut sf, &start), (&mut ny, &observer)] {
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
                let face = control(initial, "component", component);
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
        for (box_, hit) in [(1, "single"), (2, "home run")] {
            let action = format!("glove-hit-box-{box_}");
            let label = control(&start, "component", &action)
                .and_then(|option| option["label"].as_str())
                .unwrap_or("");
            let (landing, survives, occupancy) = if box_ == 1 {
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
                    projected[box_ - 1],
                    fixture.sf_score()
                ),
                occupancy.to_owned(),
            ];
            ensure!(
                words.iter().all(|word| label.contains(word.as_str())),
                "Preview {box_} should explain this exact projection: {label}"
            );
            if fixture.practice() {
                ensure!(
                    label.contains("Veteran Cyborg scores from second."),
                    "The practice preview must identify the runner scoring from second"
                );
            }
            let preview =
                sf.request(&activate(revision, "component", &action), Status::Activated)?;
            ensure!(
                preview["observation"] == *view
                    && preview["revision"] == revision
                    && preview["table"]["stadium"]["viewport"]
                        == start["table"]["stadium"]["viewport"]
                    && unchanged()?,
                "The preview changed the live state"
            );
            ensure!(
                control(&preview, "choice", COMMIT).is_some(),
                "A preview must offer a separate Use Glove action"
            );
        }

        // Re-select the branch, then commit exactly once with its original revision.
        sf.request(
            &activate(revision, "component", &format!("glove-hit-box-{target}")),
            Status::Activated,
        )?;
        ensure!(
            ny.observe()?["observation"] == *other,
            "SF's preview changed NY's view"
        );
        let committed = sf.request(&activate(revision, "choice", COMMIT), Status::Activated)?;
        let seen = ny.observe()?;
        let last = committed["observation"].clone();
        let field = &last["field"];
        ensure!(
            *field == seen["observation"]["field"] && !truthy(&field["glove_pending"]),
            "Both seats must see the same resolved field"
        );
        let diamonds = &field["diamonds"];
        let bases: Vec<Value> = diamonds[1]["bases"]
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
        let maris = if target == 1 {
            Value::Null
        } else {
            json!("FA-067")
        };
        ensure!(
            diamonds[0]["score"] == fixture.sf_score()
                && diamonds[1]["score"] == projected[usize::from(target) - 1]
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
                && numbers == [&json!(target), &json!(3 - target)],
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
        refused(&mut sf, revision, "revision")?;
        ensure!(
            fs::read(&save)? == committed_bytes && committed_bytes != self.pending,
            "A stale activation changed the save"
        );
        refused(&mut ny, revision_of(&committed)?, "unavailable")?;
        ny.quit()?;
        sf.quit()?;

        let transcript = Transcript::create(&self.evidence.join("manager-reopen.jsonl"))?;
        let mut reopened = self.seat(&save, &transcript, "sf", &mode)?;
        let result = reopened.observe()?;
        ensure!(
            result["observation"] == last,
            "Reopen lost the committed field"
        );
        refused(&mut reopened, revision_of(&result)?, "unavailable")?;
        ensure!(
            fs::read(&save)? == committed_bytes,
            "Repeated activation changed the save"
        );
        reopened.quit()?;

        let recovered = self.evidence.join("recovered.json");
        let transcript = Transcript::create(&self.evidence.join("manager-recover.jsonl"))?;
        let source = save.to_str().context("The save path is not Unicode")?;
        let recover = [fixture.mode(), "--recover-from", source];
        let mut recovery = self.seat(&recovered, &transcript, "sf", &recover)?;
        let restored = recovery.observe()?;
        ensure!(
            restored["observation"] == *view
                && restored["revision"] == revision
                && control(&restored, "choice", COMMIT).is_none(),
            "Recovery must reopen the same pending choice with previews cleared"
        );
        recovery.quit()?;
        ensure!(
            fs::read(&save)? == committed_bytes,
            "Recovery changed the original committed save"
        );
        Ok(committed_bytes)
    }

    /// Launch `seat`'s window on `save` at `size`, its log `{stage}-{seat}.log`.
    fn window(
        &self,
        evidence: &Path,
        save: &Path,
        seat: &str,
        size: (u32, u32),
        stage: &str,
    ) -> Result<Desktop> {
        let log = evidence.join(format!("{stage}-{seat}.log"));
        let mode = [self.fixture.mode()];
        let desktop = Desktop::launch(
            Launch::new(self.executable, save, &log, self.fixture.title())
                .mode(&mode)
                .seat(seat)
                .assets(self.assets)
                .origin((0, 0)),
        )?;
        desktop.resize(size)?;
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
        let commit = choice_point(size, target, true);
        let study = |left, top, right, bottom| design_rect(size, left, top, right, bottom);

        let ny = self.window(evidence, &save, "ny", size, "pending")?;
        capture(&ny, "ny-pending.png", NY_PENDING)?;
        ny.click(commit, 1)?;
        ensure!(
            saved()? == pending,
            "NY's native window accepted an SF decision"
        );
        ny.close()?;

        let sf = self.window(evidence, &save, "sf", size, "pending")?;
        let opening = capture(&sf, "sf-pending.png", SELECTED[0])?;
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
        let live: Bounds = study(0.0, 0.0, 1073.0, 1040.0);
        for (step, selected) in [target, 3 - target, target].into_iter().enumerate() {
            sf.click(choice_point(size, selected, false), 1)?;
            let name = format!("sf-preview-{}.png", step + 1);
            let image = capture(&sf, &name, SELECTED[usize::from(selected)])?;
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
        capture(&sf, "sf-reopened-pending.png", SELECTED[0])?;
        ensure!(
            saved()? == pending,
            "The pending Glove changed after reopening"
        );
        for focused in (target..=2).rev() {
            sf.key(&["shift+Tab"])?;
            let name = format!("sf-keyboard-box-{focused}.png");
            capture(&sf, &name, KEYBOARD[usize::from(focused) - 1])?;
        }
        sf.key(&["Return"])?;
        capture(&sf, "sf-selected.png", SELECTED[usize::from(target)])?;
        ensure!(saved()? == pending, "Keyboard preview committed Glove");
        sf.key(&["Tab"])?;
        let index = usize::from(target) - 1;
        capture(&sf, "sf-selected-with-focus-moved.png", FOCUS_MOVED[index])?;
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
        let after = capture(&sf, "sf-resolved.png", RESOLVED[index])?;
        ensure!(
            same_within(&opening, &after, study(42.0, 158.0, 1070.0, 440.0)),
            "The native stadium moved while resolving the Glove"
        );
        sf.close()?;

        let ny = self.window(evidence, &save, "ny", size, "resolved")?;
        let observer = capture(&ny, "ny-resolved.png", RESOLVED[index])?;
        let stadium = study(39.0, 155.0, 1073.0, 758.0);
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
                json!([1, 2].map(|box_| point(choice_point(size, box_, false)))),
            ),
            (
                "use_glove",
                json!([1, 2].map(|box_| point(choice_point(size, box_, true)))),
            ),
        ];
        fs::write(evidence.join("geometry.json"), python_indented(&geometry)?)?;
        Ok(())
    }
}

/// `json.dumps(members, indent=2)` with the members in Python's order, plus its
/// trailing newline.
fn python_indented(members: &[(&str, Value)]) -> Result<String> {
    let mut text = String::from("{\n");
    for (index, (key, value)) in members.iter().enumerate() {
        let value = serde_json::to_string_pretty(value)?.replace('\n', "\n  ");
        let separator = if index + 1 < members.len() { "," } else { "" };
        text += &format!("  {}: {value}{separator}\n", json!(key));
    }
    Ok(text + "}\n")
}
