//! `--earned-buy-round` and `--earned-buy-round-after-extras`: the Buy Round that
//! seed 53's regulation earns, and the one after seed 61's 16–14 finish, through
//! both manager seats and then the desktop, choice by choice, with resume, the
//! first demotion reopened (and, after the extras, recovered) and the Scorebook.
//!
//! Python's `scripts/native_game_one.py`'s `earned_buy_managers`,
//! `earned_demotion` and `earned_buy_desktop`, readable at commit `ca9a65f`, defined what is
//! checked. Each Python lambda is one part, `ready`. [`BUY_ROW`] has no Python
//! lambda; #163 added it.
use super::{
    CHOICES, Late, TEAMS, Window, activate, client, desktop_save, each, late_extra_managers,
    publish, read_save_checkpoint, restore_save_checkpoint, write_save_checkpoint,
};
use crate::{
    buy_round::{Team, position},
    checks::{
        CONTROL_PAPER, DUGOUT_PAPER, GOLD, PANEL_COLOUR, Part, more_colours_than, pixel, point,
        round,
    },
    checks::{design_point, same_within, scale},
    glove::study_pixel,
    json::{array, at, last, list, plain, text},
    market::{Band, CARD_BOXES, FaceBox, PAPER, annotation, card_boxes, row_runs},
    order::{CHOOSER_READY, chooser_buttons},
    run::{Run, quit_all},
    seat::{ManagerSeat, Target, Transcript, python_indented},
    signing::{FINISH_BUTTONS, demotion_faces, finish_buttons, secondary_offer_faces},
    wait::{self, TIMEOUT},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{fs, path::Path};
use unfolded_dev_tools::digest;

/// The panel of the completed Buy Round and of each reopened Dugout's tiles.
const PANEL: [u8; 3] = PANEL_COLOUR;
/// Where the pointer rests between readings.
const REST: (i64, i64) = (8, 10);
// The pair number, retained save name, and canceled hit for each regulation review.
const REGULATION_CHECKPOINTS: [(usize, &str, &str); 2] = [
    (1, "after-hr-glove.json", "home_run"),
    (5, "after-double-glove.json", "double"),
];

/// One signing from slot five.
struct Signing {
    /// The Free Agent slot five offers, and its price.
    identity: &'static str,
    price: u64,
    /// The Free Agent that refills the slot.
    refill: &'static str,
    /// The player demoted for it, the last of `eligible` players.
    demotion: &'static str,
    eligible: usize,
}

/// One earned Buy Round case: its argument and evidence directory, the first seat's
/// launch arguments, whether the 16–14 finish precedes it, what the game earns (the
/// final runs and revenue, the next game's host and the first buyer) and each team's
/// signings in buying order.
pub(super) struct Earned {
    name: &'static str,
    seed: &'static [&'static str],
    extras: bool,
    runs: [u64; 2],
    revenue: [u64; 2],
    host: &'static str,
    first: Team,
    purchases: [(Team, &'static [Signing]); 2],
}

/// `--earned-buy-round`: seed 53's regulation, NY buying twice.
pub(super) const REGULATION: Earned = Earned {
    name: "earned-buy-round",
    seed: &["--seed", "53"],
    extras: false,
    runs: [4, 3],
    revenue: [7, 8],
    host: "new_york",
    first: Team::Ny,
    purchases: [
        (
            Team::Ny,
            &[
                sign("FA-114", 4, "FA-065", "ST-055", 6),
                sign("FA-065", 4, "FA-103", "ST-058", 5),
            ],
        ),
        (Team::Sf, &[]),
    ],
};

/// `--earned-buy-round-after-extras`: seed 61's 16–14 finish, each team buying once.
pub(super) const AFTER_EXTRAS: Earned = Earned {
    name: "earned-buy-round-after-extras",
    seed: &[],
    extras: true,
    runs: [16, 14],
    revenue: [18, 19],
    host: "san_francisco",
    first: Team::Sf,
    purchases: [
        (Team::Sf, &[sign("FA-104", 6, "FA-096", "ST-015", 14)]),
        (Team::Ny, &[sign("FA-096", 4, "FA-115", "ST-058", 11)]),
    ],
};

const fn sign(
    identity: &'static str,
    price: u64,
    refill: &'static str,
    demotion: &'static str,
    eligible: usize,
) -> Signing {
    Signing {
        identity,
        price,
        refill,
        demotion,
        eligible,
    }
}

/// The case's manager checkpoint, fresh or copied from `earlier`, then the desktop at
/// `size`, resuming after `earlier`'s last verified step at that size.
pub(super) fn buy_round(
    run: &Run,
    earlier: Option<&Path>,
    case: &Earned,
    size: (u32, u32),
) -> Result<()> {
    let checkpoint = run.evidence.join(case.name);
    let previous = match earlier {
        Some(earlier) => {
            let source = earlier.join(case.name);
            restore_save_checkpoint(&source, &checkpoint, false, true)?;
            if !case.extras {
                for (_, name, _) in REGULATION_CHECKPOINTS {
                    if source.join(name).is_file() {
                        fs::copy(source.join(name), checkpoint.join(name))?;
                    }
                }
            }
            Some(client(earlier, size))
        }
        None => {
            managers(run, &checkpoint, case)?;
            None
        }
    };
    let root = client(&run.evidence, size);
    desktop(run, &root, size, &checkpoint, previous.as_deref(), case)
}

/// Python's game-one `choose`: activate `target`, then the observation that follows.
fn choose(seat: &mut ManagerSeat, target: Target<&str>) -> Result<Value> {
    Ok(at(&activate(seat, target)?, "/observation")?.clone())
}

/// The earned game through both seats under `root`, then its Buy Round: both signings,
/// refills and demotions, and the passes. Writes `choices.json` and a checkpoint that
/// starts before `open-buy-round` and ends at the completed Buy Round.
fn managers(run: &Run, root: &Path, case: &Earned) -> Result<()> {
    fs::create_dir(root)?;
    let save = root.join("managers.json");
    if case.extras {
        let extras = root.join("extra-innings");
        fs::create_dir(&extras)?;
        late_extra_managers(run, &extras, Late::Finish)?;
        fs::write(&save, fs::read(extras.join("managers.json"))?)?;
    }
    let transcript = Transcript::create(&root.join("seats.jsonl"))?;
    let mut seats = [
        run.open_seat_in(case.seed, &transcript, root, &save, "sf")?,
        run.open_seat_in(&[], &transcript, root, &save, "ny")?,
    ];
    let last_game = if case.extras {
        at(&seats[0].observe()?, "/observation")?.clone()
    } else {
        for seat in &mut seats {
            choose(seat, Target::Choice("keep-six"))?;
        }
        let pairs = [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)];
        for (index, (ny, sf)) in pairs.into_iter().enumerate() {
            for (team, serial) in [(Team::Ny, ny), (Team::Sf, sf)] {
                let seat = &mut seats[team.index()];
                let mut view = seat.play(&format!("ST-{serial:03}"), choose)?;
                if at(&view, "/decision")?.get("decision") == Some(&json!("glove")) {
                    choose(seat, Target::Component("glove-hit-box-1"))?;
                    view = choose(seat, Target::Choice("commit-glove-target"))?;
                }
                if team == Team::Sf
                    && let Some(&(_, name, hit)) = REGULATION_CHECKPOINTS
                        .iter()
                        .find(|(pair, _, _)| *pair == index + 1)
                {
                    ensure!(
                        list(&view, "/events")?.iter().rev().take(2).any(|event| {
                            event["event"] == "glove_cancelled"
                                && event["seat"] == "san_francisco"
                                && event["threat"]["hit"] == hit
                                && event["chosen"] == false
                        }),
                        "Pair {} must end with SF's automatic Glove cancellation of {hit}",
                        index + 1
                    );
                    publish(
                        &root.join("regulation.tmp"),
                        &root.join(name),
                        &fs::read(&save)?,
                    )?;
                }
            }
        }
        choose(&mut seats[1], Target::Choice("decline-visitor-save"))?
    };
    let [visitor, home] = case.runs;
    ensure!(
        *at(&last_game, "/final_runs")? == json!(case.runs)
            && *at(&last_game, "/standing/wins")? == json!([1, 0]),
        "The genuine game-one result must be SF {visitor}–{home}"
    );
    let start = fs::read(&save)?;
    // Each choice as Python's `json.dumps(choices, indent=2)` lists it.
    let mut choices = Vec::new();
    let mut commit = |seat: &mut ManagerSeat, team: Team, name: &str, eligible: Option<Value>| {
        let view = choose(seat, Target::Choice(name))?;
        let mut members = vec![
            ("seat", json!(team.name())),
            ("name", json!(name)),
            ("save_digest", json!(digest(&save)?)),
        ];
        members.extend(eligible.map(|eligible| ("eligible", eligible)));
        let entry = python_indented(&members)?;
        choices.push(format!("  {}", entry.trim_end().replace('\n', "\n  ")));
        anyhow::Ok(view)
    };
    let order = commit(&mut seats[0], Team::Sf, "open-buy-round", None)?;
    ensure!(
        *at(&order, "/balances")? == json!(case.revenue),
        "The earned balances must be {:?}",
        case.revenue
    );
    let first = format!("buy-first-{}", case.first.name());
    commit(&mut seats[0], Team::Sf, &first, None)?;
    let mut done = Value::Null;
    for (team, signings) in &case.purchases {
        let seat = &mut seats[team.index()];
        for Signing {
            identity,
            price,
            refill,
            demotion,
            eligible: count,
        } in *signings
        {
            let market = choose(seat, Target::Component("inspect-slot-5"))?;
            let offer = at(&market, "/offers/4")?;
            let card = at(offer, "/player/card")?;
            ensure!(
                *at(card, "/identity")? == *identity && *at(offer, "/cost")? == *price,
                "Slot five must offer {identity} for ${price}"
            );
            let sign = format!("sign-5-{}", plain(at(card, "/instance")?));
            let pending = commit(seat, *team, &sign, None)?;
            ensure!(
                *at(&pending, "/offers/4/player/card/identity")? == *refill,
                "The same slot must refill with {refill}"
            );
            let eligible = list(&pending, "/decision/eligible")?;
            let latest = || last(&pending, "/decision/eligible");
            ensure!(
                eligible.len() == *count && *at(latest()?, "/identity")? == *demotion,
                "The last of {count} eligible players must be {demotion}"
            );
            choose(seat, Target::Component(&format!("inspect-{demotion}")))?;
            let demote = format!("demote-{demotion}-{}", plain(at(latest()?, "/instance")?));
            commit(seat, *team, &demote, Some(Value::Array(eligible.clone())))?;
        }
        done = commit(seat, *team, "pass", None)?;
    }
    ensure!(
        *at(&done, "/balances")? == json!([0, 0])
            && each(&done, "/rosters", "/active")? == json!([15, 15])
            && *at(&done, "/next_game/home")? == case.host,
        "Buying must end with {} hosting, expired balances and two fifteen-player rosters",
        case.host
    );
    quit_all(seats.into())?;
    let choices = format!("[\n{}\n]\n", choices.join(",\n"));
    fs::write(root.join(CHOICES), choices)?;
    write_save_checkpoint(root, &start, None)
}

/// The latest `after-NN.json` in `source` and its step, which must match that manager
/// choice's save; none without one.
fn return_point(source: Option<&Path>, choices: &[Value]) -> Result<(usize, Vec<u8>)> {
    let mut latest = None;
    let entries = source.and_then(|source| fs::read_dir(source).ok());
    for entry in entries.into_iter().flatten() {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let step = name
            .strip_prefix("after-")
            .and_then(|n| n.strip_suffix(".json"));
        if let Some(step) = step {
            latest = latest.max(Some((step.parse::<usize>()?, path)));
        }
    }
    let Some((step, checkpoint)) = latest else {
        return Ok((0, Vec::new()));
    };
    let matches = || -> Result<bool> {
        Ok(digest(&checkpoint)? == text(&choices[step - 1], "/save_digest")?)
    };
    ensure!(
        (1..=choices.len()).contains(&step) && matches()?,
        "Desktop checkpoint {} does not match the manager choice at step {step}",
        checkpoint.display()
    );
    Ok((step, fs::read(checkpoint)?))
}

/// Keep `save` as `after-NN.json` in `root`, written whole before it appears.
fn record_step(root: &Path, step: usize, save: &Path) -> Result<()> {
    let path = |suffix| root.join(format!("after-{step:02}.{suffix}"));
    publish(&path("tmp"), &path("json"), &fs::read(save)?)
}

/// A Python lambda as a part: `ready` fails unless it holds.
fn ready(holds: bool) -> Option<&'static str> {
    (!holds).then_some("ready")
}

