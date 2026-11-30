//! `scripts/native-buy-round --market`: read the Press Box's six offers through the
//! manager seat and the ordinary X11 window at 1080 × 720 and 3840 × 2160.
//!
//! Ported from `scripts/native_market.py`, which defines what is checked: six stable
//! offers at their printed prices, help beside each face across a non-committing gap,
//! pointer and keyboard travel between a face, its help and its Sign action, the
//! unaffordable $7 offer without one, and one explicit purchase. The colours and the
//! bands searched beneath a face are that route's; nothing comes from the game's layout.
use crate::{
    buy_round::{self, FIXTURE, MODE, TITLE},
    checks::{Bounds, GOLD, Part, first_failure, pixel, round},
    desktop::{self, Desktop, Launch},
    seat::{self, ManagerSeat, Target, Transcript, controls},
    source::{Executable, evidence_directory},
    wait::{TIMEOUT, wait_checked, wait_for},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use unfolded_dev_tools::{digest, process::pause};
use unfolded_seat_protocol::{Request, Status};

const LAUNCHER: &str = "scripts/native-buy-round --market";
pub const SIZES: [(u32, u32); 2] = [(1080, 720), (3840, 2160)];

// These colours identify visible chrome on the ordinary window. Card content, help
// and actions are found in the captured client rather than from seat pixels.
pub const FRAME: [u8; 3] = [81, 107, 101];
pub const FOCUS: [u8; 3] = [255, 242, 205];
pub const PAPER: [u8; 3] = [248, 238, 217];
const HEADER: [u8; 3] = [26, 41, 33];
const FOOTER: [u8; 3] = [21, 40, 47];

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

    /// The face as a client box, as Pillow's `crop` takes it. A face measured in a
    /// frame lies within it.
    pub fn bounds(self) -> Result<Bounds> {
        let axis = |value: i64| u32::try_from(value).context("A face lies outside the frame");
        Ok((
            axis(self.left)?,
            axis(self.top)?,
            axis(self.right)?,
            axis(self.bottom)?,
        ))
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
    let baselines: Vec<_> = (0..round(f64::from(height) * 0.52))
        .map(|y| (y, row_runs(image, y, FRAME, i64::from(width) / 12, None)))
        .filter(|(_, runs)| runs.len() == 6)
        .collect();
    let ((top, runs), (bottom, _)) = (baselines.first()?, baselines.last()?);
    if baselines.len() < 2 || ((bottom - top) as f64) < f64::from(height) / 5.0 {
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

/// Python's `annotation`: the point to rest on in the first run of `colour` beneath
/// `card`. Help is a run as wide as the face, anywhere across the frame, 27 to 56
/// pixels below it at 1080 × 720; an action is a run at least half the face wide,
/// within its columns, 51 to 90 below it.
pub fn annotation(
    image: &RgbImage,
    card: FaceBox,
    scale: f64,
    colour: [u8; 3],
    action: bool,
) -> Option<(i64, i64)> {
    let (start, end) = if action { (51.0, 90.0) } else { (27.0, 56.0) };
    let width = card.right - card.left;
    let (range, minimum) = if action {
        (Some((card.left, card.right)), width / 2)
    } else {
        (None, width)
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
        footer == Some(FOOTER) || footer == Some(HEADER)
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
    desktop::check_display(LAUNCHER, SIZES[1])?;
    let evidence = evidence_directory("baseball-native-market.")?;
    println!("Press Box evidence in {}", evidence.display());
    let executable = Executable::select(args.executable.as_deref(), None)?;
    executable.record(&evidence)?;
    let built = digest(&executable.path)?;
    let assets = args.assets.as_deref();
    review_manager(&executable.path, assets, &evidence)?;
    for (width, height) in SIZES {
        let native = evidence.join(format!("{width}x{height}"));
        fs::create_dir(&native)?;
        let save = native.join("series.json");
        fs::copy(evidence.join("manager.json"), &save)?;
        review_window(&executable.path, assets, &native, &save, (width, height))?;
    }
    ensure!(
        digest(&executable.path)? == built,
        "The executable changed during the replay"
    );
    fs::write(
        evidence.join("inputs.sha256"),
        format!(
            "{built}  {}\n{}  {FIXTURE}\n",
            executable.path.display(),
            digest(&buy_round::fixture())?
        ),
    )?;
    println!("Verified Press Box inspection through the manager seat and both X11 client sizes.");
    Ok(ExitCode::SUCCESS)
}

fn text<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

fn marks(inspection: &Value) -> Vec<&str> {
    inspection["symbols"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|symbol| symbol["mark"].as_str().unwrap_or(""))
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
            offer["position"][1]
                .as_f64()
                .map(round)
                .with_context(|| format!("Offer {} reports no position", text(offer, "/component")))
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

fn review_manager(executable: &Path, assets: Option<&Path>, evidence: &Path) -> Result<()> {
    let save = evidence.join("manager.json");
    let fixture = buy_round::fixture();
    fs::copy(&fixture, &save).with_context(|| format!("Cannot copy {}", fixture.display()))?;
    let transcript = Transcript::create(&evidence.join("manager.jsonl"))?;
    let command = seat::command(executable, &save, "sf", MODE, assets);
    let mut sf = ManagerSeat::open(command, "sf", &evidence.join("sf-agent.log"), &transcript)?;
    sf.activate(Target::Choice("buy-first-sf"))?;
    let initial = sf.observe()?;
    let before = fs::read(&save)?;
    let revision = seat::revision(&initial)?;
    let key = |sf: &mut ManagerSeat, key: &str| {
        sf.request(
            &Request::Key {
                key: key.to_owned(),
                revision,
                focused: None,
            },
            Status::Pressed,
        )
    };

    offer_row(&initial)?;

    let first = key(&mut sf, "Tab")?;
    ensure!(
        text(&first, "/table/focus/component") == "inspect-slot-1",
        "Tab must focus the first face"
    );
    let reading = &first["table"]["market_inspection"];
    ensure!(
        reading["name"] == "Bucky Cano" && reading["budget"] == "$1 short",
        "The unaffordable $7 offer must explain the shortfall against $6"
    );
    ensure!(marks(reading) == ["A"], "Cano bears only the Average mark");
    ensure!(
        controls(&first).all(|control| !control["choice"]
            .as_str()
            .is_some_and(|choice| choice.starts_with("sign-"))),
        "An unaffordable offer must have no signing action"
    );

    let dismissed = key(&mut sf, "Escape")?;
    ensure!(
        dismissed["table"]["market_inspection"].is_null()
            && text(&dismissed, "/table/focus/component") == "inspect-slot-1",
        "Escape must keep focus while closing help on the same face"
    );
    ensure!(
        sf.observe()?["table"]["market_inspection"].is_null(),
        "The same focused target reopened without a change"
    );
    let second = key(&mut sf, "Tab")?;
    ensure!(
        text(&second, "/table/focus/component") == "inspect-slot-2",
        "The next face should open again after Escape"
    );
    let help_shown = key(&mut sf, "Tab")?;
    ensure!(
        text(&help_shown, "/table/focus/component") == "offer-help-2",
        "The disclosure must be reachable from the face"
    );
    let sign_shown = key(&mut sf, "Tab")?;
    ensure!(
        text(&sign_shown, "/table/focus/choice").starts_with("sign-2-"),
        "Tab must continue from the disclosure to the explicit Sign action"
    );
    let back = key(&mut sf, "Shift+Tab")?;
    ensure!(
        text(&back, "/table/focus/component") == "offer-help-2",
        "Reverse Tab must return from Sign to the same disclosure"
    );

    sf.request(
        &Request::Point {
            revision,
            component: Some("inspect-slot-5".to_owned()),
            choice: None,
        },
        Status::Pointed,
    )?;
    let foxx = sf.observe()?;
    let inspection = &foxx["table"]["market_inspection"];
    ensure!(
        marks(inspection) == ["S", "PH"],
        "Foxx bears Slow and PH marks"
    );
    let (runner, pinch) = (
        text(inspection, "/symbols/0/meaning"),
        text(inspection, "/symbols/1/meaning"),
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

fn review_window(
    executable: &Path,
    assets: Option<&Path>,
    evidence: &Path,
    save: &Path,
    size: (u32, u32),
) -> Result<()> {
    let (width, height) = size;
    let scale = crate::checks::scale(size);
    let desktop = Desktop::launch(
        Launch::new(executable, save, &evidence.join("desktop.log"), TITLE)
            .mode(MODE)
            .seat("sf")
            .assets(assets)
            .origin((0, 0)),
    )?;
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

    // As in Python, each reading grabs its own frame.
    let outline = |card: FaceBox, colour| -> Result<bool> {
        Ok(pixel(&frame()?, card.top_center()) == Some(colour))
    };
    let help_at = |card| -> Result<_> { Ok(annotation(&frame()?, card, scale, PAPER, false)) };
    let sign_at = |card| -> Result<_> { Ok(annotation(&frame()?, card, scale, GOLD, true)) };

    // Each face leads down across a non-committing gap to its own help and action.
    for (index, &card) in boxes.iter().enumerate() {
        let offer = index + 1;
        let center = card.center_x();
        desktop.move_pointer(card.center())?;
        let help_point = wait_checked(&format!("the help beside offer {offer}"), TIMEOUT, || {
            if !outline(card, GOLD)? {
                return Ok(Err("hover outline"));
            }
            Ok(help_at(card)?.ok_or("help"))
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
    desktop.key(&["Tab"])?;
    let (first, second) = (boxes[0], boxes[1]);
    let focus_on = |card| outline(card, FOCUS);
    let focused_with_help = |card| -> Result<Result<(), &'static str>> {
        if !focus_on(card)? {
            return Ok(Err("focus outline"));
        }
        Ok(help_at(card)?.map(drop).ok_or("help"))
    };
    wait_checked("Tab focus on the left-edge offer", TIMEOUT, || {
        focused_with_help(first)
    })?;
    desktop.key(&["Tab", "Tab"])?;
    wait_checked("Tab travel to the second offer", TIMEOUT, || {
        focused_with_help(second)
    })?;
    desktop.key(&["Tab", "Tab"])?;
    wait_for("Tab focus on the actual Sign action", TIMEOUT, || {
        Ok(annotation(&frame()?, second, scale, FOCUS, true))
    })?;
    desktop.key(&["shift+Tab"])?;
    wait_for(
        "reverse Tab focus on the same offer's help",
        TIMEOUT,
        || Ok(annotation(&frame()?, second, scale, FOCUS, false)),
    )?;
    desktop.key(&["Escape"])?;
    wait_checked("Escape returning to the source face", TIMEOUT, || {
        if !focus_on(second)? {
            return Ok(Err("focus outline"));
        }
        Ok(match help_at(second)? {
            Some(_) => Err("help closed"),
            None => Ok(()),
        })
    })?;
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
    desktop.move_pointer(foxx.center())?;
    let action = wait_for("Foxx's explicit Sign action", TIMEOUT, || sign_at(foxx))?;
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
