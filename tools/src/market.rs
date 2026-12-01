//! `scripts/native-buy-round --market`: read the Press Box's six offers through the
//! manager seat and the ordinary X11 window at 1080 × 720 and 3840 × 2160.
//!
//! Python's `scripts/native_market.py`, readable at commit `ca9a65f`, defined what is
//! checked: six stable offers at their printed prices, help beside each face across a
//! non-committing gap, pointer and keyboard travel between a face, its help and its
//! Sign action, the unaffordable $7 offer without one, and one explicit purchase. The
//! colours and the bands searched beneath a face are that route's; nothing comes from
//! the game's layout.
use crate::{
    buy_round::{self, MODE, SIZES},
    checks::{Bounds, GOLD, Part, first_failure, pixel, round, scale},
    json::{at, list, plain, text},
    run::{self, Replay, Run},
    seat::{self, Target, Transcript, controls},
    stadium::BOARD,
    wait::{TIMEOUT, checked_after, found_after, wait_checked, wait_for},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    ops::Range,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use unfolded_dev_tools::process::pause;

const LAUNCHER: &str = "scripts/native-buy-round --market";

// These colours identify visible chrome on the ordinary window. Card content, help
// and actions are found in the captured client rather than from seat pixels.
pub const FRAME: [u8; 3] = [81, 107, 101];
pub const FOCUS: [u8; 3] = [255, 242, 205];
pub const PAPER: [u8; 3] = [248, 238, 217];
/// The alternating paper of symbol-help rows, [`PAPER`] first (src/tabletop/card_help.rs).
pub const HELP_ROWS: [[u8; 3]; 2] = [PAPER, [237, 220, 186]];
pub const HEADER: [u8; 3] = [26, 41, 33];

/// One framed offer face, `right` exclusive, as `card_boxes` measured it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceBox {
    pub left: i64,
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
}

impl FaceBox {
    /// The face's middle column, `(left + right) // 2`.
    pub fn center_x(self) -> i64 {
        (self.left + self.right) / 2
    }

    /// The face's middle, where the route points at it.
    pub fn center(self) -> (i64, i64) {
        (self.center_x(), (self.top + self.bottom) / 2)
    }

    /// The middle of its top edge, where its hover or focus outline is read.
    pub fn top_center(self) -> (i64, i64) {
        (self.center_x(), self.top)
    }

    /// The face as a crop box.
    pub fn bounds(self) -> Bounds {
        let edge = |value: i64| u32::try_from(value).unwrap_or(0);
        (
            edge(self.left),
            edge(self.top),
            edge(self.right),
            edge(self.bottom),
        )
    }
}

impl From<Bounds> for FaceBox {
    fn from((left, top, right, bottom): Bounds) -> Self {
        Self {
            left: left.into(),
            top: top.into(),
            right: right.into(),
            bottom: bottom.into(),
        }
    }
}

/// Python's `row_runs`: the runs `[begin, end)` of `colour` on row `y`, at least
/// `minimum` long, within `x_min..x_max` or the whole row.
pub fn row_runs(
    image: &RgbImage,
    y: i64,
    colour: [u8; 3],
    minimum: i64,
    range: Option<(i64, i64)>,
) -> Vec<(i64, i64)> {
    let (x_min, x_max) = range.unwrap_or((0, i64::from(image.width())));
    let mut beginning = None;
    let mut runs = Vec::new();
    for x in x_min..=x_max {
        if x < x_max && pixel(image, (x, y)) == Some(colour) {
            beginning.get_or_insert(x);
        } else if let Some(begin) = beginning.take()
            && x - begin >= minimum
        {
            runs.push((begin, x));
        }
    }
    runs
}

/// Python's `card_boxes`: the six framed faces of one row, from the first and last
/// rows in the top 52 % with exactly six frame runs of at least a twelfth of the
/// width, which must stand at least a fifth of the height apart.
pub fn card_boxes(image: &RgbImage) -> Option<Vec<FaceBox>> {
    let (width, height) = image.dimensions();
    framed_faces(
        0..round(f64::from(height) * 0.52),
        6,
        |y| row_runs(image, y, FRAME, i64::from(width) / 12, None),
        |tall| tall as f64 >= f64::from(height) / 5.0,
    )
}