/// `seat`'s window on `save` launched with `mode`, its log `label.log` and its
/// captures under `root`, at `size`: Python's `open_extra_window`.
fn open<'a>(
    run: &Run,
    root: &'a Path,
    (save, mode): (&Path, &[&str]),
    (seat, label): (&str, &str),
    size: (u32, u32),
) -> Result<Window<'a>> {
    let (width, height) = size;
    let description = format!("actual {width} × {height} {seat} client");
    Window::open(
        run,
        root,
        (save, mode),
        seat,
        label,
        (size, 0),
        &description,
    )
}

/// Replay each manager choice after the verified step of `previous`, in the window of
/// the choosing seat on a copy of the checkpoint's start under `root`, then the
/// completed Buy Round; after the extras, reopen each Dugout in both windows.
fn desktop(
    run: &Run,
    root: &Path,
    size: (u32, u32),
    manager_root: &Path,
    previous: Option<&Path>,
    case: &Earned,
) -> Result<()> {
    let choices: Value = serde_json::from_str(&fs::read_to_string(manager_root.join(CHOICES))?)?;
    let choices = array(&choices, "choices")?;
    let checkpoint = read_save_checkpoint(manager_root, false)?;
    let reached = match choices.last() {
        Some(choice) => {
            text(choice, "/save_digest")? == digest(&manager_root.join("managers.json"))?
        }
        None => false,
    };
    ensure!(
        reached,
        "The manager trace must reach the completed Buy Round"
    );
    let mut first_demotion = None;
    for (index, choice) in choices.iter().enumerate() {
        if text(choice, "/name")?.starts_with("demote-") {
            first_demotion = Some(index + 1);
            break;
        }
    }
    let first_demotion = first_demotion.context("The manager trace must include a demotion")?;
    let (completed, resumed) = return_point(previous, choices)?;
    let start = if completed > 0 {
        &resumed
    } else {
        &checkpoint.pending
    };
    let save = desktop_save(root, start)?;
    let (width, height) = size;
    if completed > 0 {
        record_step(root, completed, &save)?;
        println!("Resuming {width}x{height} after verified step {completed}");
    }
    let scale = scale(size);
    let mut window: Option<(&str, Window)> = None;
    let mut before_commit: Option<RgbImage> = None;
    let mut step = completed;
    for entry in &choices[completed..] {
        step += 1;
        let (seat, name) = (text(entry, "/seat")?, text(entry, "/name")?);
        let eligible = match entry.get("eligible") {
            Some(eligible) => array(eligible, "eligible")?.len(),
            None => 0,
        };
        // Reopen at the first pending demotion before making its choice.
        if window.as_ref().is_none_or(|(open, _)| *open != seat) || step == first_demotion {
            if let Some((_, closing)) = window.take() {
                closing.desktop.close()?;
            }
            before_commit = None;
            let session = format!("{step:02}-{seat}");
            fs::create_dir(root.join(&session))?;
            let label = format!("{session}/{seat}");
            window = Some((seat, open(run, root, (&save, &[]), (seat, &label), size)?));
        }
        let (_, current) = window.as_ref().context("No window for the choice")?;
        current.desktop.move_pointer(REST)?;
        let prefix = format!("{step:02}-");
        let prior = before_commit.take();
        let shot = |label: &str, parts, before: Option<&RgbImage>| match before {
            Some(before) => current.capture_from(&format!("{prefix}{label}"), parts, before),
            // Exempt: first render of a fresh, reopened, or resumed window.
            None => current.capture(&format!("{prefix}{label}"), parts),
        };
        let before = digest(&save)?;
        let target = if name == "open-buy-round" {
            shot("final-scorebook", FINAL_SCOREBOOK, prior.as_ref())?;
            design_point(size, 1550.0, 925.0)
        } else if name == "buy-first-sf" {
            contributors(current, &prefix, prior.as_ref())?
        } else if name == "buy-first-ny" {
            let page = shot("itemized-revenue", CHOOSER_READY, prior.as_ref())?;
            let [_, ny] = chooser_buttons(&page).context("The chooser lost its buttons")?;
            (ny, point(size, 0.0, 0.80).1)
        } else if name.starts_with("sign-") {
            signing(current, &prefix, &save, name, case.extras, prior.as_ref())?
        } else if name.starts_with("demote-") {
            demotion(current, &prefix, scale, eligible, prior.as_ref())?
        } else {
            ensure!(name == "pass", "Unexpected earned Buy Round choice {name}");
            let frame = shot("finish-buying", FINISH_BUTTONS, prior.as_ref())?;
            finish_buttons(&frame, scale)[0]
        };
        ensure!(
            digest(&save)? == before,
            "Preparing {name} changed the committed save"
        );
        before_commit = Some(current.desktop.frame(size)?);
        current.desktop.click(target, 1)?;
        let expected = text(entry, "/save_digest")?;
        let commits = format!("{} commits {name}", seat.to_uppercase());
        wait::for_digest(&save, expected, &commits)?;
        if case.extras && step == first_demotion {
            if let Some((_, closing)) = window.take() {
                closing.desktop.close()?;
            }
            before_commit = None;
            let session = root.join("recovery");
            fs::create_dir(&session)?;
            let recovered = session.join("desktop.json");
            let source = save.display().to_string();
            let mode = ["--recover-from", source.as_str()];
            let recovery = open(run, &session, (&recovered, &mode), (seat, seat), size)?;
            ensure!(
                digest(&recovered)? == before,
                "Recovery must restore the pending demotion"
            );
            // Exempt: first render of a fresh recovery window (`None`).
            let target = demotion(&recovery, "", scale, eligible, None)?;
            recovery.desktop.click(target, 1)?;
            wait::wait_for("recovered demotion matches", TIMEOUT, || {
                Ok((fs::read(&recovered)? == fs::read(&save)?).then_some(()))
            })?;
            ensure!(
                digest(&save)? == expected,
                "Recovery changed the source save"
            );
            recovery.desktop.close()?;
        }
        if step < choices.len() {
            record_step(root, step, &save)?;
        }
    }
    if let Some((_, current)) = window {
        let name = format!("{step:02}-completed-buy-round");
        match before_commit.as_ref() {
            Some(prior) => current.capture_from(&name, COMPLETED_BUY_ROUND, prior)?,
            // Exempt: first render of a reopened or resumed window.
            None => current.capture(&name, COMPLETED_BUY_ROUND)?,
        };
        current.desktop.close()?;
    }
    ensure!(
        fs::read(&save)? == checkpoint.committed,
        "The completed desktop Buy Round must match the manager save"
    );
    if completed < choices.len() {
        record_step(root, choices.len(), &save)?;
    }
    if case.extras {
        reopen(run, root, size, &save, &checkpoint.committed)?;
    }
    Ok(())
}

