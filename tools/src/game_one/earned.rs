//! `--earned-buy-round` and `--earned-buy-round-after-extras`: the Buy Round that
//! seed 53's regulation earns, and the one after seed 61's 16–14 finish, through
//! both manager seats and then the desktop, choice by choice, with resume, the
//! first demotion reopened (and, after the extras, recovered) and the Scorebook.
//!
//! Ported from `scripts/native_game_one.py`'s `earned_buy_managers`,
//! `earned_demotion` and `earned_buy_desktop`, which define what is checked. Each
//! Python lambda is one part, `ready`.
use super::{
    CHOICES, Checkpoint, Late, STARTUP_TIMEOUT, TEAMS, TITLE, activate, client, desktop_save, each,
    late_extra_managers, read_save_checkpoint, restore_save_checkpoint, write_save_checkpoint,
};
use crate::{
    buy_round::{Run, Team, array, at, last, list, plain, position, quit_all, text},
    checks::{CONTROL_PAPER, GOLD, Part, first_failure, more_colours_than, pixel, point, round},
    checks::{design_point, same_within, scale},
    desktop::Desktop,
    glove::study_pixel,
    market::{Band, CARD_BOXES, FaceBox, PAPER, annotation, card_boxes, row_runs},
    order::CHOOSER_READY,
    seat::{ManagerSeat, Target, Transcript, python_indented},
    signing::{FINISH_BUTTONS, demotion_faces, finish_buttons, secondary_offer_faces_below},
    wait::{self, TIMEOUT},
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use unfolded_dev_tools::digest;

/// The panel of the completed Buy Round and of each reopened Dugout's tiles.
const PANEL: [u8; 3] = [36, 60, 64];
/// Where the pointer rests between readings.
const REST: (i64, i64) = (8, 10);

/// One signing: the Free Agent slot five offers and its price, the slot's refill, the
/// player demoted for it and how many players were eligible.
type Signing = (&'static str, u64, &'static str, &'static str, usize);

/// What a case's game earns: the final runs and revenue, the next game's host, the
/// first buyer, and each team's signings in buying order.
struct Earned {
    runs: [u64; 2],
    revenue: [u64; 2],
    host: &'static str,
    first: Team,
    purchases: [(Team, &'static [Signing]); 2],
}

const REGULATION: Earned = Earned {
    runs: [4, 3],
    revenue: [7, 8],
    host: "new_york",
    first: Team::Ny,
    purchases: [
        (
            Team::Ny,
            &[
                ("FA-114", 4, "FA-065", "ST-055", 6),
                ("FA-065", 4, "FA-103", "ST-058", 5),
            ],
        ),
        (Team::Sf, &[]),
    ],
};

const AFTER_EXTRAS: Earned = Earned {
    runs: [16, 14],
    revenue: [18, 19],
    host: "san_francisco",
    first: Team::Sf,
    purchases: [
        (Team::Sf, &[("FA-104", 6, "FA-096", "ST-015", 14)]),
        (Team::Ny, &[("FA-096", 4, "FA-115", "ST-058", 11)]),
    ],
};

/// The case's manager checkpoint, fresh or copied from `earlier`, then the desktop at
/// `size`, resuming after `earlier`'s last verified step at that size.
pub(super) fn buy_round(
    run: &Run,
    earlier: Option<&Path>,
    after_extras: bool,
    size: (u32, u32),
) -> Result<()> {
    let case = if after_extras {
        "earned-buy-round-after-extras"
    } else {
        "earned-buy-round"
    };
    let checkpoint = run.evidence.join(case);
    let previous = match earlier {
        Some(earlier) => {
            restore_save_checkpoint(&earlier.join(case), &checkpoint, false, true)?;
            Some(client(earlier, size))
        }
        None => {
            managers(run, &checkpoint, after_extras)?;
            None
        }
    };
    let root = client(&run.evidence, size);
    desktop(
        run,
        &root,
        size,
        &checkpoint,
        previous.as_deref(),
        after_extras,
    )
}

/// Python's game-one `choose`: activate `target`, then the observation that follows.
fn choose(seat: &mut ManagerSeat, target: Target<&str>) -> Result<Value> {
    Ok(at(&activate(seat, target)?, "/observation")?.clone())
}

/// The earned game through both seats under `root`, then its Buy Round: both signings,
/// refills and demotions, and the passes. Writes `choices.json` and a checkpoint that
/// starts before `open-buy-round` and ends at the completed Buy Round.
fn managers(run: &Run, root: &Path, after_extras: bool) -> Result<()> {
    fs::create_dir(root)?;
    let save = root.join("managers.json");
    if after_extras {
        let extras = root.join("extra-innings");
        fs::create_dir(&extras)?;
        late_extra_managers(run, &extras, Late::Finish)?;
        fs::write(&save, fs::read(extras.join("managers.json"))?)?;
    }
    let transcript = Transcript::create(&root.join("seats.jsonl"))?;
    let seed: &[&str] = if after_extras { &[] } else { &["--seed", "53"] };
    let mut seats = [
        run.open_seat_in(seed, &transcript, root, &save, "sf")?,
        run.open_seat_in(&[], &transcript, root, &save, "ny")?,
    ];
    let earned = if after_extras {
        AFTER_EXTRAS
    } else {
        REGULATION
    };
    let last_game = if after_extras {
        at(&seats[0].observe()?, "/observation")?.clone()
    } else {
        for seat in &mut seats {
            choose(seat, Target::Choice("keep-six"))?;
        }
        for (ny, sf) in [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)] {
            for (team, serial) in [(Team::Ny, ny), (Team::Sf, sf)] {
                let seat = &mut seats[team.index()];
                let view = seat.play(&format!("ST-{serial:03}"), choose)?;
                if at(&view, "/decision")?.get("decision") == Some(&json!("glove")) {
                    choose(seat, Target::Component("glove-hit-box-1"))?;
                    choose(seat, Target::Choice("commit-glove-target"))?;
                }
            }
        }
        choose(&mut seats[1], Target::Choice("decline-visitor-save"))?
    };
    let [visitor, home] = earned.runs;
    ensure!(
        *at(&last_game, "/final_runs")? == json!(earned.runs)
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
        *at(&order, "/balances")? == json!(earned.revenue),
        "The earned balances must be {:?}",
        earned.revenue
    );
    let first = format!("buy-first-{}", earned.first.name());
    commit(&mut seats[0], Team::Sf, &first, None)?;
    let mut done = Value::Null;
    for (team, signings) in earned.purchases {
        let seat = &mut seats[team.index()];
        for &(identity, price, refill, demotion, count) in signings {
            let market = choose(seat, Target::Component("inspect-slot-5"))?;
            let offer = at(&market, "/offers/4")?;
            let card = at(offer, "/player/card")?;
            ensure!(
                *at(card, "/identity")? == identity && *at(offer, "/cost")? == price,
                "Slot five must offer {identity} for ${price}"
            );
            let sign = format!("sign-5-{}", plain(at(card, "/instance")?));
            let pending = commit(seat, team, &sign, None)?;
            ensure!(
                *at(&pending, "/offers/4/player/card/identity")? == refill,
                "The same slot must refill with {refill}"
            );
            let eligible = list(&pending, "/decision/eligible")?;
            ensure!(
                eligible.len() == count
                    && *at(last(&pending, "/decision/eligible")?, "/identity")? == demotion,
                "The last of {count} eligible players must be {demotion}"
            );
            let instance = plain(at(last(&pending, "/decision/eligible")?, "/instance")?);
            choose(seat, Target::Component(&format!("inspect-{demotion}")))?;
            let demote = format!("demote-{demotion}-{instance}");
            commit(seat, team, &demote, Some(Value::Array(eligible.clone())))?;
        }
        done = commit(seat, team, "pass", None)?;
    }
    ensure!(
        *at(&done, "/balances")? == json!([0, 0])
            && each(&done, "/rosters", "/active")? == json!([15, 15])
            && *at(&done, "/next_game/home")? == earned.host,
        "Buying must end with {} hosting, expired balances and two fifteen-player rosters",
        earned.host
    );
    quit_all(seats.into())?;
    let choices = format!("[\n{}\n]\n", choices.join(",\n"));
    fs::write(root.join(CHOICES), choices)?;
    let (glove, committed) = (None, Vec::new());
    let pending = start;
    write_save_checkpoint(
        root,
        &Checkpoint {
            pending,
            glove,
            committed,
        },
    )
}

/// The latest `after-NN.json` in `source` and its step, which must match that manager
/// choice's save; none without one.
fn return_point(source: Option<&Path>, choices: &[Value]) -> Result<(usize, Option<PathBuf>)> {
    let mut latest = None;
    for entry in source
        .and_then(|source| fs::read_dir(source).ok())
        .into_iter()
        .flatten()
    {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Some(step) = name
            .strip_prefix("after-")
            .and_then(|n| n.strip_suffix(".json"))
        {
            let step: usize = step.parse()?;
            latest = latest.max(Some((step, path)));
        }
    }
    let Some((step, checkpoint)) = latest else {
        return Ok((0, None));
    };
    let matches = || -> Result<bool> {
        Ok(digest(&checkpoint)? == text(&choices[step - 1], "/save_digest")?)
    };
    ensure!(
        (1..=choices.len()).contains(&step) && matches()?,
        "Desktop checkpoint {} does not match the manager choice at step {step}",
        checkpoint.display()
    );
    Ok((step, Some(checkpoint)))
}

/// Keep `save` as `after-NN.json` in `root`, written whole before it appears.
fn record_step(root: &Path, step: usize, save: &Path) -> Result<()> {
    let temporary = root.join(format!("after-{step:02}.tmp"));
    fs::write(&temporary, fs::read(save)?)?;
    Ok(fs::rename(
        temporary,
        root.join(format!("after-{step:02}.json")),
    )?)
}

/// `team`'s window on `save`, launched with `mode`, its log in `session`, at `size`.
fn open(
    run: &Run,
    session: &Path,
    save: &Path,
    team: Team,
    size: (u32, u32),
    mode: &[&str],
) -> Result<Desktop> {
    let log = session.join(format!("{}.log", team.name()));
    let launch = run.game(mode, TITLE, save, &log).seat(team.name());
    let desktop = Desktop::launch(launch.origin((0, 0)).startup(STARTUP_TIMEOUT))?;
    let (width, height) = size;
    let description = format!("actual {width} × {height} {} client", team.name());
    desktop.resize_to(size, Some((0, 0)), &description)?;
    Ok(desktop)
}

/// A window's captures, each `<dir>/<prefix><label>.png`.
struct Shots<'a> {
    desktop: &'a Desktop,
    size: (u32, u32),
    dir: PathBuf,
    prefix: String,
}

impl Shots<'_> {
    /// Capture until `check` finds no failing part.
    fn take(
        &self,
        label: &str,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        let path = self.dir.join(format!("{}{label}.png", self.prefix));
        self.desktop.capture_until(self.size, &path, check)
    }
}

/// A Python lambda as a part: `ready` fails unless it holds.
fn ready(holds: bool) -> Option<&'static str> {
    (!holds).then_some("ready")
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
    after_extras: bool,
) -> Result<()> {
    let choices: Value = serde_json::from_str(&fs::read_to_string(manager_root.join(CHOICES))?)?;
    let choices = array(&choices, "choices")?;
    let Checkpoint {
        pending: start,
        committed: completed_save,
        ..
    } = read_save_checkpoint(manager_root, false)?;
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
    let (completed, checkpoint) = return_point(previous, choices)?;
    let save = desktop_save(root, &checkpoint.map_or(Ok(start), fs::read)?)?;
    let (width, height) = size;
    if completed > 0 {
        record_step(root, completed, &save)?;
        println!("Resuming {width}x{height} after verified step {completed}");
    }
    let scale = scale(size);
    let mut window: Option<(Team, Desktop)> = None;
    let mut step = completed;
    for entry in &choices[completed..] {
        step += 1;
        let name = text(entry, "/name")?;
        let expected = text(entry, "/save_digest")?;
        let team = match text(entry, "/seat")? {
            "sf" => Team::Sf,
            "ny" => Team::Ny,
            seat => bail!("No seat {seat}"),
        };
        let eligible = match entry.get("eligible") {
            Some(eligible) => array(eligible, "eligible")?.len(),
            None => 0,
        };
        // Reopen at the first pending demotion before making its choice.
        if window.as_ref().is_none_or(|(seat, _)| *seat != team) || step == first_demotion {
            if let Some((_, closing)) = window.take() {
                closing.close()?;
            }
            let session = root.join(format!("{step:02}-{}", team.name()));
            fs::create_dir(&session)?;
            window = Some((team, open(run, &session, &save, team, size, &[])?));
        }
        let Some((_, desktop)) = &window else {
            unreachable!("a window opens for every choice");
        };
        desktop.move_pointer(REST)?;
        let shots = Shots {
            desktop,
            size,
            dir: root.to_owned(),
            prefix: format!("{step:02}-"),
        };
        let before = digest(&save)?;
        let target = if name == "open-buy-round" {
            shots.take("final-scorebook", |image| {
                first_failure(FINAL_SCOREBOOK, image)
            })?;
            design_point(size, 1550.0, 925.0)
        } else if name == "buy-first-sf" {
            contributors(&shots)?
        } else if name == "buy-first-ny" {
            shots.take("itemized-revenue", |image| {
                first_failure(CHOOSER_READY, image)
            })?;
            point(size, 0.92, 0.80)
        } else if name.starts_with("sign-") {
            signing(&shots, &save, name, after_extras)?
        } else if name.starts_with("demote-") {
            demotion(&shots, scale, eligible)?
        } else {
            ensure!(name == "pass", "Unexpected earned Buy Round choice {name}");
            let frame = shots.take("finish-buying", |image| {
                first_failure(FINISH_BUTTONS, image)
            })?;
            finish_buttons(&frame, scale)[0]
        };
        ensure!(
            digest(&save)? == before,
            "Preparing {name} changed the committed save"
        );
        desktop.click(target, 1)?;
        let seat = team.name().to_uppercase();
        wait::for_digest(&save, expected, &format!("{seat} commits {name}"))?;
        if after_extras && step == first_demotion {
            if let Some((_, closing)) = window.take() {
                closing.close()?;
            }
            let session = root.join("recovery");
            fs::create_dir(&session)?;
            let recovered = session.join("desktop.json");
            let source = save.display().to_string();
            let mode = ["--recover-from", source.as_str()];
            let desktop = open(run, &session, &recovered, team, size, &mode)?;
            ensure!(
                digest(&recovered)? == before,
                "Recovery must restore the pending demotion"
            );
            let shots = Shots {
                desktop: &desktop,
                size,
                dir: session,
                prefix: String::new(),
            };
            let target = demotion(&shots, scale, eligible)?;
            desktop.click(target, 1)?;
            wait::wait_for("recovered demotion matches", TIMEOUT, || {
                Ok((fs::read(&recovered)? == fs::read(&save)?).then_some(()))
            })?;
            ensure!(
                digest(&save)? == expected,
                "Recovery changed the source save"
            );
            desktop.close()?;
        }
        if step < choices.len() {
            record_step(root, step, &save)?;
        }
    }
    if let Some((_, desktop)) = window {
        let path = root.join(format!("{step:02}-completed-buy-round.png"));
        desktop.capture_until(size, &path, |image| {
            first_failure(COMPLETED_BUY_ROUND, image)
        })?;
        desktop.close()?;
    }
    ensure!(
        fs::read(&save)? == completed_save,
        "The completed desktop Buy Round must match the manager save"
    );
    if completed < choices.len() {
        record_step(root, choices.len(), &save)?;
    }
    if after_extras {
        reopen(run, root, size, &save, &completed_save)?;
    }
    Ok(())
}

