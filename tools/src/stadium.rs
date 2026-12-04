//! `scripts/native-stadium`: replay the game-two Visitor opener through both manager
//! seats, then through the ordinary X11 window at 1080 × 720, 1280 × 800 and
//! 3840 × 2160, with the Harbor Arcade anchored throughout.
//!
//! Python's `scripts/native_stadium.py`, readable at commit `ca9a65f`, defined what is
//! checked: the opening hands and prompts, keyboard travel between a face, its help and
//! its Play control, pointer travel across the clearance beneath each face, the bases
//! left visible by hand help, and one legal opener that leaves the stadium in place.
//! Every box below is that route's independent reading of the selected 1920 × 1080
//! match study; nothing comes from the game's layout code. `scripts/native-buy-round
//! --game-two` reads the stadium with these functions, as Python's game-two route
//! imported them.
use crate::{
    buy_round::control_position,
    buy_round::{self, FIXTURE, HANDS, Hand, MODE, purchase},
    checks::{Bounds, GOLD, Part, design_rect, first_failure, more_colours_than},
    checks::{pixel, round, same_within},
    desktop,
    json::{array, at, is_none},
    market::{FOCUS, FRAME, FaceBox, row_runs},
    pillow::crop_resize,
    run::{Run, quit_all},
    seat::{self, Target, Transcript, named},
    source::{Executable, evidence_directory},
    start_game::card_keys,
    wait::{TIMEOUT, checked_after, wait_for},
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use unfolded_dev_tools::{digest, process::pause};

const LAUNCHER: &str = "scripts/native-stadium";
pub const SIZES: [(u32, u32); 3] = [(1080, 720), (1280, 800), (3840, 2160)];
/// The board around the park.
pub const BOARD: [u8; 3] = [21, 40, 47];
/// The centres of first, second and third base and home plate in the 1920 × 1080
/// field composition, Python's "Centers at Home". The native camera projects the four
/// base anchors from the measured park.
pub const BASE_POINTS: [(&str, (f64, f64)); 4] = [
    ("first", (651.0, 550.0)),
    ("second", (556.0, 482.0)),
    ("third", (461.0, 550.0)),
    ("home", (556.0, 629.0)),
];

/// Python's `geometry(size)`: where the match study puts the stadium at a size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// The match study's scale.
    pub scale: f64,
    /// The park.
    pub park: Bounds,
    /// The six hand faces, the top row's three left to right and then the bottom row's.
    pub hand_faces: [FaceBox; 6],
}

/// Python's `geometry(size)`.
pub fn geometry(size: (u32, u32)) -> Geometry {
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let face = |index: usize| {
        let (x, y) = (
            [1130.0, 1382.0, 1634.0][index % 3],
            [258.0, 633.0][index / 3],
        );
        FaceBox::from(design_rect(size, x, y, x + 222.0, y + 309.0))
    };
    Geometry {
        scale: f64::min(width / 1920.0, height / 1080.0),
        park: design_rect(size, 39.0, 155.0, 1073.0, 758.0),
        hand_faces: std::array::from_fn(face),
    }
}

/// Maximum downward shift in 1920 × 1080 design units when a wrapped Recent plays
/// summary pushes the regulation hand grid below its default `y = 258` baseline.
pub const MAX_HAND_WRAP_SHIFT: f64 = 70.0;

/// Python's `faces_visible`: each face has a frame run nearly its width on one of
/// its first rows.
pub fn faces_visible(image: &RgbImage, faces: &[FaceBox], scale: f64) -> bool {
    faces.iter().all(|face| {
        let minimum = (face.right - face.left) - round(22.0 * scale);
        (face.top..=face.top + round(3.0 * scale))
            .any(|y| !row_runs(image, y, FRAME, minimum, Some((face.left, face.right))).is_empty())
    })
}

/// Locates `count` regulation hand faces, allowing a uniform downward shift when a
/// wrapped heading pushes the hand grid below `stadium.hand_faces[0].top`.
pub fn locate_hand_faces(
    image: &RgbImage,
    stadium: &Geometry,
    count: usize,
) -> Option<Vec<FaceBox>> {
    let base = stadium.hand_faces.get(..count)?;
    if base.is_empty() {
        return Some(Vec::new());
    }
    if faces_visible(image, base, stadium.scale) {
        return Some(base.to_vec());
    }
    let max_shift = round(MAX_HAND_WRAP_SHIFT * stadium.scale);
    for shift in 1..=max_shift {
        let exact_top = base.iter().all(|face| {
            let minimum = (face.right - face.left) - round(22.0 * stadium.scale);
            !row_runs(
                image,
                face.top + shift,
                FRAME,
                minimum,
                Some((face.left, face.right)),
            )
            .is_empty()
        });
        if exact_top {
            return Some(
                base.iter()
                    .map(|face| FaceBox {
                        top: face.top + shift,
                        bottom: face.bottom + shift,
                        ..*face
                    })
                    .collect(),
            );
        }
    }
    None
}