/// SF chooses the first buyer: the itemized revenue, the last contributor's reading
/// and Escape dismissing it. Returns where to press NY's button.
fn contributors(window: &Window, prefix: &str, before: Option<&RgbImage>) -> Result<(i64, i64)> {
    let name = format!("{prefix}itemized-revenue");
    let rest = match before {
        Some(before) => window.capture_from(&name, ORDER_BUTTONS, before)?,
        // Exempt: first render of a reopened or resumed window.
        None => window.capture(&name, ORDER_BUTTONS)?,
    };
    let (left, top) = point(window.size, 0.68, 0.73);
    let reading = (left as u32, top as u32, left as u32 + 20, top as u32 + 20);
    let desktop = &window.desktop;
    window.take_after(
        &format!("{prefix}last-contributor"),
        || desktop.move_pointer(point(window.size, 0.862, 0.84)),
        |image| {
            let shown = more_colours_than(image, (left, top), (left + 20, top + 20), 12);
            ready(shown && !same_within(&rest, image, reading))
        },
    )?;
    window.take_after(
        &format!("{prefix}contributor-dismissed"),
        || desktop.key(&["--window", &desktop.window.to_string(), "Escape"]),
        |image| ready(same_within(&rest, image, reading)),
    )?;
    order_buttons(&rest).context("The itemized revenue lost its order buttons")
}

