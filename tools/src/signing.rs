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
    buy_round::{
        self, MODE, Replay, Run, SIZES, TITLE, Team, at, last, list, new_position, number,
        position, quit_all, text,
    },
    checks::{Bounds, CONTROL_PAPER, GOLD, Part, round, same_within, scale},
    desktop::Desktop,
    market::{Band, FOCUS, FRAME, FaceBox, PAPER, annotation, card_boxes, row_runs},
    pillow::{mean_difference, resize_bilinear},
    seat::{self, ManagerSeat, Target, Transcript, exact, truthy},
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
use unfolded_dev_tools::process::pause;

const LAUNCHER: &str = "scripts/native-buy-round --signing";

/// The second Scorecard row of a demotion's help; the first is [`PAPER`].
pub const SCORECARD: [u8; 3] = [237, 220, 186];

/// Python's `secondary_offer_faces`: the six replenished faces of the market below
/// the demotion row, from the first and last rows between 53 % and 83 % of the
/// height with exactly six frame runs of at least a nineteenth of the width, which
/// must stand more than an eighth of the height apart.
pub fn secondary_offer_faces(image: &RgbImage) -> Option<Vec<FaceBox>> {
    secondary_offer_faces_below(image, false)
}

/// [`secondary_offer_faces`] with Python's `wrapped`: below two rows of eligible
/// players the search starts at 60 % of the height.
pub fn secondary_offer_faces_below(image: &RgbImage, wrapped: bool) -> Option<Vec<FaceBox>> {
    let (width, height) = image.dimensions();
    let start = if wrapped { 0.60 } else { 0.53 };
    let rows = round(f64::from(height) * start)..round(f64::from(height) * 0.83);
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

/// Python's `demotion_faces`: the `count` eligible players' faces, one row of up to
/// eight and the rest wrapped below it. Each row's faces are the runs of frame, gold
/// or focus on the first and last rows holding exactly that many, which must stand
/// far enough apart.
pub fn demotion_faces(image: &RgbImage, count: usize) -> Option<Vec<FaceBox>> {
    if count < 1 {
        return None;
    }
    let (width, height) = image.dimensions();
    let wrapped = count > 6;
    let mut rows = vec![(0.10, if wrapped { 0.36 } else { 0.52 }, count.min(8))];
    if count > 8 {
        rows.push((0.36, 0.56, count - 8));
    }
    let scale = scale(image.dimensions());
    let (min_width, min_height) = if wrapped {
        (round(55.0 * scale), round(85.0 * scale) as f64)
    } else {
        (i64::from(width) / 12, f64::from(height) / 5.0)
    };
    let mut faces = Vec::new();
    for (start, end, count) in rows {
        let borders: Vec<_> = (round(f64::from(height) * start)..round(f64::from(height) * end))
            .filter_map(|y| {
                let mut runs: Vec<_> = [FRAME, GOLD, FOCUS]
                    .into_iter()
                    .flat_map(|colour| row_runs(image, y, colour, min_width, None))
                    .collect();
                runs.sort_unstable();
                (runs.len() == count).then_some((y, runs))
            })
            .collect();
        let [(top, runs), .., (bottom, _)] = borders.as_slice() else {
            return None;
        };
        if ((bottom - top) as f64) <= min_height {
            return None;
        }
        let face = |&(left, right): &(i64, i64)| FaceBox {
            left,
            top: *top,
            right,
            bottom: *bottom,
        };
        faces.extend(runs.iter().map(face));
    }
    Some(faces)
}

/// Python's `secondary_offers`: the replenished market is visible.
pub fn secondary_offers(image: &RgbImage) -> bool {
    secondary_offer_faces(image).is_some()
}

/// Python's `finish_buttons`: where to press each button on the Finish buying row,
/// Finish buying first and Round history second.
pub fn finish_buttons(image: &RgbImage, scale: f64) -> Vec<(i64, i64)> {
    row_runs(
        image,
        round(76.0 * scale),
        CONTROL_PAPER,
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
    finish_buttons(image, scale(image.dimensions())).len() == 2
})];

/// `capture_motion`'s region of a client of `size`: all but its outer fourteenth on
/// each side, its top eighth and its bottom tenth.
pub fn motion_region((width, height): (u32, u32)) -> Bounds {
    (
        width / 14,
        height / 8,
        width - width / 14,
        height - height / 10,
    )
}

