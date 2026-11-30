//! `scripts/native-buy-round --signing`: signing, demotion and the buying handoff
//! through both manager interfaces, the seats and the ordinary X11 window at
//! 1080 × 720 and 3840 × 2160.
//!
//! Ported from `scripts/native_signing.py`, which defines what is checked: Foxx's
//! signing and Maris's refill, the exact demotion by pointer and keyboard, the
//! refusals of a waiting seat, an ineligible card, a repeated demotion and a stale
//! signing, the round history, recovery of a pending demotion with its Scorecard
//! help, the face-down piles and the $2 expiry. The colours, bands, pile midpoints
//! and thresholds are that route's; nothing comes from the game's layout.
use crate::{
    buy_round::{self, FIXTURE, MODE, TITLE, position},
    checks::{GOLD, Part, round},
    desktop::{self, Desktop, Launch},
    market::{FOCUS, FRAME, FaceBox, PAPER, SIZES, annotation, card_boxes, row_runs},
    seat::{self, ManagerSeat, Target, Transcript, truthy},
    source::{Executable, evidence_directory},
    wait::{TIMEOUT, wait_checked, wait_for},
};
use anyhow::{Context, Result, bail, ensure};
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

const LAUNCHER: &str = "scripts/native-buy-round --signing";

/// The paper of the Finish buying and Round history buttons.
pub const FINISH: [u8; 3] = [235, 214, 176];
/// The second Scorecard row of a demotion's help; the first is [`PAPER`].
const SCORECARD: [u8; 3] = [237, 220, 186];

/// `min(width / 1080, height / 720)`: the route's scale for a client size.
fn scale_of((width, height): (u32, u32)) -> f64 {
    f64::min(f64::from(width) / 1080.0, f64::from(height) / 720.0)
}