/// One row of faces as Python's `card_boxes`, `secondary_offer_faces` and
/// `demotion_faces` read it: of `rows`, those where `runs` finds exactly `count`
/// runs, which need at least two; the first and last of them bound the faces when
/// `tall` accepts their distance. The faces are the first row's runs.
pub fn framed_faces(
    rows: Range<i64>,
    count: usize,
    runs: impl Fn(i64) -> Vec<(i64, i64)>,
    tall: impl Fn(i64) -> bool,
) -> Option<Vec<FaceBox>> {
    let borders: Vec<_> = rows
        .map(|y| (y, runs(y)))
        .filter(|(_, found)| found.len() == count)
        .collect();
    let [(top, runs), .., (bottom, _)] = borders.as_slice() else {
        return None;
    };
    if !tall(bottom - top) {
        return None;
    }
    Some(
        runs.iter()
            .map(|&(left, right)| FaceBox {
                left,
                top: *top,
                right,
                bottom: *bottom,
            })
            .collect(),
    )
}

/// Where a route reads a run beneath a face: the rows below the face, at
/// 1080 × 720, that it searches, and whether the run is help, as wide as the face
/// anywhere across the frame, or an action, at least half the face wide within its
/// columns.
#[derive(Clone, Copy, Debug)]
pub struct Band {
    rows: (f64, f64),
    help: bool,
}

impl Band {
    /// Python's `annotation(…, action=False)`: help, 27 to 56 pixels below the face.
    /// Its reading spans the client and overlaps [`ACTION`](Self::ACTION)'s top
    /// rows, so another face's open help or a focused action satisfies it. After
    /// an input, also require this face's own outline or focus (#143).
    pub const HELP: Self = Self {
        rows: (27.0, 56.0),
        help: true,
    };
    /// `annotation(…, action=True)`: the Sign action, 51 to 90 below the face.
    pub const ACTION: Self = Self {
        rows: (51.0, 90.0),
        help: false,
    };
    /// `native_signing.demotion_action`: Send to Minors, 12 to 51 below the face.
    pub const DEMOTION: Self = Self {
        rows: (12.0, 51.0),
        help: false,
    };
}

/// Python's `annotation` and `native_signing.demotion_action`: the point to rest on
/// in the first run of `colour` in `band` beneath `card`, 8 rows below the run at
/// 1080 × 720.
pub fn annotation(
    image: &RgbImage,
    card: FaceBox,
    scale: f64,
    colour: [u8; 3],
    band: Band,
) -> Option<(i64, i64)> {
    let (start, end) = band.rows;
    let width = card.right - card.left;
    let (range, minimum) = if band.help {
        (None, width)
    } else {
        (Some((card.left, card.right)), width / 2)
    };
    (card.bottom + round(start * scale)..card.bottom + round(end * scale)).find_map(|y| {
        let &(x1, x2) = row_runs(image, y, colour, minimum, range).first()?;
        Some(((x1 + x2) / 2, y + round(8.0 * scale)))
    })
}

/// Python's `card_boxes` as a frame check: six framed faces share one readable row.
pub const CARD_BOXES: &[Part] = &[("six framed faces", |image| card_boxes(image).is_some())];

/// The route's `rendered` closure: the view has finished rendering when its header
/// and footer show their final colours.
pub const RENDERED: &[Part] = &[
    ("header", |image| pixel(image, (10, 20)) == Some(HEADER)),
    ("footer", |image| {
        let (width, height) = image.dimensions();
        let footer = pixel(image, (i64::from(width) - 10, i64::from(height) - 10));
        // The footer shows the board or the header's colour.
        footer == Some(BOARD) || footer == Some(HEADER)
    }),
];

#[derive(clap::Args)]
pub struct Args {
    /// Path to the audited owner-local collection
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Use a specific built executable
    #[arg(long)]
    executable: Option<PathBuf>,
}

pub fn run(args: Args) -> Result<ExitCode> {
    let replay = Replay {
        launcher: LAUNCHER,
        prefix: "baseball-native-market.",
        label: "Press Box evidence in",
        executable: args.executable.as_deref(),
        assets: args.assets.as_deref(),
    };
    run::replay(replay, |run| {
        review_manager(run)?;
        for (width, height) in SIZES {
            let native = run.evidence.join(format!("{width}x{height}"));
            fs::create_dir(&native)?;
            let save = native.join("series.json");
            fs::copy(run.evidence.join("manager.json"), &save)?;
            review_window(run, &native, &save, (width, height))?;
        }
        Ok(())
    })?;
    println!("Verified Press Box inspection through the manager seat and both X11 client sizes.");
    Ok(ExitCode::SUCCESS)
}