/// Python's `outline`: `colour` just above the face's middle column.
pub fn outline(image: &RgbImage, face: FaceBox, scale: f64, colour: [u8; 3]) -> bool {
    let x = face.center_x();
    (face.top - round(7.0 * scale)..face.top).any(|y| pixel(image, (x, y)) == Some(colour))
}

/// Python's `action_span`: the rows `[first, last + 1)` painted `colour` a fifth of the
/// way across the face, 17 to 55 design units below it.
pub fn action_span(
    image: &RgbImage,
    face: FaceBox,
    scale: f64,
    colour: [u8; 3],
) -> Option<(i64, i64)> {
    let x = face.left + (face.right - face.left) / 5;
    let mut painted = (face.bottom + round(17.0 * scale)..face.bottom + round(55.0 * scale))
        .filter(|&y| pixel(image, (x, y)) == Some(colour));
    let first = painted.next()?;
    Some((first, painted.next_back().unwrap_or(first) + 1))
}

/// The route's `visible_y[-1]`: the lowest row between the face's bottom and Play at
/// `action_top` that its middle column paints gold or focus, the outline beneath it.
pub fn outline_below(image: &RgbImage, face: FaceBox, action_top: i64) -> Option<i64> {
    let x = face.center_x();
    (face.bottom..action_top).rfind(
        |&y| matches!(pixel(image, (x, y)), Some(colour) if colour == GOLD || colour == FOCUS),
    )
}

/// Python's `harbor_rendered`: the park shrunk to 32 × 16 holds more than 16 colours.
pub fn harbor_rendered(image: &RgbImage, park: Bounds) -> bool {
    more_colours_than(&crop_resize(image, park, (32, 16)), (0, 0), (32, 16), 16)
}

/// [`harbor_rendered`] for the park of `image`'s [`geometry`].
pub fn harbor(image: &RgbImage) -> bool {
    harbor_rendered(image, geometry(image.dimensions()).park)
}

/// The route's `static` box: the upper half of the park, two pixels inside its edges,
/// which must not change across the play.
pub fn anchored_area((left, top, right, bottom): Bounds) -> Bounds {
    (left + 2, top + 2, right - 2, (top + bottom) / 2)
}

/// `check_park`'s pixels outside the park, then inside it.
type Samples = [[Option<[u8; 3]>; 4]; 2];

/// `check_park`'s samples: two pixels outside each edge's middle, then two inside. A
/// sample off the frame is `None`, neither board nor art, and reads as `outside`;
/// Python's `getpixel` raised.
fn park_samples(image: &RgbImage, (left, top, right, bottom): Bounds) -> Samples {
    let (left, top, right, bottom): (i64, i64, i64, i64) =
        (left.into(), top.into(), right.into(), bottom.into());
    let (middle_x, middle_y) = ((left + right) / 2, (top + bottom) / 2);
    let at = |points: [(i64, i64); 4]| points.map(|point| pixel(image, point));
    [
        at([
            (left - 2, middle_y),
            (middle_x, top - 2),
            (right + 2, middle_y),
            (middle_x, bottom + 2),
        ]),
        at([
            (left + 2, middle_y),
            (middle_x, top + 2),
            (right - 2, middle_y),
            (middle_x, bottom - 2),
        ]),
    ]
}

fn board_outside([outside, _]: Samples) -> bool {
    outside.iter().all(|&pixel| pixel == Some(BOARD))
}

fn art_inside([_, inside]: Samples) -> bool {
    inside
        .iter()
        .all(|pixel| pixel.is_some_and(|pixel| pixel != BOARD))
}