/// Python's `secondary_offer_faces`: the six replenished faces of the market below
/// the demotion row, from the first and last rows between 53 % and 83 % of the
/// height with exactly six frame runs of at least a nineteenth of the width, which
/// must stand more than an eighth of the height apart.
pub fn secondary_offer_faces(image: &RgbImage) -> Option<Vec<FaceBox>> {
    let (width, height) = image.dimensions();
    let rows = round(f64::from(height) * 0.53)..round(f64::from(height) * 0.83);
    let borders: Vec<_> = rows
        .map(|y| (y, row_runs(image, y, FRAME, i64::from(width) / 19, None)))
        .filter(|(_, runs)| runs.len() == 6)
        .collect();
    if borders.len() < 2 {
        return None;
    }
    let ((top, runs), (bottom, _)) = (borders.first()?, borders.last()?);
    if ((bottom - top) as f64) <= f64::from(height) / 8.0 {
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

/// Python's `secondary_offers`: the replenished market is visible.
pub fn secondary_offers(image: &RgbImage) -> bool {
    secondary_offer_faces(image).is_some()
}

/// Python's `demotion_action`: where to press the first run of `colour`, at least
/// half the face wide and within its columns, 12 to 51 pixels below it at 1080 × 720.
pub fn demotion_action(
    image: &RgbImage,
    face: FaceBox,
    scale: f64,
    colour: [u8; 3],
) -> Option<(i64, i64)> {
    let minimum = (face.right - face.left) / 2;
    (face.bottom + round(12.0 * scale)..face.bottom + round(51.0 * scale)).find_map(|y| {
        let &(start, end) =
            row_runs(image, y, colour, minimum, Some((face.left, face.right))).first()?;
        Some(((start + end) / 2, y + round(8.0 * scale)))
    })
}

/// Python's `finish_buttons`: where to press each button on the Finish buying row,
/// Finish buying first and Round history second.
pub fn finish_buttons(image: &RgbImage, scale: f64) -> Vec<(i64, i64)> {
    row_runs(
        image,
        round(76.0 * scale),
        FINISH,
        round(40.0 * scale),
        None,
    )
    .into_iter()
    .map(|(left, right)| ((left + right) / 2, round(88.0 * scale)))
    .collect()
}

/// `review_window`'s `pending_faces` and `review_recovery_and_pass`'s ready check:
/// the replenished market and the six demotion faces above it.
pub const PENDING_DEMOTION: &[Part] = &[
    ("secondary offers", secondary_offers),
    ("six framed faces", |image| card_boxes(image).is_some()),
];

/// The replenished market alone, Python's `secondary_offers`.
pub const SECONDARY_OFFERS: &[Part] = &[("secondary offers", secondary_offers)];

/// The demotion board's two buttons, Finish buying and Round history.
pub const FINISH_BUTTONS: &[Part] = &[("two finish buttons", |image| {
    finish_buttons(image, scale_of(image.dimensions())).len() == 2
})];

/// Whether any pixel of `region` differs between two frames, Python's
/// `ImageChops.difference(a.crop(region), b.crop(region)).getbbox() is not None`.
pub fn changed(
    a: &RgbImage,
    b: &RgbImage,
    (left, top, right, bottom): (i64, i64, i64, i64),
) -> bool {
    crop(a, (left, top, right, bottom)) != crop(b, (left, top, right, bottom))
}

/// Pillow's `image.crop(box)`, black outside the frame.
fn crop(image: &RgbImage, (left, top, right, bottom): (i64, i64, i64, i64)) -> RgbImage {
    let width = u32::try_from(right - left).unwrap_or(0);
    let height = u32::try_from(bottom - top).unwrap_or(0);
    RgbImage::from_fn(width, height, |x, y| {
        image::Rgb(
            crate::checks::pixel(image, (left + i64::from(x), top + i64::from(y)))
                .unwrap_or([0, 0, 0]),
        )
    })
}

const PRECISION_BITS: u32 = 32 - 8 - 2;

/// Pillow's bilinear weights for resampling `input` pixels to `output`: for each
/// output pixel, its first input pixel and the fixed-point weights from there.
fn coefficients(input: u32, output: u32) -> Vec<(usize, Vec<i64>)> {
    let scale = f64::from(input) / f64::from(output);
    let filterscale = scale.max(1.0);
    let support = filterscale;
    (0..output)
        .map(|out| {
            let center = (f64::from(out) + 0.5) * scale;
            let first = ((center - support + 0.5) as i64).max(0);
            let count = ((center + support + 0.5) as i64).min(i64::from(input)) - first;
            let weights: Vec<f64> = (0..count)
                .map(|x| {
                    let distance = ((x + first) as f64 - center + 0.5) / filterscale;
                    let distance = distance.abs();
                    if distance < 1.0 { 1.0 - distance } else { 0.0 }
                })
                .collect();
            let total = weights.iter().fold(0.0, |sum, weight| sum + weight);
            let fixed = weights
                .iter()
                .map(|&weight| {
                    let weight = if total != 0.0 { weight / total } else { weight };
                    let scaled = weight * f64::from(1u32 << PRECISION_BITS);
                    if weight < 0.0 {
                        (scaled - 0.5) as i64
                    } else {
                        (scaled + 0.5) as i64
                    }
                })
                .collect();
            (first as usize, fixed)
        })
        .collect()
}

fn clip8(sum: i64) -> u8 {
    if sum >= 1 << PRECISION_BITS << 8 {
        255
    } else if sum <= 0 {
        0
    } else {
        (sum >> PRECISION_BITS) as u8
    }
}

/// Pillow's `image.crop(box).resize(size, Image.Resampling.BILINEAR)` for an RGB
/// frame: a horizontal then a vertical pass of fixed-point bilinear weights, each
/// pass skipped when it keeps its size.
pub fn resize_bilinear(
    image: &RgbImage,
    region: (i64, i64, i64, i64),
    (width, height): (u32, u32),
) -> RgbImage {
    let mut source = crop(image, region);
    if source.width() != width {
        let weights = coefficients(source.width(), width);
        source = RgbImage::from_fn(width, source.height(), |x, y| {
            let (first, ref fixed) = weights[x as usize];
            image::Rgb(std::array::from_fn(|band| {
                let sum =
                    fixed
                        .iter()
                        .enumerate()
                        .fold(1 << (PRECISION_BITS - 1), |sum, (i, k)| {
                            sum + i64::from(source.get_pixel((first + i) as u32, y).0[band]) * k
                        });
                clip8(sum)
            }))
        });
    }
    if source.height() != height {
        let weights = coefficients(source.height(), height);
        source = RgbImage::from_fn(source.width(), height, |x, y| {
            let (first, ref fixed) = weights[y as usize];
            image::Rgb(std::array::from_fn(|band| {
                let sum =
                    fixed
                        .iter()
                        .enumerate()
                        .fold(1 << (PRECISION_BITS - 1), |sum, (i, k)| {
                            sum + i64::from(source.get_pixel(x, (first + i) as u32).0[band]) * k
                        });
                clip8(sum)
            }))
        });
    }
    source
}

/// Python's `sum` of floats, which compensates its rounding (Neumaier) since 3.12.
fn python_sum(values: &[f64]) -> f64 {
    let (mut total, mut compensation) = (0.0_f64, 0.0_f64);
    for &value in values {
        let next = total + value;
        compensation += if total.abs() >= value.abs() {
            (total - next) + value
        } else {
            (value - next) + total
        };
        total = next;
    }
    if compensation != 0.0 && compensation.is_finite() {
        total += compensation;
    }
    total
}

/// `check_face_down`'s readings: the mean difference, over the three bands, between
/// the Free Agent Deck's back and the Lineup and then the Minor Leagues pile, each
/// cropped about Python's hard-coded midpoints and resized to 23 × 31.
pub fn face_down_differences(image: &RgbImage, size: (u32, u32), seat: &str) -> Result<[f64; 2]> {
    let boxes = card_boxes(image)
        .context("Six offers must return to the complete Buy Row after demotion")?;
    let depth = scale_of(size);
    let (lineup, minors) = match (size, seat) {
        ((1080, 720), "sf") => (91.0, 460.0),
        ((1080, 720), "ny") => (615.0, 984.0),
        ((3840, 2160), "sf") => (309.0, 1644.0),
        ((3840, 2160), "ny") => (2181.0, 3516.0),
        _ => bail!("No face-down pile midpoints for {seat} at {size:?}"),
    };
    let center_pattern = |x: f64, y: f64, half_width: f64, half_height: f64| {
        let region = (
            round(x - half_width * depth),
            round(y - half_height * depth),
            round(x + half_width * depth),
            round(y + half_height * depth),
        );
        resize_bilinear(image, region, (23, 31))
    };
    let bottom = boxes[0].bottom as f64;
    let deck = center_pattern(64.5 * depth, bottom - 69.0 * depth, 25.0, 35.0);
    let difference = |x: f64| {
        let pile = center_pattern(x, bottom + 185.0 * depth, 26.0, 36.5);
        let mut sums = [0u64; 3];
        for (a, b) in deck.pixels().zip(pile.pixels()) {
            for band in 0..3 {
                sums[band] += u64::from(a.0[band].abs_diff(b.0[band]));
            }
        }
        let count = f64::from(deck.width() * deck.height());
        python_sum(&sums.map(|sum| sum as f64 / count)) / 3.0
    };
    Ok([difference(lineup), difference(minors)])
}

/// Python's `check_face_down`: both piles show the visible back of the Free Agent
/// Deck, a mean difference under 28.
pub fn check_face_down(image: &RgbImage, size: (u32, u32), seat: &str) -> Result<()> {
    let differences = face_down_differences(image, size, seat)?;
    for (difference, label) in differences.into_iter().zip(["Lineup", "Minor Leagues"]) {
        ensure!(
            difference < 28.0,
            "{seat} {label} must use the visible back of the Free Agent Deck"
        );
    }
    Ok(())
}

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
    let evidence = evidence_directory("baseball-native-signing.")?;
    println!("Signing evidence in {}", evidence.display());
    let executable = Executable::select(args.executable.as_deref(), None)?;
    executable.record(&evidence)?;
    let built = digest(&executable.path)?;
    let assets = args.assets.as_deref();
    let route = Route {
        executable: &executable.path,
        assets,
    };
    route.review_managers(&evidence)?;
    for size in SIZES {
        let (width, height) = size;
        let directory = evidence.join(format!("{width}x{height}"));
        fs::create_dir(&directory)?;
        let save = directory.join("series.json");
        fs::copy(buy_round::fixture(), &save)?;
        let transcript = Transcript::create(&directory.join("order.jsonl"))?;
        let mut sf = route.seat("sf", &save, &directory, &transcript)?;
        sf.activate(Target::Choice("buy-first-sf"))?;
        sf.quit()?;
        for seat in ["sf", "ny"] {
            let keyboard = (seat == "sf") == (size == SIZES[1]);
            let (signed, _) =
                route.review_window(&directory, size, seat, &save, keyboard, keyboard)?;
            route.review_recovery_and_pass(&directory, &save, size, seat, &signed)?;
        }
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
    println!(
        "Signing, exact demotion, transfer and recovery checks passed through both interfaces."
    );
    Ok(ExitCode::SUCCESS)
}

/// `value` at `pointer`, failing when it is missing, as Python's `KeyError` and
/// `IndexError` did.
fn at<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
    value
        .pointer(pointer)
        .with_context(|| format!("The seat or save reported no {pointer}"))
}

fn list<'a>(value: &'a Value, pointer: &str) -> Result<&'a Vec<Value>> {
    at(value, pointer)?
        .as_array()
        .with_context(|| format!("The seat or save reported no list at {pointer}"))
}