/// `capture_motion`'s check: the transfer visibly changed the client between the
/// capture while it moved and the capture once it landed.
pub fn moved(moving: &RgbImage, rest: &RgbImage, size: (u32, u32)) -> bool {
    !same_within(moving, rest, motion_region(size))
}

/// `check_demotion_scorecard`'s rows: whether `help` shows each Scorecard row, the
/// [`PAPER`] row and then the [`SCORECARD`] row, beside the action beneath `face`.
pub fn scorecard_rows(help: &RgbImage, face: FaceBox, scale: f64) -> [bool; 2] {
    let left = face.right + round(14.0 * scale);
    let range = Some((left, left + round(412.0 * scale)));
    [(PAPER, 18.0), (SCORECARD, 70.0)].map(|(colour, top)| {
        (face.bottom + round(top * scale)..face.bottom + round((top + 20.0) * scale))
            .any(|y| !row_runs(help, y, colour, round(140.0 * scale), range).is_empty())
    })
}

/// `check_demotion_scorecard`'s market: whether `help` leaves each replenished face
/// of `rest` exactly as it was, or nothing when `rest` shows no replenished market.
pub fn faces_kept(rest: &RgbImage, help: &RgbImage) -> Option<Vec<bool>> {
    let offers = secondary_offer_faces(rest)?;
    Some(
        offers
            .into_iter()
            .map(|offer| same_within(rest, help, offer.bounds()))
            .collect(),
    )
}

/// What each team does in its own window: the slot-five player it signs, the one who
/// replaces him, the balances once it has, and where its face-down piles stand.
impl Team {
    fn signs(self) -> (&'static str, &'static str) {
        match self {
            Self::Sf => ("FA-065", "FA-067"),
            Self::Ny => ("FA-067", "FA-068"),
        }
    }

    fn balances_after_signing(self) -> Value {
        match self {
            Self::Sf => json!([2, 7]),
            Self::Ny => json!([0, 0]),
        }
    }

    /// Python's hard-coded midpoints of this team's Lineup and Minor Leagues piles.
    fn piles(self, size: (u32, u32)) -> Option<(f64, f64)> {
        match (size, self) {
            ((1080, 720), Self::Sf) => Some((91.0, 460.0)),
            ((1080, 720), Self::Ny) => Some((615.0, 984.0)),
            ((3840, 2160), Self::Sf) => Some((309.0, 1644.0)),
            ((3840, 2160), Self::Ny) => Some((2181.0, 3516.0)),
            _ => None,
        }
    }
}

/// `check_face_down`'s readings: the mean difference, over the three bands, between
/// the Free Agent Deck's back and the Lineup and then the Minor Leagues pile, each
/// cropped about Python's hard-coded midpoints and resized to 23 × 31.
pub fn face_down_differences(image: &RgbImage, size: (u32, u32), team: Team) -> Result<[f64; 2]> {
    let boxes = card_boxes(image)
        .context("Six offers must return to the complete Buy Row after demotion")?;
    let depth = scale(size);
    let (lineup, minors) = team.piles(size).with_context(|| {
        format!(
            "No face-down pile midpoints for {} at {size:?}",
            team.name()
        )
    })?;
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
        mean_difference(
            &deck,
            &center_pattern(x, bottom + 185.0 * depth, 26.0, 36.5),
        )
    };
    Ok([difference(lineup), difference(minors)])
}

/// Python's `check_face_down`: both piles show the visible back of the Free Agent
/// Deck, a mean difference under 28.
pub fn check_face_down(image: &RgbImage, size: (u32, u32), team: Team) -> Result<()> {
    let differences = face_down_differences(image, size, team)?;
    for (difference, label) in differences.into_iter().zip(["Lineup", "Minor Leagues"]) {
        ensure!(
            difference < 28.0,
            "{} {label} must use the visible back of the Free Agent Deck",
            team.name()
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
    let replay = Replay {
        launcher: LAUNCHER,
        prefix: "baseball-native-signing.",
        label: "Signing evidence in",
        executable: args.executable.as_deref(),
        assets: args.assets.as_deref(),
    };
    buy_round::replay(replay, |run| {
        review_managers(run)?;
        for size in SIZES {
            let (width, height) = size;
            let directory = run.evidence.join(format!("{width}x{height}"));
            fs::create_dir(&directory)?;
            let save = directory.join("series.json");
            fs::copy(buy_round::fixture(), &save)?;
            let transcript = Transcript::create(&directory.join("order.jsonl"))?;
            let mut sf = run.open_seat_in(MODE, &transcript, &directory, &save, "sf")?;
            sf.activate(Target::Choice("buy-first-sf"))?;
            sf.quit()?;
            for team in [Team::Sf, Team::Ny] {
                let keyboard = (team == Team::Sf) == (size == SIZES[1]);
                let (signed, _) =
                    review_window(run, &directory, size, team, &save, keyboard, keyboard)?;
                review_recovery_and_pass(run, &directory, &save, size, team, &signed)?;
            }
        }
        Ok(())
    })?;
    println!(
        "Signing, exact demotion, transfer and recovery checks passed through both interfaces."
    );
    Ok(ExitCode::SUCCESS)
}

/// A control that must be there, as Python's subscript of `control(…)` required.
fn found<'a>(control: Option<&'a Value>, name: &str) -> Result<&'a Value> {
    control.with_context(|| format!("The seat listed no control {name}"))
}