/// Python's `check_park`: the board surrounds the park's design bounds, the art fills
/// them, and the art is rendered. It fails where [`PARK`] does.
pub fn check_park(image: &RgbImage, park: Bounds) -> Result<()> {
    let samples = park_samples(image, park);
    let tuple = |samples: [Option<[u8; 3]>; 4]| {
        let colours: Vec<_> = samples
            .iter()
            .map(|sample| sample.map_or("outside".into(), |[r, g, b]| format!("({r}, {g}, {b})")))
            .collect();
        format!("({})", colours.join(", "))
    };
    ensure!(
        board_outside(samples) && art_inside(samples),
        "The rendered stadium must fill the 1034 × 603 design bounds, sampled {} / {}",
        tuple(samples[0]),
        tuple(samples[1])
    );
    ensure!(
        harbor_rendered(image, park),
        "The stadium art must be rendered inside its viewport"
    );
    Ok(())
}

/// Python's `check_visible_bases`: hand help leaves the area around each base exactly
/// as it was at rest. On a difference, `help` is saved to `failure`.
pub fn check_visible_bases(
    rest: &RgbImage,
    help: &RgbImage,
    park: Bounds,
    scale: f64,
    failure: &Path,
) -> Result<()> {
    for (base, (x, y)) in BASE_POINTS {
        let px = round(f64::from(park.0) + (x - 39.0) * scale);
        let py = round(f64::from(park.1) + (y - 155.0) * scale);
        let margin = round(12.0 * scale);
        // Pillow pads both crops alike where the area leaves the frame.
        let inside = |value: i64| u32::try_from(value.max(0)).unwrap_or(u32::MAX);
        let area = (
            inside(px - margin),
            inside(py - margin),
            inside(px + margin),
            inside(py + margin),
        );
        if !same_within(rest, help, area) {
            help.save(failure)?;
            bail!(
                "Hand help must leave {base} base visible. See {}",
                failure.display()
            );
        }
    }
    Ok(())
}

const BOARD_OUTSIDE: Part = ("board outside", |image| {
    board_outside(park_samples(image, geometry(image.dimensions()).park))
});
const ART_INSIDE: Part = ("art inside", |image| {
    art_inside(park_samples(image, geometry(image.dimensions()).park))
});

/// Wait for the park to fill its bounds and all six faces to have frames.
pub const RENDERED: &[Part] = &[
    BOARD_OUTSIDE,
    ART_INSIDE,
    ("harbor", harbor),
    ("six faces", |image| {
        let stadium = geometry(image.dimensions());
        faces_visible(image, &stadium.hand_faces, stadium.scale)
    }),
];

/// The route's `waiting_frame` closure: the hand has left after the play.
pub const WAITING: &[Part] = &[("faces hidden", |image| {
    let stadium = geometry(image.dimensions());
    !faces_visible(image, &stadium.hand_faces, stadium.scale)
})];

/// Python's `check_park` as a frame check.
pub const PARK: &[Part] = &[BOARD_OUTSIDE, ART_INSIDE, ("harbor", harbor)];

/// Python's Play height: within two pixels of 32 design units.
pub fn play_height((top, bottom): (i64, i64), scale: f64) -> bool {
    ((bottom - top) as f64 - 32.0 * scale).abs() <= 2.0
}

/// Python's `visible_y[-1]` where it is 14 design units, within two pixels, above
/// Play at `action_top`: the outline beneath the face.
pub fn clearance(image: &RgbImage, face: FaceBox, scale: f64, action_top: i64) -> Option<i64> {
    outline_below(image, face, action_top)
        .filter(|&visible| ((action_top - visible - 1) as f64 - 14.0 * scale).abs() <= 2.0)
}

/// Face `FACE` of `image`'s [`geometry`], 1 to 6, and the study's scale.
fn face<const FACE: usize>(image: &RgbImage) -> (FaceBox, f64) {
    let stadium = geometry(image.dimensions());
    (stadium.hand_faces[FACE - 1], stadium.scale)
}

fn focused<const FACE: usize>(image: &RgbImage) -> bool {
    let (face, scale) = face::<FACE>(image);
    outline(image, face, scale, FOCUS)
}

fn play<const FACE: usize>(image: &RgbImage) -> bool {
    let (face, scale) = face::<FACE>(image);
    action_span(image, face, scale, GOLD).is_some()
}

/// Face `$face` hovered: Play beneath it, 32 units tall, 14 units below its outline.
macro_rules! hovered {
    ($face:literal) => {
        &[
            ("Play", play::<$face>),
            ("32 units", |image| {
                let (face, scale) = face::<$face>(image);
                action_span(image, face, scale, GOLD).is_some_and(|span| play_height(span, scale))
            }),
            ("14 units", |image| {
                let (face, scale) = face::<$face>(image);
                action_span(image, face, scale, GOLD)
                    .and_then(|(top, _)| clearance(image, face, scale, top))
                    .is_some()
            }),
        ]
    };
}