/// The last item of the list at `pointer`, Python's `[-1]`.
fn last<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
    list(value, pointer)?
        .last()
        .with_context(|| format!("The seat or save reported an empty {pointer}"))
}

fn number(value: &Value, pointer: &str) -> Result<f64> {
    at(value, pointer)?
        .as_f64()
        .with_context(|| format!("The seat or save reported no number at {pointer}"))
}

/// Python's `control(reply, component=…, choice=…)`: the first control with exactly
/// that component and choice, a missing one being `None`.
fn control<'a>(
    reply: &'a Value,
    component: Option<&str>,
    choice: Option<&str>,
) -> Result<Option<&'a Value>> {
    for item in list(reply, "/table/controls")? {
        if *at(item, "/component")? == json!(component) && *at(item, "/choice")? == json!(choice) {
            return Ok(Some(item));
        }
    }
    Ok(None)
}

/// A control that must be there, as Python's subscript of `control(…)` required.
fn found<'a>(control: Option<&'a Value>, name: &str) -> Result<&'a Value> {
    control.with_context(|| format!("The seat listed no control {name}"))
}

fn on_screen(control: Option<&Value>) -> bool {
    control.is_some_and(|control| truthy(&control["on_screen"]))
}

fn key(seat: &mut ManagerSeat, revision: u64, key: &str, focused: Option<&str>) -> Result<Value> {
    seat.request(
        &Request::Key {
            key: key.to_owned(),
            revision,
            focused: focused.map(str::to_owned),
        },
        Status::Pressed,
    )
}

/// Python's `refuse`: activating `choice` at `revision` must be refused with a reply
/// that contains `message`.
fn refuse(seat: &mut ManagerSeat, revision: u64, choice: &str, message: &str) -> Result<()> {
    match seat.press(revision, Target::Choice(choice)) {
        Ok(_) => bail!("The manager incorrectly activated {choice}."),
        Err(error) => {
            let text = format!("{error:#}");
            ensure!(text.contains(message), "{text}");
            Ok(())
        }
    }
}

