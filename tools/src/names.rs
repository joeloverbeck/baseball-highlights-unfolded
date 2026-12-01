//! `scripts/native-buy-round --names`: choose the exact same-name starter, each of
//! the two Rookie Naturals in turn, through the manager seat and then the ordinary
//! X11 window, and reopen the save as that same physical instance.
//!
//! Ported from `scripts/native_names.py`, which defines what is checked: the seat's
//! labels name players without collector numbers, the two starters are distinct and
//! apart, inspecting one changes nothing, demoting one removes exactly it, and the
//! window's presses reproduce each of the seat's saves byte for byte. The window
//! replays the seat's own trace; its colours and bands are those of the market and
//! signing routes, and nothing comes from the game's layout.
use crate::{
    buy_round::{self, MODE, Run, at, last, list},
    checks::{GOLD, Part, pixel, round, scale},
    desktop::GAME_SIZE,
    market::{Band, CARD_BOXES, HEADER, annotation, card_boxes},
    seat::{self, ManagerSeat, Target, Transcript, truthy},
    signing::PENDING_DEMOTION,
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use unfolded_dev_tools::digest;

const LAUNCHER: &str = "scripts/native-buy-round --names";

/// The two Rookie Natural starters SF holds, `(identity, instance)`.
const ROOKIES: [(&str, u64); 2] = [("ST-004", 10), ("ST-005", 102)];

/// The route's opening capture: the window's header shows its final colour.
pub const OPENING: &[Part] = &[("header", |image| pixel(image, (10, 20)) == Some(HEADER))];

/// Whether `label` shows a collector number: Python's
/// `re.search(r"\b(?:ST|FA)-\d{3}\b", label)`, whose word characters and digits are
/// Unicode's.
pub fn collector_number(label: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    label.char_indices().any(|(start, _)| {
        let rest = &label[start..];
        let mut after = rest.chars().skip(3);
        (rest.starts_with("ST-") || rest.starts_with("FA-"))
            && !word(label[..start].chars().next_back())
            && (0..3).all(|_| after.next().is_some_and(char::is_numeric))
            && !word(after.next())
    })
}

/// Python's `repr` of a string, for a label quoted in a failure.
fn repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let escaped = text
        .replace('\\', "\\\\")
        .replace(quote, &format!("\\{quote}"));
    format!("{quote}{escaped}{quote}")
}

/// Python's `named_label`: the first control `reply` lists for `name`, as its
/// component or choice, which must be on screen with `player` in its label and no
/// collector number.
fn named_label<'a>(reply: &'a Value, name: &str, player: &str) -> Result<&'a Value> {
    let mut found = None;
    for control in seat::listed(reply)? {
        let (component, choice) = (at(control, "/component")?, at(control, "/choice")?);
        if *component == name || *choice == name {
            found = Some(control);
            break;
        }
    }
    let control = match found {
        Some(control) if truthy(at(control, "/on_screen")?) => control,
        _ => anyhow::bail!("The named control {name} is off screen"),
    };
    let label = at(control, "/label")?
        .as_str()
        .context("A control's label is not text")?;
    ensure!(
        label.contains(player),
        "Expected {player} in the control label, found {}",
        repr(label)
    );
    ensure!(
        !collector_number(label),
        "Collector number in the control label {}",
        repr(label)
    );
    Ok(control)
}

/// One seat activation, Python's `Click`: what was pressed, its label and position,
/// and the save's digest once it had.
struct Click {
    choice: bool,
    name: String,
    label: String,
    point: (i64, i64),
    save_digest: String,
}