fn on_screen(control: Option<&Value>) -> bool {
    control.is_some_and(|control| truthy(&control["on_screen"]))
}

/// Whether any control `reply` lists signs a player: Python's
/// `not all(not (item["choice"] or "").startswith("sign-") for item in …)`, which
/// stops at the first signing control.
fn offers_signing(reply: &Value) -> Result<bool> {
    for control in seat::listed(reply)? {
        let choice = at(control, "/choice")?;
        if truthy(choice)
            && choice
                .as_str()
                .context("The seat listed a choice that is not text")?
                .starts_with("sign-")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn expected_demote(card: &Value) -> Result<String> {
    let identity = text(card, "/identity")?;
    let instance = at(card, "/instance")?
        .as_u64()
        .context("A card reported no instance")?;
    Ok(format!("demote-{identity}-{instance}"))
}

fn inspect(card: &Value) -> Result<String> {
    Ok(format!("inspect-{}", text(card, "/identity")?))
}

/// Python's `choose_demotion`: read the chosen In Play face, send exactly that
/// player to the Minor Leagues by the seat's pointer or keyboard, and check the
/// committed position; with `reject_repeated`, refuse the same demotion again.
pub fn choose_demotion(
    seat: &mut ManagerSeat,
    team: Team,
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
    let action = exact(&reading, Target::Choice(&choice))?;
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
        let help_focus = seat.key(revision, "Tab", None)?;
        ensure!(
            at(&help_focus, "/table/focus/component")?
                .as_str()
                .is_some_and(|component| component.starts_with("in-play-help-")),
            "Tab must move through the In Play explanation"
        );
        let action_focus = seat.key(revision, "Tab", None)?;
        ensure!(
            *at(&action_focus, "/table/focus/choice")? == choice.as_str(),
            "Tab must move from the explanation to the matching demotion"
        );
        seat.key(revision, "Enter", Some(&choice))?
    } else {
        seat.press(revision, Target::Choice(&choice))?
    };
    ensure!(
        truthy(at(&committed, "/table/cards_in_motion")?) && !truthy(at(&committed, "/settled")?),
        "A committed demotion must have a visible card transfer"
    );
    if keyboard {
        let skipped = seat.key(seat::revision(&committed)?, "Space", None)?;
        ensure!(
            !truthy(at(&skipped, "/table/cards_in_motion")?) && truthy(at(&skipped, "/settled")?),
            "Space must finish the committed transfer immediately"
        );
    }
    let landed = seat.observe()?;
    let view = at(&landed, "/observation")?;
    let acting = team.buyer();
    let roster = list(view, "/rosters")?
        .iter()
        .find(|club| club["seat"] == acting)
        .with_context(|| format!("The observation has no {acting} roster"))?;
    let in_play = || list(roster, "/in_play");
    ensure!(
        *last(view, "/events")? == json!({"event": "demoted", "seat": acting, "card": card})
            && *at(roster, "/active")? == 15
            && *at(roster, "/minor_leagues")? == 1
            && in_play()?.len() == 5
            && !in_play()?
                .iter()
                .map(|player| at(player, "/card"))
                .collect::<Result<Vec<_>>>()?
                .contains(&card),
        "Demotion must remove the exact player from the active roster once"
    );
    if reject_repeated {
        let after = fs::read(save)?;
        seat.refuse(seat::revision(&landed)?, &choice, "unavailable")?;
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
    size: (u32, u32),
    skip: bool,
) -> Result<RgbImage> {
    let moving = frame()?;
    moving.save(evidence.join(format!("{stem}-initial.png")))?;
    pause(Duration::from_secs_f64(if skip { 0.32 } else { 0.90 }))?;
    let rest = frame()?;
    rest.save(evidence.join(format!("{stem}-settled.png")))?;
    if !skip {
        ensure!(
            moved(&moving, &rest, size),
            "{stem} must visibly change while the card moves"
        );
    }
    Ok(rest)
}

/// Wait for the Finish buying row's two buttons in `frame` and return where to press
/// them, Finish buying first and Round history second.
fn finish_row(
    frame: &impl Fn() -> Result<RgbImage>,
    scale: f64,
    description: &str,
) -> Result<Vec<(i64, i64)>> {
    wait_for(description, TIMEOUT, || {
        let buttons = finish_buttons(&frame()?, scale);
        Ok((buttons.len() == 2).then_some(buttons))
    })
}

/// Python's `check_demotion_scorecard`, on the recovered SF window: the first
/// demotion candidate, the Rookie Cyborg with speed and PH, shows both Scorecard
/// rows beside its action without covering any replenished face.
fn check_demotion_scorecard(
    desktop: &Desktop,
    size: (u32, u32),
    rest: &RgbImage,
    evidence: &Path,
) -> Result<()> {
    let scale = scale(size);
    let face = card_boxes(rest).context("The recovered demotion shows no faces")?[0];
    desktop.move_pointer(face.center())?;
    let path = evidence.join("sf-recovered-scorecard.png");
    let help_frame = desktop.capture_until(size, &path, |image| {
        annotation(image, face, scale, GOLD, Band::DEMOTION)
            .is_none()
            .then_some("action")
    })?;
    for shown in scorecard_rows(&help_frame, face, scale) {
        ensure!(
            shown,
            "Demotion help must show both Scorecard rows beside the action. See {}",
            path.display()
        );
    }
    let kept = faces_kept(rest, &help_frame).context("The recovered demotion shows no market")?;
    ensure!(
        kept.into_iter().all(|kept| kept),
        "Demotion help must leave all six replenished faces visible. See {}",
        path.display()
    );
    Ok(())
}

/// Python's `review_managers`: the signing and demotion rules through both manager
/// seats on one save, then each eligible demotion from the pending save. The seats
/// share one `manager.jsonl` across the case directories.
fn review_managers(run: &Run) -> Result<()> {
    let evidence = &run.evidence;
    let save = evidence.join("manager.json");
    let pending_save = evidence.join("pending.json");
    fs::copy(buy_round::fixture(), &save)?;
    let transcript = Transcript::create(&evidence.join("manager.jsonl"))?;
    let open = |team: Team, save: &Path, directory: &Path| {
        run.open_seat_in(MODE, &transcript, directory, save, team.name())
    };
    let mut sf = open(Team::Sf, &save, evidence)?;
    let mut ny = open(Team::Ny, &save, evidence)?;

    let before = sf.activate(Target::Choice("buy-first-sf"))?;
    let sign = "sign-5-28";
    let commit_before = fs::read(&save)?;
    let waiting = ny.observe()?;
    ensure!(
        at(&waiting, "/observation/decision")?.is_null()
            && exact(&waiting, Target::Choice(sign))?.is_none(),
        "The waiting manager cannot sign before its turn"
    );

    sf.activate(Target::Component("inspect-slot-5"))?;
    let reading = sf.observe()?;
    ensure!(
        *at(&reading, "/table/market_inspection/budget")? == "$6 − $4 = $2 left"
            && *at(
                found(exact(&reading, Target::Choice(sign))?, sign)?,
                "/label"
            )? == "Sign Frankie Foxx for $4"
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
            && number(&signed, "/free_agent_deck")? == number(&before, "/free_agent_deck")? - 1.0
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
        .map(|card| exact(&pending, Target::Component(&inspect(card)?)))
        .collect::<Result<Vec<_>>>()?;
    let market = (1..=6)
        .map(|slot| exact(&pending, Target::Component(&format!("inspect-slot-{slot}"))))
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
    ensure!(
        rows.len() == 1
            && market
                .iter()
                .map(|offer| number(offer, "/position/1"))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .fold(f64::INFINITY, f64::min)
                > number(faces[0], "/position/1")?,
        "An In Play row needs visual priority over the market during demotion"
    );
    let focus = sf.key(seat::revision(&pending)?, "Tab", None)?;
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
    ensure!(
        *at(&refill, "/table/market_inspection/budget")? == "$5 short"
            && !offers_signing(&refill)?
            && fs::read(&save)? == pending_bytes,
        "NY can read the $5 shortfall on Maris during SF's demotion without signing"
    );
    fs::copy(&save, &pending_save)?;
    let ineligible = json!({"identity": "ST-050", "instance": 107});
    for (name, team, card) in [
        ("waiting-seat", Team::Ny, &eligible[0]),
        ("ineligible-card", Team::Sf, &ineligible),
    ] {
        let case = evidence.join(name);
        fs::create_dir(&case)?;
        let mut refusing = open(team, &save, &case)?;
        let revision = seat::revision(&refusing.observe()?)?;
        refusing.refuse(revision, &expected_demote(card)?, "unavailable")?;
        refusing.quit()?;
    }
    ensure!(
        fs::read(&save)? == pending_bytes,
        "An ineligible manager or card changed the save"
    );

    let landed = choose_demotion(&mut sf, Team::Sf, &save, &eligible[1], true, false)?;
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
            && at(&ny_turn, "/observation/balances")? == at(&sf_waiting, "/observation/balances")?
            && *at(&sf_waiting, "/observation/balances")? == json!([0, 7])
            && at(&ny_turn, "/observation/balance")? == at(&sf_waiting, "/observation/balance")?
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
    choose_demotion(&mut ny, Team::Ny, &save, ny_card, false, false)?;
    for seat in [&mut sf, &mut ny] {
        let before = seat.observe()?;
        seat.activate(Target::Component("round-history"))?;
        let history = seat.observe()?;
        ensure!(
            exact(&history, Target::Component("close-history"))?.is_some()
                && *at(&history, "/table/round_history")? == json!(EXPECTED_HISTORY)
                && at(&history, "/observation")? == at(&before, "/observation")?,
            "Round history must present the committed events without making another choice"
        );
    }

    let committed = fs::read(&save)?;
    sf.refuse(before_ny, &ny_choice, "Outdated")?;
    ensure!(
        fs::read(&save)? == committed,
        "A stale signing after another manager advanced changed the save"
    );

    for (index, card) in eligible.iter().enumerate() {
        let case = evidence.join(format!("demote-{}", index + 1));
        fs::create_dir(&case)?;
        let save = case.join("series.json");
        fs::copy(&pending_save, &save)?;
        let mut reopened = open(Team::Sf, &save, &case)?;
        let view = reopened.observe()?;
        ensure!(
            *at(&view, "/observation")? == signed && !truthy(at(&view, "/table/cards_in_motion")?),
            "Reopening a pending demotion must show the same settled, exact position"
        );
        choose_demotion(&mut reopened, Team::Sf, &save, card, false, true)?;
        reopened.quit()?;
    }
    quit_all(vec![sf, ny])
}

/// Python's `review_window`: sign slot five's offer and demote one exact player
/// in `team`'s window, by keyboard or pointer, then open the round history.
/// Returns the signed and the demoted positions.
fn review_window(
    run: &Run,
    evidence: &Path,
    size: (u32, u32),
    team: Team,
    save: &Path,
    keyboard: bool,
    skip: bool,
) -> Result<(Value, Value)> {
    let (width, height) = size;
    let scale = scale(size);
    let name = team.name();
    let (identity, replacement) = team.signs();
    let desktop = run.launch(save, &evidence.join(format!("{name}-desktop.log")), name)?;
    desktop.resize_to(
        size,
        Some((0, 0)),
        &format!("{name} client at ({width}, {height})"),
    )?;
    let top = (i64::from(width) / 2, 40);
    desktop.move_pointer(top)?;
    let frame = || desktop.frame(size);

    let boxes = wait_for(&format!("{name} visible Press Box market"), TIMEOUT, || {
        Ok(card_boxes(&frame()?))
    })?;
    let face = boxes[4];
    frame()?.save(evidence.join(format!("{name}-market.png")))?;
    if keyboard {
        desktop.press_directly(face.center())?;
    } else {
        desktop.move_pointer(face.center())?;
    }
    let action = wait_for(&format!("{name} autograph Sign action"), TIMEOUT, || {
        Ok(annotation(&frame()?, face, scale, GOLD, Band::ACTION))
    })?;
    frame()?.save(evidence.join(format!("{name}-sign-offer.png")))?;
    let before = position(save)?;
    if keyboard {
        desktop.key(&["--delay", "140", "Tab", "Tab"])?;
        wait_for("Sign keyboard focus", TIMEOUT, || {
            Ok(annotation(&frame()?, face, scale, FOCUS, Band::ACTION))
        })?;
        desktop.key(&["Return", "Return"])?;
    } else {
        desktop.press_directly(action)?;
    }
    let signed = new_position(save, &before, &format!("{name} signing committed"))?;
    frame()?.save(evidence.join(format!("{name}-signing-in-flight.png")))?;
    let club = format!("/clubs/{}", team.index());
    ensure!(
        *at(&signed, "/row/4/identity")? == replacement
            && *at(last(&signed, &format!("{club}/lineup"))?, "/identity")? == identity
            && *at(&signed, "/balances")? == team.balances_after_signing(),
        "Native signing changed the wrong player, slot or funds"
    );
    if !keyboard {
        desktop.press_directly(action)?;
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
    frame()?.save(evidence.join(format!("{name}-pending-demotion.png")))?;
    let selected = if keyboard { 0 } else { 1 };
    let card = at(&signed, &format!("{club}/in_play/{selected}"))?.clone();
    let face = eligible[selected];
    if keyboard {
        desktop.key(&["--delay", "140", "Tab", "Tab", "Tab"])?;
        wait_for("demotion keyboard focus", TIMEOUT, || {
            Ok(annotation(&frame()?, face, scale, FOCUS, Band::DEMOTION))
        })?;
        desktop.key(&["Return", "Return"])?;
    } else {
        desktop.move_pointer(face.center())?;
        let action = wait_for("nearby Send to Minors", TIMEOUT, || {
            Ok(annotation(&frame()?, face, scale, GOLD, Band::DEMOTION))
        })?;
        frame()?.save(evidence.join(format!("{name}-send-to-minors.png")))?;
        desktop.press_directly(action)?;
    }
    if skip {
        // The committing key changes the save first. Wait for that board
        // before sending Space to the transfer that belongs to it.
        finish_row(&frame, scale, "the committed demotion board")?;
        desktop.key(&["space"])?;
    }
    let demoted = new_position(
        save,
        &signed,
        &format!("demotion of the exact {name} player"),
    )?;
    let landed = capture_motion(frame, evidence, &format!("{name}-demotion"), size, skip)?;
    check_face_down(&landed, size, team)?;
    let zone = |zone: &str| list(&demoted, &format!("{club}/{zone}"));
    ensure!(
        *at(&demoted, &format!("{club}/minor_leagues"))? == json!([card])
            && !zone("in_play")?.contains(&card)
            && zone("lineup")?.len() + zone("in_play")?.len() == 15,
        "The native demotion did not put the exact selected player in the Minor Leagues"
    );
    let buttons = finish_row(&frame, scale, "Finish buying and Round history")?;
    desktop.press_directly(buttons[1])?;
    pause(Duration::from_secs_f64(0.30))?;
    frame()?.save(evidence.join(format!("{name}-history.png")))?;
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
    run: &Run,
    evidence: &Path,
    save: &Path,
    size: (u32, u32),
    team: Team,
    signed: &Value,
) -> Result<()> {
    let name = team.name();
    let recovery = evidence.join(format!("{name}-recovered.json"));
    let source = save.to_str().context("The save's path is not text")?;
    let mode = [MODE[0], "--recover-from", source];
    let log = evidence.join(format!("{name}-recovery.log"));
    let desktop = run.launch_in(&mode, TITLE, &recovery, &log, name)?;
    desktop.resize_sync(size)?;
    let rest = desktop.capture_when(
        size,
        &evidence.join(format!("{name}-recovery.png")),
        PENDING_DEMOTION,
        None,
    )?;
    ensure!(
        position(&recovery)? == *signed,
        "Recovery must open the prior pending demotion exactly"
    );
    if team == Team::Sf {
        let before = fs::read(&recovery)?;
        check_demotion_scorecard(&desktop, size, &rest, evidence)?;
        ensure!(
            fs::read(&recovery)? == before,
            "Opening the demotion Scorecard changed the save"
        );
    }
    desktop.close()?;
    if team == Team::Ny {
        return Ok(());
    }
    let desktop = run.launch(save, &evidence.join("sf-pass.log"), name)?;
    desktop.resize_sync(size)?;
    let frame = || desktop.frame(size);
    let buttons = finish_row(&frame, scale(size), "restored Finish buying")?;
    desktop.press_directly(buttons[0])?;
    wait_for("SF's $2 expiry", TIMEOUT, || {
        Ok((*at(&position(save)?, "/balances")? == json!([0, 7])).then_some(()))
    })?;
    pause(Duration::from_secs_f64(0.40))?;
    frame()?.save(evidence.join("sf-waiting.png"))?;
    desktop.close()
}