fn expected_demote(card: &Value) -> Result<String> {
    let identity = at(card, "/identity")?
        .as_str()
        .context("A card reported no identity")?;
    let instance = at(card, "/instance")?
        .as_u64()
        .context("A card reported no instance")?;
    Ok(format!("demote-{identity}-{instance}"))
}

fn inspect(card: &Value) -> Result<String> {
    let identity = at(card, "/identity")?
        .as_str()
        .context("A card reported no identity")?;
    Ok(format!("inspect-{identity}"))
}

/// Python's `choose_demotion`: read the chosen In Play face, send exactly that
/// player to the Minor Leagues by the seat's pointer or keyboard, and check the
/// committed position; with `reject_repeated`, refuse the same demotion again.
fn choose_demotion(
    seat: &mut ManagerSeat,
    name: &str,
    save: &Path,
    card: &Value,
    keyboard: bool,
    reject_repeated: bool,
) -> Result<Value> {
    let before = seat.observe()?;
    let captured = fs::read(save)?;
    seat.activate(Target::Component(&inspect(card)?))?;
    let reading = seat.observe()?;
    ensure!(
        reading["revision"] == before["revision"]
            && fs::read(save)? == captured
            && *at(&reading, "/table/market_inspection/zone")? == "In Play",
        "Reading a public In Play face must preserve the pending decision"
    );
    let revision = seat::revision(&reading)?;
    let choice = expected_demote(card)?;
    let action = control(&reading, None, Some(&choice))?;
    ensure!(
        on_screen(action)
            && action.is_some_and(|action| {
                action["label"]
                    .as_str()
                    .is_some_and(|label| label.starts_with("Send "))
            }),
        "Only the chosen player's nearby Send to Minors should be actionable"
    );
    let committed = if keyboard {
        let help_focus = key(seat, revision, "Tab", None)?;
        ensure!(
            at(&help_focus, "/table/focus/component")?
                .as_str()
                .is_some_and(|component| component.starts_with("in-play-help-")),
            "Tab must move through the In Play explanation"
        );
        let action_focus = key(seat, revision, "Tab", None)?;
        ensure!(
            *at(&action_focus, "/table/focus/choice")? == choice.as_str(),
            "Tab must move from the explanation to the matching demotion"
        );
        key(seat, revision, "Enter", Some(&choice))?
    } else {
        seat.press(revision, Target::Choice(&choice))?
    };
    ensure!(
        truthy(at(&committed, "/table/cards_in_motion")?) && !truthy(at(&committed, "/settled")?),
        "A committed demotion must have a visible card transfer"
    );
    if keyboard {
        let skipped = key(seat, seat::revision(&committed)?, "Space", None)?;
        ensure!(
            !truthy(at(&skipped, "/table/cards_in_motion")?) && truthy(at(&skipped, "/settled")?),
            "Space must finish the committed transfer immediately"
        );
    }
    let landed = seat.observe()?;
    let view = at(&landed, "/observation")?;
    let acting = match name {
        "sf" => "san_francisco",
        _ => "new_york",
    };
    let roster = list(view, "/rosters")?
        .iter()
        .find(|club| club["seat"] == acting)
        .with_context(|| format!("The observation has no {acting} roster"))?;
    let in_play = list(roster, "/in_play")?;
    let still_in_play = in_play
        .iter()
        .map(|player| at(player, "/card"))
        .collect::<Result<Vec<_>>>()?
        .contains(&card);
    ensure!(
        *last(view, "/events")? == json!({"event": "demoted", "seat": acting, "card": card})
            && *at(roster, "/active")? == 15
            && *at(roster, "/minor_leagues")? == 1
            && in_play.len() == 5
            && !still_in_play,
        "Demotion must remove the exact player from the active roster once"
    );
    if reject_repeated {
        let after = fs::read(save)?;
        refuse(seat, seat::revision(&landed)?, &choice, "unavailable")?;
        ensure!(
            fs::read(save)? == after && seat.observe()?["observation"] == *view,
            "Repeated demotion must preserve the committed position"
        );
    }
    Ok(landed)
}

/// The players of every offer but slot five's.
fn other_players(view: &Value) -> Result<Vec<&Value>> {
    list(view, "/offers")?
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != 4)
        .map(|(_, offer)| at(offer, "/player"))
        .collect()
}

/// The first four offers, Python's `offers[:4]`.
fn first_four(view: &Value) -> Result<Vec<Value>> {
    Ok(list(view, "/offers")?.iter().take(4).cloned().collect())
}

const EXPECTED_HISTORY: [&str; 6] = [
    "SF chose SF to buy first.",
    "SF signed Frankie Foxx for $4. Mickey Maris entered the same slot.",
    "SF sent Rookie Natural ($2 revenue) to the Minor Leagues.",
    "SF finished buying. $2 expired.",
    "NY signed Mickey Maris for $7. Babe Bench entered the same slot.",
    "NY sent Veteran Natural ($1 revenue) to the Minor Leagues.",
];