/// The route's first keyboard wait: Tab focuses the first face.
pub const FIRST_FOCUSED: &[Part] = &[("focus outline", focused::<1>)];
/// The second: Tab moves from the first face to its disclosure.
pub const FIRST_DISCLOSED: &[Part] = &[("gold outline", |image| {
    let (face, scale) = face::<1>(image);
    outline(image, face, scale, GOLD)
})];
/// The third: Tab reaches the first face's Play.
pub const FIRST_PLAY_FOCUSED: &[Part] = &[("focused Play", |image| {
    let (face, scale) = face::<1>(image);
    action_span(image, face, scale, FOCUS).is_some()
})];
/// After Escape: the first face focused without Play. The route reads two frames.
pub const DISMISSED: &[Part] = &[
    ("focus outline", focused::<1>),
    ("Play closed", |image| !play::<1>(image)),
];
/// Tab reopening on the second face: focused, with Play. The route reads two frames.
pub const SECOND_OPENED: &[Part] = &[("focus outline", focused::<2>), ("Play", play::<2>)];
/// `HOVERED[n - 1]`: the pointer on face `n`, as the route reads it after its Play wait.
pub const HOVERED: [&[Part]; 6] = [
    hovered!(1),
    hovered!(2),
    hovered!(3),
    hovered!(4),
    hovered!(5),
    hovered!(6),
];

#[derive(clap::Args)]
pub struct Args {
    /// The audited owner-local art collection
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Test an already built desktop binary
    #[arg(long)]
    binary: Option<PathBuf>,
}

pub fn run(args: Args) -> Result<ExitCode> {
    let evidence = evidence_directory("baseball-native-stadium.")?;
    println!("Stadium evidence in {}", evidence.display());
    desktop::check_display(LAUNCHER, SIZES[2])?;
    let executable = Executable::select(args.binary.as_deref(), None)?;
    executable.record(&evidence)?;
    // Python named a supplied binary as given.
    let named = args.binary.as_deref().unwrap_or(&executable.path);
    let built = digest(&executable.path)?;
    fs::write(
        evidence.join("inputs.sha256"),
        format!(
            "{built}  {}\n{}  {FIXTURE}\n",
            named.display(),
            digest(&buy_round::fixture())?
        ),
    )?;
    let run = Run {
        executable: &executable.path,
        assets: args.assets.as_deref(),
        evidence,
    };
    review_managers(&run)?;
    let opener = fs::read(run.evidence.join("visitor-opener.json"))?;
    let committed = fs::read(run.evidence.join("manager-after-play.json"))?;
    for size in SIZES {
        let capture = run.evidence.join(format!("{}x{}", size.0, size.1));
        fs::create_dir(&capture)?;
        review_window(&run, &capture, size, &opener, &committed)?;
    }
    ensure!(
        digest(&executable.path)? == built,
        "The executable changed during verification"
    );
    println!(
        "Both seats and all three X11 client sizes replayed the exact Visitor card with an anchored stadium."
    );
    Ok(ExitCode::SUCCESS)
}

/// The symbol marks the hand inspection in `reply` discloses.
fn marks(reply: &Value) -> Result<Vec<&str>> {
    array(&reply["table"]["hand_inspection"]["symbols"], "symbols")?
        .iter()
        .map(|symbol| {
            at(symbol, "/mark")?
                .as_str()
                .with_context(|| format!("A symbol has no mark: {symbol}"))
        })
        .collect()
}

/// Python's `hand_faces`: the position of each card's face control, which must be on
/// screen.
fn hand_faces(reply: &Value, cards: &Hand) -> Result<Vec<(f64, f64)>> {
    let faces: Vec<_> = cards
        .iter()
        .map(|(identity, _)| named(reply, Target::Component(&format!("inspect-{identity}"))))
        .collect();
    ensure!(
        faces.iter().all(Option::is_some),
        "Every opening card needs a reachable face"
    );
    faces.into_iter().flatten().map(control_position).collect()
}