/// Python's `native_game_two.activate` with a trace: press `target`, the first
/// control of its name, which must be on screen, record the press, and return the
/// observation that follows.
fn choose(
    seat: &mut ManagerSeat,
    trace: &mut Vec<Click>,
    save: &Path,
    target: Target<'_>,
) -> Result<Value> {
    let (kind, name) = match target {
        Target::Component(name) => ("component", name),
        Target::Choice(name) => ("choice", name),
    };
    let before = seat.observe()?;
    let mut control = None;
    for item in seat::listed(&before)? {
        if *at(item, &format!("/{kind}"))? == name {
            control = Some(item);
            break;
        }
    }
    let control = match control {
        Some(control) if truthy(at(control, "/on_screen")?) => control,
        _ => anyhow::bail!("sf cannot reach {kind} {name}"),
    };
    let axis = |pointer| -> Result<i64> {
        Ok(round(
            at(control, pointer)?
                .as_f64()
                .context("A control's position is not a number")?,
        ))
    };
    let point = (axis("/position/0")?, axis("/position/1")?);
    let label = at(control, "/label")?
        .as_str()
        .context("A control's label is not text")?
        .to_owned();
    let after = seat.press(seat::revision(&before)?, target)?;
    trace.push(Click {
        choice: kind == "choice",
        name: name.to_owned(),
        label,
        point,
        save_digest: digest(save)?,
    });
    Ok(at(&after, "/observation")?.clone())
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
    buy_round::replay_on(
        LAUNCHER,
        GAME_SIZE,
        "baseball-native-names.",
        "Native name",
        args.executable.as_deref(),
        args.assets.as_deref(),
        |run| {
            for (identity, instance) in ROOKIES {
                let route = run.evidence.join(identity);
                fs::create_dir(&route)?;
                choose_starter(
                    run,
                    &route,
                    json!({"identity": identity, "instance": instance}),
                )?;
            }
            Ok(())
        },
    )?;
    println!(
        "Each Rookie Natural could be selected in the native window and reopened as the same physical instance."
    );
    Ok(ExitCode::SUCCESS)
}