/// Python's `capture_motion`: grab the client while the card is still moving and
/// again once it has landed, keeping both. A transfer that played must visibly change
/// the middle of the client; a skipped one has already settled.
fn capture_motion(
    frame: impl Fn() -> Result<RgbImage>,
    evidence: &Path,
    stem: &str,
    (width, height): (u32, u32),
    skip: bool,
) -> Result<RgbImage> {
    let moving = frame()?;
    moving.save(evidence.join(format!("{stem}-initial.png")))?;
    pause(Duration::from_secs_f64(if skip { 0.32 } else { 0.90 }))?;
    let rest = frame()?;
    rest.save(evidence.join(format!("{stem}-settled.png")))?;
    let (width, height) = (i64::from(width), i64::from(height));
    let region = (
        width / 14,
        height / 8,
        width - width / 14,
        height - height / 10,
    );
    if !skip {
        ensure!(
            changed(&moving, &rest, region),
            "{stem} must visibly change while the card moves"
        );
    }
    Ok(rest)
}

/// Python's `check_demotion_scorecard`, on the recovered SF window: the first
/// demotion candidate, the Rookie Cyborg with speed and PH, shows both Scorecard
/// rows beside its action without covering any replenished face.
fn check_demotion_scorecard(
    desktop: &Desktop,
    size: (u32, u32),
    rest: &RgbImage,
    scale: f64,
    evidence: &Path,
) -> Result<()> {
    let face = card_boxes(rest).context("The recovered demotion shows no faces")?[0];
    desktop.move_pointer(face.center())?;
    let path = evidence.join("sf-recovered-scorecard.png");
    let help_frame = desktop.capture_until(size, &path, |image| {
        demotion_action(image, face, scale, GOLD)
            .is_none()
            .then_some("action")
    })?;
    let left = face.right + round(14.0 * scale);
    for (colour, top) in [(PAPER, 18.0), (SCORECARD, 70.0)] {
        let rows = face.bottom + round(top * scale)..face.bottom + round((top + 20.0) * scale);
        let range = Some((left, left + round(412.0 * scale)));
        ensure!(
            rows.into_iter().any(|y| !row_runs(
                &help_frame,
                y,
                colour,
                round(140.0 * scale),
                range
            )
            .is_empty()),
            "Demotion help must show both Scorecard rows beside the action. See {}",
            path.display()
        );
    }
    let offers = secondary_offer_faces(rest).context("The recovered demotion shows no market")?;
    for offer in offers {
        let region = (offer.left, offer.top, offer.right, offer.bottom);
        ensure!(
            !changed(rest, &help_frame, region),
            "Demotion help must leave all six replenished faces visible. See {}",
            path.display()
        );
    }
    Ok(())
}

/// The game and collection a run launches.
struct Route<'a> {
    executable: &'a Path,
    assets: Option<&'a Path>,
}