/// Python's `check_grid`: three aligned columns and two rows, in hand order.
pub fn check_grid(faces: &[(f64, f64)]) -> Result<()> {
    let (top, bottom) = faces.split_at(3);
    ensure!(
        top[0].1 == top[1].1
            && top[1].1 == top[2].1
            && bottom[0].1 == bottom[1].1
            && bottom[1].1 == bottom[2].1
            && bottom[2].1 > top[0].1
            && top
                .iter()
                .map(|face| face.0)
                .eq(bottom.iter().map(|face| face.0))
            && top[0].0 < top[1].0
            && top[1].0 < top[2].0,
        "The opening faces must form three aligned columns and two rows in hand order"
    );
    Ok(())
}

/// The Visitor opener as both seats first see it: the standing, each manager's own
/// hand alone, and the prompts, with no face controls for the observer.
pub fn check_opening(opening: &Value, observer: &Value) -> Result<()> {
    for (index, reply) in [opening, observer].into_iter().enumerate() {
        let view = &reply["observation"];
        let scores = || -> Result<Vec<&Value>> {
            array(&view["field"]["diamonds"], "diamonds")?
                .iter()
                .map(|diamond| at(diamond, "/score"))
                .collect()
        };
        ensure!(
            view["standing"] == json!({"game": 2, "home": "new_york", "wins": [0, 1]})
                && scores()? == [&json!(0), &json!(0)]
                && view["acting_manager"] == "san_francisco",
            "Game runs, series wins, Home and the acting manager must be distinct"
        );
        let other = || {
            view["rosters"][1 - index]
                .as_object()
                .context("The seat reported no opponent's roster")
        };
        ensure!(
            card_keys(array(&view["rosters"][index]["hand"], "hand")?)? == HANDS[index]
                && !other()?.contains_key("hand"),
            "Each manager must see their own exact hand and only their own hand"
        );
    }
    ensure!(
        opening["table"]["stadium"]["prompt"] == "Play your first player"
            && observer["table"]["stadium"]["prompt"] == "Waiting for San Francisco to open"
            && is_none(observer, "/observation/decision")?
            && is_none(observer, "/table/hand_inspection")?,
        "The Home manager may watch the Visitor opener without seeing their choice"
    );
    for control in array(&observer["table"]["controls"], "controls")? {
        let component = at(control, "/component")?.as_str().unwrap_or("");
        ensure!(
            !component.starts_with("inspect-"),
            "Waiting must not expose face controls for the Visitor's hand"
        );
    }
    Ok(())
}

/// After SF's legal opener: the park stays put, Home is asked to respond to the public
/// threat, and the selected Veteran Natural stands in SF's slot below the park.
pub fn check_public_threat(opening: &Value, response: &Value, waiting: &Value) -> Result<()> {
    let viewport = at(opening, "/table/stadium/viewport")?;
    for reply in [response, waiting] {
        ensure!(
            at(reply, "/table/stadium/viewport")? == viewport,
            "The stadium must remain anchored after a legal play"
        );
    }
    ensure!(
        response["table"]["stadium"]["prompt"] == "Choose a response to the threat"
            && waiting["table"]["stadium"]["prompt"] == "Waiting for New York to respond"
            && response["table"]["stadium"]["threat"]
                == "San Francisco's Veteran Natural threatens a single."
            && waiting["table"]["stadium"]["recent_plays"]
                == json!(["San Francisco played Veteran Natural, threatening a single."])
            && at(response, "/observation/field")? == at(waiting, "/observation/field")?,
        "Both seats must see the public threat, with the next choice going to Home"
    );
    let slot = named(waiting, Target::Component("inspect-field-opener"));
    let park = array(at(waiting, "/table/stadium/viewport")?, "stadium viewport")?;
    ensure!(
        park.len() == 4,
        "The stadium viewport must be x, y, width and height, not {park:?}"
    );
    let park = park
        .iter()
        .map(|value| {
            value
                .as_f64()
                .context("The stadium viewport must be numbers")
        })
        .collect::<Result<Vec<_>>>()?;
    let (park_x, park_y, park_width, park_height) = (park[0], park[1], park[2], park[3]);
    let in_slot = match slot {
        None => false,
        Some(slot) => {
            let label = at(slot, "/label")?
                .as_str()
                .context("The opener's slot has no label")?;
            label.contains("Veteran Natural, SF In Play") && {
                let (x, y) = control_position(slot)?;
                park_x < x && x < park_x + park_width / 2.0 && y > park_y + park_height
            }
        }
    };
    ensure!(
        in_slot,
        "The first played card belongs in the SF slot below the park"
    );
    let in_play = array(&waiting["observation"]["rosters"][0]["in_play"], "in-play")?
        .last()
        .context("SF has no card in play")?;
    ensure!(
        at(in_play, "/card")? == &json!({"identity": "ST-013", "instance": 98}),
        "Play must use the selected physical Veteran Natural"
    );
    Ok(())
}