/// The Buy Row and, in the regulation case while NY holds $4, the unaffordable third
/// offer's help without a Sign action, then the affordable face `name` signs. Returns
/// where to press its Sign action.
fn signing(
    window: &Window,
    prefix: &str,
    save: &Path,
    name: &str,
    extras: bool,
    before: Option<&RgbImage>,
) -> Result<(i64, i64)> {
    let scale = scale(window.size);
    let buy_row = format!("{prefix}buy-row");
    let market = match before {
        Some(before) => window.capture_from(&buy_row, BUY_ROW, before)?,
        // Exempt: first render of a fresh, reopened, or resumed window.
        None => window.capture(&buy_row, BUY_ROW)?,
    };
    let offers = card_boxes(&market).context("The Buy Row lost its faces")?;
    let action = move |image: &RgbImage, face| annotation(image, face, scale, GOLD, Band::ACTION);
    if !extras && *at(&position(save)?, "/balances/1")? == 4 {
        let pricey = offers[2];
        window.take_after(
            &format!("{prefix}unaffordable"),
            || window.desktop.move_pointer(pricey.center()),
            |image| {
                let help = annotation(image, pricey, scale, PAPER, Band::HELP);
                ready(help.is_some() && action(image, pricey).is_none())
            },
        )?;
    }
    let slot: usize = name.split('-').nth(1).unwrap_or_default().parse()?;
    let face = offers[slot - 1];
    let frame = window.take_after(
        &format!("{prefix}affordable-signing"),
        || window.desktop.move_pointer(face.center()),
        |image| ready(action(image, face).is_some()),
    )?;
    action(&frame, face).context("The Sign action vanished")
}