/// SF chooses the first buyer: the itemized revenue, the last contributor's reading
/// and Escape dismissing it. Returns where to press NY's button.
fn contributors(shots: &Shots) -> Result<(i64, i64)> {
    let rest = shots.take("itemized-revenue", |image| {
        first_failure(ORDER_BUTTONS, image)
    })?;
    let (left, top) = point(shots.size, 0.68, 0.73);
    let reading = (left as u32, top as u32, left as u32 + 20, top as u32 + 20);
    shots.desktop.move_pointer(point(shots.size, 0.862, 0.84))?;
    shots.take("last-contributor", |image| {
        let shown = more_colours_than(image, (left, top), (left + 20, top + 20), 12);
        ready(shown && !same_within(&rest, image, reading))
    })?;
    let window = shots.desktop.window.to_string();
    shots.desktop.key(&["--window", &window, "Escape"])?;
    shots.take("contributor-dismissed", |image| {
        ready(same_within(&rest, image, reading))
    })?;
    order_buttons(&rest).context("The itemized revenue lost its order buttons")
}

/// The Buy Row and, in the regulation case while NY holds $4, the unaffordable third
/// offer's help without a Sign action, then the affordable face `name` signs. Returns
/// where to press its Sign action.
fn signing(shots: &Shots, save: &Path, name: &str, after_extras: bool) -> Result<(i64, i64)> {
    let scale = scale(shots.size);
    let market = shots.take("buy-row", |image| first_failure(CARD_BOXES, image))?;
    let offers = card_boxes(&market).context("The Buy Row lost its faces")?;
    let action = move |image: &RgbImage, face| annotation(image, face, scale, GOLD, Band::ACTION);
    if !after_extras && *at(&position(save)?, "/balances/1")? == 4 {
        let pricey = offers[2];
        shots.desktop.move_pointer(pricey.center())?;
        shots.take("unaffordable", |image| {
            let help = annotation(image, pricey, scale, PAPER, Band::HELP);
            ready(help.is_some() && action(image, pricey).is_none())
        })?;
    }
    let slot: usize = name.split('-').nth(1).unwrap_or_default().parse()?;
    let face = offers[slot - 1];
    shots.desktop.move_pointer(face.center())?;
    let frame = shots.take("affordable-signing", |image| {
        ready(action(image, face).is_some())
    })?;
    action(&frame, face).context("The Sign action vanished")
}