/// Python's `[symbol["mark"] for symbol in inspection["symbols"]]`: the marks an
/// inspection discloses, failing where those subscripts did.
pub fn marks(inspection: &Value) -> Result<Vec<&Value>> {
    list(inspection, "/symbols")?
        .iter()
        .map(|symbol| at(symbol, "/mark"))
        .collect()
}

/// The Press Box row at rest, from a seat's observation: six reachable offers on
/// one baseline at their printed prices. An offer without a position fails, as
/// Python's `round(offer["position"][1])` did.
pub fn offer_row(initial: &Value) -> Result<()> {
    let mut offers: Vec<&Value> = controls(initial)
        .filter(|control| {
            control["component"]
                .as_str()
                .is_some_and(|component| component.starts_with("inspect-slot-"))
        })
        .collect();
    offers.sort_by_key(|offer| offer["component"].as_str());
    ensure!(
        offers.len() == 6 && offers.iter().all(|offer| offer["on_screen"] == true),
        "Each of the six offers must be reachable at rest"
    );
    let baselines = offers
        .iter()
        .map(|offer| {
            offer["position"][1].as_f64().map(round).with_context(|| {
                format!("Offer {} reports no position", plain(&offer["component"]))
            })
        })
        .collect::<Result<BTreeSet<_>>>()?;
    ensure!(
        baselines.len() == 1,
        "The six offers must stand on one baseline"
    );
    let prices: Vec<_> = offers
        .iter()
        .map(|offer| offer["label"].as_str().unwrap_or("").rsplit('$').next())
        .collect();
    ensure!(
        prices == ["7", "4", "6", "6", "4", "5"].map(Some),
        "The Press Box row must show each price before inspection"
    );
    Ok(())
}

fn review_manager(run: &Run) -> Result<()> {
    let save = run.evidence.join("manager.json");
    let fixture = buy_round::fixture();
    fs::copy(&fixture, &save).with_context(|| format!("Cannot copy {}", fixture.display()))?;
    let transcript = Transcript::create(&run.evidence.join("manager.jsonl"))?;
    let mut sf = run.open_seat_in(MODE, &transcript, &run.evidence, &save, "sf")?;
    sf.activate(Target::Choice("buy-first-sf"))?;
    let initial = sf.observe()?;
    let before = fs::read(&save)?;
    let revision = seat::revision(&initial)?;

    offer_row(&initial)?;

    let first = sf.key(revision, "Tab", None)?;
    ensure!(
        *at(&first, "/table/focus/component")? == "inspect-slot-1",
        "Tab must focus the first face"
    );
    let reading = &first["table"]["market_inspection"];
    ensure!(
        reading["name"] == "Bucky Cano" && reading["budget"] == "$1 short",
        "The unaffordable $7 offer must explain the shortfall against $6"
    );
    ensure!(marks(reading)? == ["A"], "Cano bears only the Average mark");
    ensure!(
        controls(&first).all(|control| !control["choice"]
            .as_str()
            .is_some_and(|choice| choice.starts_with("sign-"))),
        "An unaffordable offer must have no signing action"
    );

    let dismissed = sf.key(revision, "Escape", None)?;
    ensure!(
        at(&dismissed, "/table/market_inspection")?.is_null()
            && *at(&dismissed, "/table/focus/component")? == "inspect-slot-1",
        "Escape must keep focus while closing help on the same face"
    );
    ensure!(
        at(&sf.observe()?, "/table/market_inspection")?.is_null(),
        "The same focused target reopened without a change"
    );
    let second = sf.key(revision, "Tab", None)?;
    ensure!(
        *at(&second, "/table/focus/component")? == "inspect-slot-2",
        "The next face should open again after Escape"
    );
    let help_shown = sf.key(revision, "Tab", None)?;
    ensure!(
        *at(&help_shown, "/table/focus/component")? == "offer-help-2",
        "The disclosure must be reachable from the face"
    );
    let sign_shown = sf.key(revision, "Tab", None)?;
    ensure!(
        text(&sign_shown, "/table/focus/choice")?.starts_with("sign-2-"),
        "Tab must continue from the disclosure to the explicit Sign action"
    );
    let back = sf.key(revision, "Shift+Tab", None)?;
    ensure!(
        *at(&back, "/table/focus/component")? == "offer-help-2",
        "Reverse Tab must return from Sign to the same disclosure"
    );

    sf.point(revision, "inspect-slot-5")?;
    let foxx = sf.observe()?;
    let inspection = &foxx["table"]["market_inspection"];
    ensure!(
        marks(inspection)? == ["S", "PH"],
        "Foxx bears Slow and PH marks"
    );
    let (runner, pinch) = (
        text(inspection, "/symbols/0/meaning")?,
        text(inspection, "/symbols/1/meaning")?,
    );
    ensure!(
        runner.contains("already on base")
            && ["hand", "On Deck", "unseen", "Lineup"]
                .iter()
                .all(|words| pinch.contains(words)),
        "Help must explain the actual runner and pinch-hitting rules"
    );
    ensure!(
        inspection["budget"] == "$6 − $4 = $2 left",
        "Foxx must show the exact balance arithmetic"
    );
    ensure!(
        foxx["revision"] == revision
            && foxx["observation"] == initial["observation"]
            && fs::read(&save)? == before,
        "Pointer reading and keyboard travel must preserve the observation, revision and save"
    );
    sf.quit()
}