/// Read the demotion of the last of `count` eligible players, and of the upper face
/// above it when they wrap past eight, with all six market faces kept. Returns where
/// to press its Send to Minors action, the pointer already on the path there.
fn demotion(
    window: &Window,
    prefix: &str,
    scale: f64,
    count: usize,
    before: Option<&RgbImage>,
) -> Result<(i64, i64)> {
    let desktop = &window.desktop;
    desktop.move_pointer(REST)?;
    let label = format!("{count}-eligible-and-six-offers");
    let rest = match before {
        Some(before) => window.take_from(&format!("{prefix}{label}"), before, |image| {
            ready(eligible_and_offers(image, count))
        })?,
        // Exempt: first render of a reopened, resumed, or recovery window.
        None => window.take(&format!("{prefix}{label}"), |image| {
            ready(eligible_and_offers(image, count))
        })?,
    };
    let faces = demotion_faces(&rest, count).context("The eligible faces vanished")?;
    let offers = secondary_offer_faces(&rest, count > 6).context("The offers vanished")?;
    let highlight = |image: &RgbImage, face: FaceBox| {
        let rows = face.top - round(3.0 * scale)..face.top + round(5.0 * scale);
        rows.into_iter()
            .any(|y| pixel(image, (face.center_x(), y)) == Some(GOLD))
    };
    let action = |image: &RgbImage, face| annotation(image, face, scale, GOLD, Band::DEMOTION);
    let active = |image: &RgbImage, face| highlight(image, face) && action(image, face).is_some();
    let focus = |label: &str, face: FaceBox| -> Result<RgbImage> {
        ensure!(
            !active(&rest, face),
            "An idle frame must fail the demotion hover check"
        );
        let shown = window.take_after(
            &format!("{prefix}{label}"),
            || desktop.move_pointer(face.center()),
            |image| ready(active(image, face)),
        )?;
        ensure!(
            offers
                .iter()
                .all(|offer| same_within(&rest, &shown, offer.bounds())),
            "Reading the demotion must leave all six market faces visible"
        );
        Ok(shown)
    };
    let face = *faces.last().context("No eligible face")?;
    if count > 8 {
        let upper = faces[count - 9];
        let shown = focus("upper-demotion-highlighted", upper)?;
        ensure!(
            same_within(&rest, &shown, face.bounds()),
            "An upper-row action obscures the corresponding lower-row face"
        );
        window.take_after(
            &format!("{prefix}upper-demotion-dismissed"),
            || desktop.move_pointer(REST),
            |image| ready(!highlight(image, upper)),
        )?;
    }
    let shown = focus("last-eligible-highlighted", face)?;
    let target = action(&shown, face).context("The demotion action vanished")?;
    // Exempt: travelling onto the pointer bridge expects the demotion action to stay
    // open without changing state.
    desktop.move_pointer((target.0, face.bottom + round(6.0 * scale)))?;
    window.take(&format!("{prefix}pointer-path"), |image| {
        ready(active(image, face))
    })?;
    Ok(target)
}