impl Route<'_> {
    /// A manager seat for `seat` on `save`, its log in `directory`.
    fn seat(
        &self,
        seat: &str,
        save: &Path,
        directory: &Path,
        transcript: &Transcript,
    ) -> Result<ManagerSeat> {
        ManagerSeat::open(
            seat::command(self.executable, save, seat, MODE, self.assets),
            seat,
            &directory.join(format!("{seat}-agent.log")),
            transcript,
        )
    }

    /// The desktop window for `seat` at the origin, with `mode`'s launch arguments.
    fn window(&self, save: &Path, log: &Path, seat: &str, mode: &[&str]) -> Result<Desktop> {
        Desktop::launch(
            Launch::new(self.executable, save, log, TITLE)
                .mode(mode)
                .seat(seat)
                .assets(self.assets)
                .origin((0, 0)),
        )
    }

    /// Python's `review_managers`: the signing and demotion rules through both
    /// manager seats on one save, then each eligible demotion from the pending save.
    fn review_managers(&self, evidence: &Path) -> Result<()> {
        let save = evidence.join("manager.json");
        let pending_save = evidence.join("pending.json");
        fs::copy(buy_round::fixture(), &save)?;
        let transcript = Transcript::create(&evidence.join("manager.jsonl"))?;
        let mut sf = self.seat("sf", &save, evidence, &transcript)?;
        let mut ny = self.seat("ny", &save, evidence, &transcript)?;

        let before = sf.activate(Target::Choice("buy-first-sf"))?;
        let sign = "sign-5-28";
        let commit_before = fs::read(&save)?;
        let waiting = ny.observe()?;
        ensure!(
            at(&waiting, "/observation/decision")?.is_null()
                && control(&waiting, None, Some(sign))?.is_none(),
            "The waiting manager cannot sign before its turn"
        );

        sf.activate(Target::Component("inspect-slot-5"))?;
        let reading = sf.observe()?;
        ensure!(
            *at(&reading, "/table/market_inspection/budget")? == "$6 − $4 = $2 left"
                && *at(found(control(&reading, None, Some(sign))?, sign)?, "/label")?
                    == "Sign Frankie Foxx for $4"
                && fs::read(&save)? == commit_before,
            "The accessible signing must advertise Foxx's price and $2 remaining"
        );
        let signing = sf.press(seat::revision(&reading)?, Target::Choice(sign))?;
        ensure!(
            truthy(at(&signing, "/table/cards_in_motion")?),
            "Signing should play both committed transfers"
        );
        let pending = sf.observe()?;
        let signed = at(&pending, "/observation")?.clone();
        let replacement = at(&signed, "/offers/4/player/card")?.clone();
        let foxx = at(&before, "/offers/4/player/card")?;
        ensure!(
            *at(&signed, "/balances")? == json!([2, 7])
                && *at(&signed, "/rosters/0/active")? == 16
                && number(&signed, "/free_agent_deck")?
                    == number(&before, "/free_agent_deck")? - 1.0
                && *at(&replacement, "/identity")? == "FA-067"
                && first_four(&signed)? == first_four(at(&ny.observe()?, "/observation")?)?
                && other_players(&signed)? == other_players(&before)?
                && *last(&signed, "/events")?
                    == json!({
                        "event": "signed", "seat": "san_francisco", "slot": 5,
                        "card": foxx, "paid": 4, "replacement": replacement,
                    }),
            "Foxx must be the only signing, with Maris replacing him in slot five"
        );
        let eligible = list(&signed, "/decision/eligible")?.clone();
        let faces = eligible
            .iter()
            .map(|card| control(&pending, Some(&inspect(card)?), None))
            .collect::<Result<Vec<_>>>()?;
        let market = (1..=6)
            .map(|slot| control(&pending, Some(&format!("inspect-slot-{slot}")), None))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            faces.len() == 6 && faces.iter().all(|&face| on_screen(face)),
            "All six eligible demotions need visible faces"
        );
        ensure!(
            market.iter().all(|&offer| on_screen(offer)),
            "Demotion must preserve the complete market"
        );
        let faces: Vec<&Value> = faces.into_iter().flatten().collect();
        let market: Vec<&Value> = market.into_iter().flatten().collect();
        let rows = faces
            .iter()
            .map(|face| Ok(round(number(face, "/position/1")?)))
            .collect::<Result<BTreeSet<_>>>()?;
        let market_top = market
            .iter()
            .map(|offer| number(offer, "/position/1"))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .fold(f64::INFINITY, f64::min);
        ensure!(
            rows.len() == 1 && market_top > number(faces[0], "/position/1")?,
            "An In Play row needs visual priority over the market during demotion"
        );
        let focus = key(&mut sf, seat::revision(&pending)?, "Tab", None)?;
        ensure!(
            at(&focus, "/table/focus/component")? == at(faces[0], "/component")?,
            "Keyboard travel must start with the first eligible player"
        );
        let waiting = ny.observe()?;
        ensure!(
            at(&waiting, "/observation/decision")?.is_null()
                && *at(&waiting, "/observation/buyer")? == "san_francisco"
                && *at(&waiting, "/observation/balance")? == 2
                && at(&waiting, "/observation/events")? == at(&signed, "/events")?,
            "NY must see SF's active decision, funds and history while waiting"
        );
        let pending_bytes = fs::read(&save)?;
        ny.activate(Target::Component("inspect-slot-5"))?;
        let refill = ny.observe()?;
        let mut signs = false;
        for item in list(&refill, "/table/controls")? {
            signs |= at(item, "/choice")?
                .as_str()
                .is_some_and(|choice| choice.starts_with("sign-"));
        }
        ensure!(
            *at(&refill, "/table/market_inspection/budget")? == "$5 short"
                && !signs
                && fs::read(&save)? == pending_bytes,
            "NY can read the $5 shortfall on Maris during SF's demotion without signing"
        );
        fs::copy(&save, &pending_save)?;
        let ineligible = json!({"identity": "ST-050", "instance": 107});
        for (name, seat, card) in [
            ("waiting-seat", "ny", &eligible[0]),
            ("ineligible-card", "sf", &ineligible),
        ] {
            let case = evidence.join(name);
            fs::create_dir(&case)?;
            let mut refusing = self.seat(seat, &save, &case, &transcript)?;
            let revision = seat::revision(&refusing.observe()?)?;
            refuse(
                &mut refusing,
                revision,
                &expected_demote(card)?,
                "unavailable",
            )?;
            refusing.quit()?;
        }
        ensure!(
            fs::read(&save)? == pending_bytes,
            "An ineligible manager or card changed the save"
        );

        let landed = choose_demotion(&mut sf, "sf", &save, &eligible[1], true, false)?;
        ensure!(
            *at(&landed, "/observation/decision")? == json!({"decision": "sign", "affordable": []}),
            "SF has $2 left and no affordable signing"
        );
        sf.activate(Target::Choice("pass"))?;
        let ny_turn = ny.observe()?;
        let sf_waiting = sf.observe()?;
        ensure!(
            *at(&ny_turn, "/observation/decision/decision")? == "sign"
                && at(&sf_waiting, "/observation/decision")?.is_null()
                && at(&ny_turn, "/observation/balances")?
                    == at(&sf_waiting, "/observation/balances")?
                && *at(&sf_waiting, "/observation/balances")? == json!([0, 7])
                && at(&ny_turn, "/observation/balance")?
                    == at(&sf_waiting, "/observation/balance")?
                && *at(&sf_waiting, "/observation/balance")? == 7
                && *last(&ny_turn, "/observation/events")?
                    == json!({"event": "passed", "seat": "san_francisco", "unspent": 2}),
            "Both managers must see SF's $2 expire and NY's separate $7 decision"
        );

        let before_ny = seat::revision(&ny_turn)?;
        ny.activate(Target::Component("inspect-slot-5"))?;
        let instance = at(&replacement, "/instance")?
            .as_u64()
            .context("Maris reported no instance")?;
        let ny_choice = format!("sign-5-{instance}");
        ny.activate(Target::Choice(&ny_choice))?;
        let updated = sf.observe()?;
        ny.observe()?;
        ensure!(
            *at(&updated, "/observation/offers/4/player/name")? == "Babe Bench"
                && *at(last(&updated, "/observation/events")?, "/card")? == replacement,
            "Another window must see Maris signed and Bench replenish the same slot"
        );
        let ny_eligible = list(&ny.observe()?, "/observation/decision/eligible")?.clone();
        let ny_card = ny_eligible
            .get(1)
            .context("NY has no second eligible demotion")?;
        choose_demotion(&mut ny, "ny", &save, ny_card, false, false)?;
        for seat in [&mut sf, &mut ny] {
            let before = seat.observe()?;
            seat.activate(Target::Component("round-history"))?;
            let history = seat.observe()?;
            ensure!(
                control(&history, Some("close-history"), None)?.is_some()
                    && *at(&history, "/table/round_history")? == json!(EXPECTED_HISTORY)
                    && at(&history, "/observation")? == at(&before, "/observation")?,
                "Round history must present the committed events without making another choice"
            );
        }

        let committed = fs::read(&save)?;
        refuse(&mut sf, before_ny, &ny_choice, "Outdated")?;
        ensure!(
            fs::read(&save)? == committed,
            "A stale signing after another manager advanced changed the save"
        );

        for (index, card) in eligible.iter().enumerate() {
            let case = evidence.join(format!("demote-{}", index + 1));
            fs::create_dir(&case)?;
            let save = case.join("series.json");
            fs::copy(&pending_save, &save)?;
            let mut reopened = self.seat("sf", &save, &case, &transcript)?;
            let view = reopened.observe()?;
            ensure!(
                *at(&view, "/observation")? == signed
                    && !truthy(at(&view, "/table/cards_in_motion")?),
                "Reopening a pending demotion must show the same settled, exact position"
            );
            choose_demotion(&mut reopened, "sf", &save, card, false, true)?;
            reopened.quit()?;
        }
        // Python's ExitStack closed the seats in reverse: NY, then SF.
        ny.quit()?;
        sf.quit()
    }

    /// Python's `review_window`: sign slot five's offer and demote one exact player
    /// in `seat`'s window, by keyboard or pointer, then open the round history.
    /// Returns the signed and the demoted positions.
    fn review_window(
        &self,
        evidence: &Path,
        size: (u32, u32),
        seat: &str,
        save: &Path,
        keyboard: bool,
        skip: bool,
    ) -> Result<(Value, Value)> {
        let (width, height) = size;
        let scale = scale_of(size);
        let index = if seat == "sf" { 0 } else { 1 };
        let (identity, replacement) = if index == 0 {
            ("FA-065", "FA-067")
        } else {
            ("FA-067", "FA-068")
        };
        let desktop = self.window(
            save,
            &evidence.join(format!("{seat}-desktop.log")),
            seat,
            MODE,
        )?;
        desktop.resize_to(
            size,
            Some((0, 0)),
            &format!("{seat} client at ({width}, {height})"),
        )?;
        let top = (i64::from(width) / 2, 40);
        desktop.move_pointer(top)?;
        let frame = || desktop.frame(size);

        let boxes = wait_for(&format!("{seat} visible Press Box market"), TIMEOUT, || {
            Ok(card_boxes(&frame()?))
        })?;
        let face = boxes[4];
        frame()?.save(evidence.join(format!("{seat}-market.png")))?;
        if keyboard {
            desktop.press(face.center())?;
        } else {
            desktop.move_pointer(face.center())?;
        }
        let action = wait_for(&format!("{seat} autograph Sign action"), TIMEOUT, || {
            Ok(annotation(&frame()?, face, scale, GOLD, true))
        })?;
        frame()?.save(evidence.join(format!("{seat}-sign-offer.png")))?;
        let before = position(save)?;
        if keyboard {
            desktop.key(&["--delay", "140", "Tab", "Tab"])?;
            wait_for("Sign keyboard focus", TIMEOUT, || {
                Ok(annotation(&frame()?, face, scale, FOCUS, true))
            })?;
            desktop.key(&["Return", "Return"])?;
        } else {
            desktop.press(action)?;
        }
        let signed = wait_for(&format!("{seat} signing committed"), TIMEOUT, || {
            let current = position(save)?;
            Ok((current != before).then_some(current))
        })?;
        frame()?.save(evidence.join(format!("{seat}-signing-in-flight.png")))?;
        let club = format!("/clubs/{index}");
        ensure!(
            *at(&signed, "/row/4/identity")? == replacement
                && *at(last(&signed, &format!("{club}/lineup"))?, "/identity")? == identity
                && *at(&signed, "/balances")?
                    == if index == 0 {
                        json!([2, 7])
                    } else {
                        json!([0, 0])
                    },
            "Native signing changed the wrong player, slot or funds"
        );
        if !keyboard {
            desktop.press(action)?;
            ensure!(
                position(save)? == signed,
                "A double/signing click committed a second action"
            );
            desktop.move_pointer(top)?;
        }

        let eligible = wait_checked(
            "priority demotion faces with the complete market",
            TIMEOUT,
            || {
                let image = frame()?;
                Ok(if secondary_offers(&image) {
                    card_boxes(&image).ok_or("six framed faces")
                } else {
                    Err("secondary offers")
                })
            },
        )?;
        ensure!(
            eligible.len() == 6,
            "Six visible demotions must fit above the market"
        );
        frame()?.save(evidence.join(format!("{seat}-pending-demotion.png")))?;
        let selected = if keyboard { 0 } else { 1 };
        let card = at(&signed, &format!("{club}/in_play/{selected}"))?.clone();
        let face = eligible[selected];
        if keyboard {
            desktop.key(&["--delay", "140", "Tab", "Tab", "Tab"])?;
            wait_for("demotion keyboard focus", TIMEOUT, || {
                Ok(demotion_action(&frame()?, face, scale, FOCUS))
            })?;
            desktop.key(&["Return", "Return"])?;
        } else {
            desktop.move_pointer(face.center())?;
            let action = wait_for("nearby Send to Minors", TIMEOUT, || {
                Ok(demotion_action(&frame()?, face, scale, GOLD))
            })?;
            frame()?.save(evidence.join(format!("{seat}-send-to-minors.png")))?;
            desktop.press(action)?;
        }
        if skip {
            // The committing key changes the save first. Wait for that board
            // before sending Space to the transfer that belongs to it.
            wait_for("the committed demotion board", TIMEOUT, || {
                Ok((finish_buttons(&frame()?, scale).len() == 2).then_some(()))
            })?;
            desktop.key(&["space"])?;
        }
        let demoted = wait_for(
            &format!("demotion of the exact {seat} player"),
            TIMEOUT,
            || {
                let current = position(save)?;
                Ok((current != signed).then_some(current))
            },
        )?;
        let landed = capture_motion(frame, evidence, &format!("{seat}-demotion"), size, skip)?;
        check_face_down(&landed, size, seat)?;
        let in_play = list(&demoted, &format!("{club}/in_play"))?;
        ensure!(
            *at(&demoted, &format!("{club}/minor_leagues"))? == json!([card])
                && !in_play.contains(&card)
                && list(&demoted, &format!("{club}/lineup"))?.len() + in_play.len() == 15,
            "The native demotion did not put the exact selected player in the Minor Leagues"
        );
        let buttons = wait_for("Finish buying and Round history", TIMEOUT, || {
            let buttons = finish_buttons(&frame()?, scale);
            Ok((buttons.len() == 2).then_some(buttons))
        })?;
        desktop.press(buttons[1])?;
        pause(Duration::from_secs_f64(0.30))?;
        frame()?.save(evidence.join(format!("{seat}-history.png")))?;
        ensure!(
            position(save)? == demoted,
            "Opening native history changed the decision"
        );
        desktop.close()?;
        Ok((signed, demoted))
    }

    /// Python's `review_recovery_and_pass`: recover the pending demotion from `save`
    /// in a new window, with SF's Scorecard help; then SF finishes buying.
    fn review_recovery_and_pass(
        &self,
        evidence: &Path,
        save: &Path,
        size: (u32, u32),
        seat: &str,
        signed: &Value,
    ) -> Result<()> {
        let scale = scale_of(size);
        let recovery = evidence.join(format!("{seat}-recovered.json"));
        let source = save.to_str().context("The save's path is not text")?;
        let mode = [MODE[0], "--recover-from", source];
        let desktop = self.window(
            &recovery,
            &evidence.join(format!("{seat}-recovery.log")),
            seat,
            &mode,
        )?;
        desktop.set_size(size)?;
        let rest = desktop.capture_when(
            size,
            &evidence.join(format!("{seat}-recovery.png")),
            PENDING_DEMOTION,
            None,
        )?;
        ensure!(
            position(&recovery)? == *signed,
            "Recovery must open the prior pending demotion exactly"
        );
        if seat == "sf" {
            let before = fs::read(&recovery)?;
            check_demotion_scorecard(&desktop, size, &rest, scale, evidence)?;
            ensure!(
                fs::read(&recovery)? == before,
                "Opening the demotion Scorecard changed the save"
            );
        }
        desktop.close()?;
        if seat == "ny" {
            return Ok(());
        }
        let desktop = self.window(save, &evidence.join("sf-pass.log"), seat, MODE)?;
        desktop.set_size(size)?;
        let buttons = wait_for("restored Finish buying", TIMEOUT, || {
            let buttons = finish_buttons(&desktop.frame(size)?, scale);
            Ok((buttons.len() == 2).then_some(buttons))
        })?;
        desktop.press(buttons[0])?;
        wait_for("SF's $2 expiry", TIMEOUT, || {
            Ok((*at(&position(save)?, "/balances")? == json!([0, 7])).then_some(()))
        })?;
        pause(Duration::from_secs_f64(0.40))?;
        desktop.frame(size)?.save(evidence.join("sf-waiting.png"))?;
        desktop.close()
    }
}