fn review_window(run: &Run, evidence: &Path, save: &Path, size: (u32, u32)) -> Result<()> {
    let (width, height) = size;
    let scale = scale(size);
    let desktop = run.launch(save, &evidence.join("desktop.log"), "sf")?;
    desktop.resize_to(
        size,
        Some((0, 0)),
        &format!("an actual {width} × {height} X11 client"),
    )?;
    let frame = || desktop.frame(size);
    let corner = (i64::from(width) - 5, i64::from(height) - 5);
    let wait = |seconds: f64| pause(Duration::from_secs_f64(seconds));
    desktop.move_pointer(corner)?;

    // Wait for this view to render, then measure the two edges of its six complete faces.
    let rest = wait_checked("the market to finish rendering", TIMEOUT, || {
        let image = frame()?;
        Ok(match first_failure(RENDERED, &image) {
            Some(part) => Err(part),
            None => Ok(image),
        })
    })?;
    rest.save(evidence.join("at-rest.png"))?;
    let boxes = card_boxes(&rest).context("Six framed faces must share one readable row")?;
    let before = fs::read(save)?;

    // Each reading of one frame, for the waits after an input to try first on the
    // frame grabbed before it.
    let outlined =
        |image: &RgbImage, card: FaceBox, colour| pixel(image, card.top_center()) == Some(colour);
    let help_in = |image: &RgbImage, card| annotation(image, card, scale, PAPER, Band::HELP);
    let sign_in = |image: &RgbImage, card| annotation(image, card, scale, GOLD, Band::ACTION);
    // As in Python, each other reading grabs its own frame.
    let help_at = |card| -> Result<_> { Ok(help_in(&frame()?, card)) };
    let sign_at = |card| -> Result<_> { Ok(sign_in(&frame()?, card)) };

    // Each face leads down across a non-committing gap to its own help and action.
    for (index, &card) in boxes.iter().enumerate() {
        let offer = index + 1;
        let center = card.center_x();
        let unhovered = frame()?;
        desktop.move_pointer(card.center())?;
        let description = format!("the help beside offer {offer}");
        let help_point = checked_after(&description, &unhovered, TIMEOUT, frame, |image| {
            if !outlined(image, card, GOLD) {
                return Err("hover outline");
            }
            help_in(image, card).ok_or("help")
        })?;
        ensure!(
            !(card.left..=card.right).contains(&help_point.0),
            "Help covered its source face or action"
        );
        let gap = (center, card.bottom + round(18.0 * scale));
        desktop.move_pointer(gap)?;
        wait(0.4)?;
        ensure!(
            help_at(card)?.is_some(),
            "Help closed in the gap beneath offer {offer}"
        );
        desktop.click(gap, 1)?;
        ensure!(
            help_at(card)?.is_some() && fs::read(save)? == before,
            "The connecting gap committed or closed offer {offer}"
        );
        desktop.move_pointer((center, help_point.1))?;
        wait(0.35)?;
        desktop.move_pointer(help_point)?;
        wait(0.4)?;
        ensure!(
            help_at(card)?.is_some(),
            "Offer {offer} closed on travel into its help"
        );
        let action = sign_at(card)?;
        ensure!(
            action.is_some() == (index != 0),
            "Only the unaffordable $7 offer must lack a Sign control"
        );
        if let Some(action) = action {
            desktop.move_pointer((center, help_point.1))?;
            wait(0.35)?;
            desktop.move_pointer(action)?;
            wait(0.4)?;
            ensure!(
                help_at(card)?.is_some() && sign_at(card)?.is_some(),
                "The Sign control lost its visible reading"
            );
        }
        frame()?.save(evidence.join(format!("offer-{offer}.png")))?;
        if index == 0 {
            desktop.key(&["Escape"])?;
            wait(0.55)?;
            ensure!(
                help_at(card)?.is_none(),
                "Escape reopened the aid under the stationary pointer"
            );
        }
    }

    desktop.move_pointer(corner)?;
    wait(0.35)?;
    let (first, second) = (boxes[0], boxes[1]);
    let focused_with_help = |image: &RgbImage, card| {
        if !outlined(image, card, FOCUS) {
            return Err("focus outline");
        }
        help_in(image, card).map(drop).ok_or("help")
    };
    // Send `keys`, then wait for `probe` on a frame it did not already hold on.
    let after_keys = |keys: &[&str],
                      description: &str,
                      probe: &dyn Fn(&RgbImage) -> Result<(), &'static str>|
     -> Result<()> {
        let before = frame()?;
        desktop.key(keys)?;
        checked_after(description, &before, TIMEOUT, frame, probe)
    };
    let focused_band = |card, band| {
        move |image: &RgbImage| {
            annotation(image, card, scale, FOCUS, band)
                .map(drop)
                .ok_or("focus")
        }
    };
    after_keys(&["Tab"], "Tab focus on the left-edge offer", &|image| {
        focused_with_help(image, first)
    })?;
    after_keys(
        &["Tab", "Tab"],
        "Tab travel to the second offer",
        &|image| focused_with_help(image, second),
    )?;
    after_keys(
        &["Tab", "Tab"],
        "Tab focus on the actual Sign action",
        &focused_band(second, Band::ACTION),
    )?;
    // The help band overlaps the action's top rows and spans the client, so the
    // focused Sign action alone satisfies it: focus must also have left the action
    // (#143).
    after_keys(
        &["shift+Tab"],
        "reverse Tab focus on the same offer's help",
        &|image| {
            if focused_band(second, Band::ACTION)(image).is_ok() {
                return Err("action unfocused");
            }
            focused_band(second, Band::HELP)(image)
        },
    )?;
    after_keys(
        &["Escape"],
        "Escape returning to the source face",
        &|image| {
            if !outlined(image, second, FOCUS) {
                return Err("focus outline");
            }
            match help_in(image, second) {
                Some(_) => Err("help closed"),
                None => Ok(()),
            }
        },
    )?;
    wait(0.45)?;
    ensure!(
        help_at(second)?.is_none(),
        "Escape reopened the help while the source face held focus"
    );
    ensure!(
        fs::read(save)? == before,
        "Native inspection or keyboard travel changed the save"
    );

    let foxx = boxes[4];
    let unhovered = frame()?;
    desktop.move_pointer(foxx.center())?;
    let action = found_after(
        "Foxx's explicit Sign action",
        &unhovered,
        TIMEOUT,
        frame,
        |image| sign_in(image, foxx),
    )?;
    desktop.click(action, 1)?;
    wait_for("the explicit Foxx purchase", TIMEOUT, || {
        Ok((fs::read(save)? != before).then_some(()))
    })?;
    let committed = fs::read(save)?;
    desktop.click(action, 1)?;
    ensure!(
        fs::read(save)? == committed,
        "A stationary pointer could sign the replacement"
    );
    ensure!(
        buy_round::position(save)?["balances"] == json!([2, 7]),
        "Foxx should leave SF with $2"
    );
    frame()?.save(evidence.join("foxx-signed.png"))?;
    desktop.close()
}