/// After the extras, each seat reopens the completed save and reads both Dugouts,
/// which hold the In Play survivors, without changing it.
fn reopen(run: &Run, root: &Path, size: (u32, u32), save: &Path, completed: &[u8]) -> Result<()> {
    let mut counts = Vec::new();
    for club in list(&position(save)?, "/clubs")? {
        counts.push(list(club, "/dugout")?.len());
    }
    ensure!(
        counts == [14, 11],
        "Both reopened Dugouts must contain the expected In Play survivors"
    );
    for seat in TEAMS.map(Team::name) {
        let session = root.join(format!("reopened-{seat}"));
        fs::create_dir(&session)?;
        let window = open(run, &session, (save, &[]), (seat, seat), size)?;
        // Exempt: first render of a reopened window.
        window.capture("completed", COMPLETED_PAGE)?;
        for ((club, x), count) in TEAMS.into_iter().zip([0.175, 0.825]).zip(&counts) {
            let dugout = format!("{}-dugout", club.name());
            window.take_after(
                &dugout,
                || window.desktop.click(point(size, x, 0.724), 1),
                |image| ready(dugout_page(image, *count)),
            )?;
            window.capture_after(&format!("after-{dugout}"), COMPLETED_PAGE, || {
                window.desktop.click(point(size, 0.5, 0.87), 1)
            })?;
        }
        ensure!(
            fs::read(save)? == completed,
            "Reopening or reading the Dugouts changed the completed save"
        );
        window.desktop.close()?;
    }
    Ok(())
}