fn review_managers(run: &Run) -> Result<()> {
    let evidence = &run.evidence;
    let save = evidence.join("manager-series.json");
    fs::copy(buy_round::fixture(), &save)?;
    let transcript = Transcript::create(&evidence.join("manager-transcript.jsonl"))?;
    let mut sf = run.open_seat_in(MODE, &transcript, evidence, &save, "sf")?;
    let mut ny = run.open_seat_in(MODE, &transcript, evidence, &save, "ny")?;
    sf.activate(Target::Choice("buy-first-sf"))?;
    purchase(|target| sf.activate(target), "FA-065", "ST-004", "FA-067")?;
    purchase(|target| ny.activate(target), "FA-067", "ST-056", "FA-068")?;
    sf.activate(Target::Choice("start-game-two"))?;
    fs::copy(&save, evidence.join("visitor-opener.json"))?;
    let opening = sf.observe()?;
    let observer = ny.observe()?;
    check_opening(&opening, &observer)?;
    check_grid(&hand_faces(&opening, &HANDS[0])?)?;

    let revision = seat::revision(&opening)?;
    let before = fs::read(&save)?;
    let first = sf.key(revision, "Tab", None)?;
    ensure!(
        first["table"]["focus"]["component"] == "inspect-FA-065",
        "Tab must focus the first opening face"
    );
    ensure!(
        marks(&first)? == ["S", "PH"],
        "Frankie Foxx must disclose only his printed Slow and PH symbols"
    );
    let help_focus = sf.key(revision, "Tab", None)?;
    ensure!(
        help_focus["table"]["focus"]["component"] == "hand-help-FA-065",
        "Tab must reach the disclosure directly from its source face"
    );
    let action_focus = sf.key(revision, "Tab", None)?;
    ensure!(
        action_focus["table"]["focus"]["choice"] == "play-FA-065",
        "Tab must reach the explicit Play control"
    );
    let reversed_focus = sf.key(revision, "Shift+Tab", None)?;
    ensure!(
        reversed_focus["table"]["focus"]["component"] == "hand-help-FA-065",
        "Reverse Tab must return to the same disclosure from Play"
    );
    let dismissed = sf.key(revision, "Escape", None)?;
    ensure!(
        dismissed["table"]["focus"]["component"] == "inspect-FA-065"
            && is_none(&dismissed, "/table/hand_inspection")?
            && is_none(&sf.observe()?, "/table/hand_inspection")?,
        "Escape must retain the focused face and suppress its disclosure"
    );
    let next_face = sf.key(revision, "Tab", None)?;
    ensure!(
        next_face["table"]["focus"]["component"] == "inspect-ST-013" && marks(&next_face)? == ["A"],
        "Focus on a different face must rearm help with that player's symbols"
    );
    ensure!(
        next_face["table"]["hand_inspection"]["card"]
            == json!({"identity": "ST-013", "instance": 98}),
        "The inspection must bind the full card, including its physical instance"
    );
    let unavailable = "named control is unavailable";
    sf.refuse(revision, "play-FA-065", unavailable)?;
    ny.refuse(revision, "play-ST-013", unavailable)?;
    ensure!(
        fs::read(&save)? == before
            && at(&next_face, "/observation")? == at(&opening, "/observation")?,
        "Focus, dismissal and inaccessible card or seat requests must preserve the position"
    );

    // A refusal deliberately disarms further input on that connection.
    let resumed = evidence.join("resumed-sf");
    fs::create_dir(&resumed)?;
    let mut again = run.open_seat_in(MODE, &transcript, &resumed, &save, "sf")?;
    again.activate(Target::Component("inspect-ST-013"))?;
    again.activate(Target::Choice("play-ST-013"))?;
    let committed = fs::read(&save)?;
    let response = ny.observe()?;
    let waiting = again.observe()?;
    check_public_threat(&opening, &response, &waiting)?;
    again.refuse(revision, "play-ST-013", "Outdated")?;
    ensure!(
        fs::read(&save)? == committed,
        "A stale play must leave the committed position intact"
    );
    fs::write(evidence.join("manager-after-play.json"), &committed)?;
    quit_all(vec![sf, ny, again])
}