/// Python's `choose_starter`: sign Foxx and demote `card` through the seat, then
/// replay the seat's presses in the window on a second copy of the fixture, each
/// press reaching the seat's save exactly, and reopen that save in a seat.
fn choose_starter(run: &Run, evidence: &Path, card: Value) -> Result<()> {
    let identity = at(&card, "/identity")?
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let agent_save = evidence.join("agent.json");
    let desktop_save = evidence.join("desktop.json");
    fs::copy(buy_round::fixture(), &agent_save)?;
    fs::copy(buy_round::fixture(), &desktop_save)?;
    let mut trace = Vec::new();
    let transcript_path = evidence.join("manager.jsonl");
    let transcript = Transcript::create(&transcript_path)?;
    let mut sf = run.open_seat_in(MODE, &transcript, evidence, &agent_save, "sf")?;
    let mut choose = |seat: &mut ManagerSeat, target| choose(seat, &mut trace, &agent_save, target);

    choose(&mut sf, Target::Choice("buy-first-sf"))?;
    named_label(&sf.observe()?, "inspect-slot-5", "Frankie Foxx")?;
    let market = choose(&mut sf, Target::Component("inspect-slot-5"))?;
    let sign = format!("sign-5-{}", at(&market, "/offers/4/player/card/instance")?);
    named_label(&sf.observe()?, &sign, "Frankie Foxx")?;
    let pending = choose(&mut sf, Target::Choice(&sign))?;
    let mut both = Vec::new();
    for player in list(&pending, "/rosters/0/in_play")? {
        if *at(player, "/name")? == "Rookie Natural" {
            both.push(at(player, "/card")?.clone());
        }
    }
    let rookies: Vec<_> = ROOKIES
        .iter()
        .map(|(identity, instance)| json!({"identity": identity, "instance": instance}))
        .collect();
    ensure!(
        both == rookies,
        "Expected the two distinct Rookie Natural starters"
    );
    let visible = sf.observe()?;
    let [first, second] = ROOKIES
        .map(|(rookie, _)| named_label(&visible, &format!("inspect-{rookie}"), "Rookie Natural"));
    ensure!(
        at(first?, "/position")? != at(second?, "/position")?,
        "The two starters share one inspect location"
    );
    let before = fs::read(&agent_save)?;
    let inspect = format!("inspect-{identity}");
    let inspection = choose(&mut sf, Target::Component(&inspect))?;
    ensure!(
        inspection == pending && fs::read(&agent_save)? == before,
        "Inspecting a starter changed the manager decision or save"
    );
    let demote = format!("demote-{identity}-{}", at(&card, "/instance")?);
    named_label(&sf.observe()?, &demote, "Rookie Natural")?;
    let committed = choose(&mut sf, Target::Choice(&demote))?;
    ensure!(
        *last(&committed, "/events")?
            == json!({"event": "demoted", "seat": "san_francisco", "card": card}),
        "The selected Rookie Natural was not the exact starter demoted"
    );
    sf.quit()?;

    let desktop = run.launch(&desktop_save, &evidence.join("desktop.log"), "sf")?;
    let scale = scale(GAME_SIZE);
    let in_play = list(&pending, "/rosters/0/in_play")?
        .iter()
        .map(|player| at(player, "/card"))
        .collect::<Result<Vec<_>>>()?;
    let path = |name: &str| evidence.join(name);
    desktop.capture_when(GAME_SIZE, &path("opening.png"), OPENING, None)?;
    let mut action = None;
    for entry in &trace {
        let before = fs::read(&desktop_save)?;
        if entry.name == "buy-first-sf" {
            desktop.click(entry.point, 1)?;
        } else if entry.name == "inspect-slot-5" {
            let market = desktop.capture_when(GAME_SIZE, &path("market.png"), CARD_BOXES, None)?;
            let face = card_boxes(&market).context("The market shows no faces")?[4];
            desktop.press_directly(face.center())?;
            let offer = desktop.capture_until(GAME_SIZE, &path("offer.png"), |image| {
                annotation(image, face, scale, GOLD, Band::ACTION)
                    .is_none()
                    .then_some("action")
            })?;
            action = annotation(&offer, face, scale, GOLD, Band::ACTION);
        } else if entry.name == inspect {
            let pending_frame =
                desktop.capture_when(GAME_SIZE, &path("pending.png"), PENDING_DEMOTION, None)?;
            let index = in_play
                .iter()
                .position(|played| **played == card)
                .context("The starter is not In Play")?;
            let face = *card_boxes(&pending_frame)
                .context("The demotion shows no faces")?
                .get(index)
                .context("The demotion shows too few faces")?;
            desktop.press_directly(face.center())?;
            let selected = desktop.capture_until(GAME_SIZE, &path("selected.png"), |image| {
                annotation(image, face, scale, GOLD, Band::DEMOTION)
                    .is_none()
                    .then_some("action")
            })?;
            action = annotation(&selected, face, scale, GOLD, Band::DEMOTION);
        } else {
            let point = action
                .take()
                .with_context(|| format!("No rendered action for {}", entry.label))?;
            desktop.press_directly(point)?;
        }
        if entry.choice {
            wait_for(&entry.label, TIMEOUT, || {
                Ok((fs::read(&desktop_save)? != before).then_some(()))
            })?;
        }
        ensure!(
            digest(&desktop_save)? == entry.save_digest,
            "Native action {} diverged from manager-seat replay",
            entry.label
        );
    }
    desktop.capture_until(GAME_SIZE, &path("committed.png"), |_| None)?;
    desktop.close()?;

    let before = fs::read(&desktop_save)?;
    let transcript = Transcript::append(&transcript_path)?;
    let mut sf = run.open_seat_in(MODE, &transcript, evidence, &desktop_save, "sf")?;
    ensure!(
        *at(&sf.observe()?, "/observation")? == committed,
        "Reopened seat changed the demotion"
    );
    ensure!(
        fs::read(&desktop_save)? == before,
        "Reopening the desktop save changed its bytes"
    );
    sf.quit()
}