/// The gold order buttons on the itemized revenue: where to press the first of the two
/// on the first row in the bottom tenth that shows exactly two.
fn order_buttons(image: &RgbImage) -> Option<(i64, i64)> {
    let (width, height) = image.dimensions();
    let scale = scale(image.dimensions());
    let rows = round(f64::from(height) * 0.91)..round(f64::from(height) * 0.985);
    let step = usize::try_from(round(2.0 * scale).max(1)).unwrap_or(1);
    rows.step_by(step).find_map(|y| {
        let minimum = round(f64::from(width) * 0.075);
        let half = (i64::from(width) / 2, i64::from(width));
        let spans = row_runs(image, y, GOLD, minimum, Some(half));
        (spans.len() == 2).then(|| ((spans[0].0 + spans[0].1) / 2, y + round(12.0 * scale)))
    })
}

/// `count` eligible faces above the six replenished offers.
fn eligible_and_offers(image: &RgbImage, count: usize) -> bool {
    demotion_faces(image, count).is_some() && secondary_offer_faces(image, count > 6).is_some()
}

/// A reopened Dugout showing `count` tiles on its paper.
fn dugout_page(image: &RgbImage, count: usize) -> bool {
    let size = image.dimensions();
    let (_, y) = point(size, 0.0, 0.34);
    let tiles = row_runs(image, y, PANEL, i64::from(size.0) / 35, None);
    pixel(image, point(size, 0.40, 0.85)) == Some(DUGOUT_PAPER) && tiles.len() == count
}