/// Where the pointer reached one face's Play: the route's `points` entry.
pub struct Reach {
    pub face: FaceBox,
    pub gap: (i64, i64),
    pub play: (i64, i64),
}

/// `geometry.json` as Python's `json.dumps({"client": …, "stadium": …, "hand": …},
/// indent=2)` wrote it, with its final newline.
pub fn geometry_json(size: (u32, u32), park: Bounds, hand: &[Reach]) -> String {
    let hand = hand
        .iter()
        .map(|reach| {
            let FaceBox {
                left,
                top,
                right,
                bottom,
            } = reach.face;
            // Members in Python's order, which is also alphabetical.
            json!({
                "face": [left, top, right, bottom],
                "gap": [reach.gap.0, reach.gap.1],
                "play": [reach.play.0, reach.play.1],
            })
        })
        .collect();
    let member = |value: Value| {
        serde_json::to_string_pretty(&value)
            .expect("JSON values serialize")
            .replace('\n', "\n  ")
    };
    format!(
        "{{\n  \"client\": {},\n  \"stadium\": {},\n  \"hand\": {}\n}}\n",
        member(json!([size.0, size.1])),
        member(json!([park.0, park.1, park.2, park.3])),
        member(Value::Array(hand)),
    )
}

fn review_window(
    run: &Run,
    evidence: &Path,
    size: (u32, u32),
    opener: &[u8],
    committed: &[u8],
) -> Result<()> {
    let (width, height) = size;
    let Geometry {
        scale: s,
        park,
        hand_faces: faces,
    } = geometry(size);
    let save = evidence.join("series.json");
    fs::write(&save, opener)?;
    let desktop = run.launch(&save, &evidence.join("desktop.log"), "sf")?;
    // Python read the geometry once, right after the synchronous resize.
    desktop.resize_sync(size)?;
    let desktop::Geometry {
        origin, size: got, ..
    } = desktop.geometry()?;
    ensure!(
        origin == (0, 0) && got == size,
        "Expected an actual {width} × {height} X11 client"
    );
    let frame = || desktop.frame(size);
    let wait = |seconds: f64| pause(Duration::from_secs_f64(seconds));
    let (w, h) = (i64::from(width), i64::from(height));
    desktop.move_pointer((w - 5, h - 5))?;
    // As in Python, each non-wait reading grabs its own frame.
    let play_in = |image: &RgbImage, face| action_span(image, face, s, GOLD);
    let play_under = |face| -> Result<_> { Ok(play_in(&frame()?, face)) };
    let after_keys = |keys: &[&str],
                      description: &str,
                      probe: &dyn Fn(&RgbImage) -> Result<(), &'static str>|
     -> Result<()> {
        let before = frame()?;
        desktop.key(keys)?;
        checked_after(description, &before, TIMEOUT, frame, probe)
    };
    let parts_after_keys = |keys: &[&str], description: &str, parts: &[Part]| {
        after_keys(keys, description, &|image| {
            first_failure(parts, image).map_or(Ok(()), Err)
        })
    };

    // Exempt: first render of a fresh window.
    let rest = desktop.capture_when(size, &evidence.join("at-rest.png"), RENDERED, None)?;

    let first = faces[0];
    parts_after_keys(&["Tab"], "Tab focusing the first face", FIRST_FOCUSED)?;
    parts_after_keys(
        &["Tab"],
        "Tab moving from face to the disclosure",
        FIRST_DISCLOSED,
    )?;
    parts_after_keys(&["Tab"], "Tab reaching Play", FIRST_PLAY_FOCUSED)?;
    after_keys(
        &["shift+Tab"],
        "reverse Tab returning to the disclosure",
        &|image| {
            action_span(image, first, s, FOCUS)
                .is_none()
                .then_some(())
                .ok_or("focused Play closed")
        },
    )?;
    after_keys(&["Escape"], "Escape closing the disclosure", &|image| {
        play_in(image, first)
            .is_none()
            .then_some(())
            .ok_or("Play closed")
    })?;
    // Exempt: dwell check expects the disclosure to remain closed.
    wait(0.55)?;
    ensure!(
        outline(&frame()?, first, s, FOCUS) && play_under(first)?.is_none(),
        "Escape must keep the face focused without reopening Play"
    );
    after_keys(&["Tab"], "Tab reopening on a different face", &|image| {
        if !outline(image, faces[1], s, FOCUS) {
            return Err("focus outline");
        }
        play_in(image, faces[1]).map(drop).ok_or("Play")
    })?;

    let mut points = Vec::new();
    for (index, &face) in faces.iter().enumerate() {
        let number = index + 1;
        let x = face.center_x();
        let before = frame()?;
        desktop.move_pointer(face.center())?;
        let (action_top, action_bottom) = checked_after(
            &format!("Play under opening face {number}"),
            &before,
            TIMEOUT,
            frame,
            |image| play_in(image, face).ok_or("Play"),
        )?;
        ensure!(
            play_height((action_top, action_bottom), s),
            "The displayed Play control on face {number} must be 32 design units"
        );
        let highlight = frame()?;
        let failure = evidence.join(format!("face-{number}-help.png"));
        check_visible_bases(&rest, &highlight, park, s, &failure)?;
        let Some(visible) = clearance(&highlight, face, s, action_top) else {
            bail!("Face {number} must have 14 visible design units between outline and Play");
        };
        let gap = (visible + action_top) / 2;
        // Exempt: slow pointer travel, clearance click, and action-edge travel expect
        // Play to stay open without changing state.
        for y in [face.bottom - round(12.0 * s), face.bottom, gap] {
            desktop.move_pointer((x, y))?;
            wait(0.17)?;
        }
        wait(0.42)?;
        ensure!(
            play_under(face)?.is_some(),
            "Play disappeared during slow pointer travel"
        );
        desktop.click((x, gap), 1)?;
        ensure!(
            fs::read(&save)? == opener && play_under(face)?.is_some(),
            "Clicking the clearance must preserve the position and the open disclosure"
        );
        let aim = (x, (action_top + action_bottom) / 2);
        desktop.move_pointer((x, action_top))?;
        wait(0.17)?;
        ensure!(
            play_under(face)?.is_some(),
            "Play disappeared at the action edge"
        );
        desktop.move_pointer(aim)?;
        wait(0.16)?;
        points.push(Reach {
            face,
            gap: (x, gap),
            play: aim,
        });
        frame()?.save(evidence.join(format!("face-{number}-play.png")))?;
        ensure!(
            play_under(face)?.is_some(),
            "The pointer could not reach Play"
        );
    }

    // Exempt: travelling across the row gap to beside-card help expects the source
    // face's disclosure to stay open without changing state.
    // Travel across the row gap and then up the gutter to the help.
    // The panel occupies the outfield above the bases for either hand row.
    let (x, y) = points.last().context("No face was reached")?.gap;
    let help_x = round((w as f64 - 1920.0 * s) / 2.0 + 1122.0 * s);
    let help_y = round((h as f64 - 1080.0 * s) / 2.0 + 265.0 * s);
    desktop.move_pointer((x, y))?;
    for fraction in [0.15, 0.35, 0.55, 0.75, 1.0] {
        desktop.move_pointer((round(x as f64 + (help_x - x) as f64 * fraction), y))?;
        wait(0.12)?;
    }
    for fraction in [0.25, 0.5, 0.75, 1.0] {
        desktop.move_pointer((help_x, round(y as f64 + (help_y - y) as f64 * fraction)))?;
        wait(0.12)?;
    }
    desktop.move_pointer((help_x - round(20.0 * s), help_y))?;
    wait(0.35)?;
    ensure!(
        play_under(faces[5])?.is_some(),
        "Pointer travel to the help lost the source face"
    );
    frame()?.save(evidence.join("beside-card-help.png"))?;

    // The seat check above played the second card in this exact position.
    let before = frame()?;
    desktop.move_pointer(faces[1].center())?;
    checked_after(
        "the same Veteran Natural's Play",
        &before,
        TIMEOUT,
        frame,
        |image| play_in(image, faces[1]).ok_or("Play"),
    )?;
    let before_play = frame()?;
    desktop.click(points[1].play, 1)?;
    wait_for("the Veteran Natural's legal opener", TIMEOUT, || {
        Ok((fs::read(&save)? != opener).then_some(()))
    })?;
    ensure!(
        fs::read(&save)? == committed,
        "The native and seat plays selected different cards"
    );
    let waiting = desktop.capture_from(
        size,
        &evidence.join("visitor-played.png"),
        WAITING,
        &before_play,
    )?;
    check_park(&waiting, park)?;
    ensure!(
        same_within(&rest, &waiting, anchored_area(park)),
        "The stadium background changed position across the play"
    );
    fs::write(
        evidence.join("geometry.json"),
        geometry_json(size, park, &points),
    )?;
    desktop.close()
}