/// Read the demotion of the last of `count` eligible players, and of the upper face
/// above it when they wrap past eight, with all six market faces kept. Returns where
/// to press its Send to Minors action, the pointer already on the path there.
fn demotion(shots: &Shots, scale: f64, count: usize) -> Result<(i64, i64)> {
    let desktop = shots.desktop;
    desktop.move_pointer(REST)?;
    let wrapped = count > 6;
    let label = format!("{count}-eligible-and-six-offers");
    let rest = shots.take(&label, |image| ready(eligible_and_offers(image, count)))?;
    let faces = demotion_faces(&rest, count).context("The eligible faces vanished")?;
    let offers = secondary_offer_faces_below(&rest, wrapped).context("The offers vanished")?;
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
        desktop.move_pointer(face.center())?;
        let shown = shots.take(label, |image| ready(active(image, face)))?;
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
        desktop.move_pointer(REST)?;
        shots.take("upper-demotion-dismissed", |image| {
            ready(!highlight(image, upper))
        })?;
    }
    let shown = focus("last-eligible-highlighted", face)?;
    let target = action(&shown, face).context("The demotion action vanished")?;
    desktop.move_pointer((target.0, face.bottom + round(6.0 * scale)))?;
    shots.take("pointer-path", |image| ready(active(image, face)))?;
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
    for seat in TEAMS {
        let session = root.join(format!("reopened-{}", seat.name()));
        fs::create_dir(&session)?;
        let desktop = open(run, &session, save, seat, size, &[])?;
        let shots = Shots {
            desktop: &desktop,
            size,
            dir: session,
            prefix: String::new(),
        };
        shots.take("completed", |image| first_failure(COMPLETED_PAGE, image))?;
        for ((club, x), count) in TEAMS.into_iter().zip([0.175, 0.825]).zip(&counts) {
            desktop.click(point(size, x, 0.724), 1)?;
            let dugout = format!("{}-dugout", club.name());
            shots.take(&dugout, |image| ready(dugout_page(image, *count)))?;
            desktop.click(point(size, 0.5, 0.87), 1)?;
            let after = format!("after-{dugout}");
            shots.take(&after, |image| first_failure(COMPLETED_PAGE, image))?;
        }
        ensure!(
            fs::read(save)? == completed,
            "Reopening or reading the Dugouts changed the completed save"
        );
        desktop.close()?;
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
    demotion_faces(image, count).is_some()
        && secondary_offer_faces_below(image, count > 6).is_some()
}

/// A reopened Dugout showing `count` tiles on its paper.
fn dugout_page(image: &RgbImage, count: usize) -> bool {
    let size = image.dimensions();
    let (_, y) = point(size, 0.0, 0.34);
    let tiles = row_runs(image, y, PANEL, i64::from(size.0) / 35, None);
    pixel(image, point(size, 0.40, 0.85)) == Some([247, 232, 204]) && tiles.len() == count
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