/// The panel at `(x, 0.26)` of the frame.
fn panel_at(image: &RgbImage, x: f64) -> bool {
    pixel(image, point(image.dimensions(), x, 0.26)) == Some(PANEL)
}

/// `final-scorebook`: the Scorebook's paper at match-study (1142, 835).
pub const FINAL_SCOREBOOK: &[Part] = &[("ready", |image| {
    study_pixel(image, 1142.0, 835.0) == Some(CONTROL_PAPER)
})];
/// SF's `itemized-revenue`: the two gold order buttons.
pub const ORDER_BUTTONS: &[Part] = &[("ready", |image| order_buttons(image).is_some())];
/// `buy-row`: the six offers, with the first-buyer chooser's buttons gone. A frame
/// drawn with the Buy Row above and the chooser still below passes [`CARD_BOXES`],
/// which reads only the upper rows (#163). The buttons stand at the foot after the
/// extras ([`order_buttons`]) and higher in regulation ([`chooser_buttons`]).
pub const BUY_ROW: &[Part] = &[
    CARD_BOXES[0],
    ("first-buyer buttons gone", |image| {
        order_buttons(image).is_none() && chooser_buttons(image).is_none()
    }),
];
/// `<count>-eligible-and-six-offers` for each count the cases reach.
pub const ELIGIBLE_AND_OFFERS: [&[Part]; 4] = [
    &[("ready", |image| eligible_and_offers(image, 5))],
    &[("ready", |image| eligible_and_offers(image, 6))],
    &[("ready", |image| eligible_and_offers(image, 11))],
    &[("ready", |image| eligible_and_offers(image, 14))],
];
/// `completed-buy-round`: the panel at the left.
pub const COMPLETED_BUY_ROUND: &[Part] = &[("ready", |image| panel_at(image, 0.04))];
/// A reopened completed Buy Round: the panel at both sides.
pub const COMPLETED_PAGE: &[Part] = &[("ready", |image| {
    panel_at(image, 0.04) && panel_at(image, 0.96)
})];
/// `sf-dugout` and `ny-dugout` after the extras: 14 and 11 tiles.
pub const DUGOUT_PAGES: [&[Part]; 2] = [
    &[("ready", |image| dugout_page(image, 14))],
    &[("ready", |image| dugout_page(image, 11))],
];
