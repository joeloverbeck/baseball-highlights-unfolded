//! `scripts/native-buy-round --names`: choose the exact same-name starter, each of
//! the two Rookie Naturals in turn, through the manager seat and then the ordinary
//! X11 window, and reopen the save as that same physical instance.
//!
//! Python's `scripts/native_names.py`, readable at commit `ca9a65f`, defined what is
//! checked: the seat's labels name players without collector numbers, the two starters
//! are distinct and apart, inspecting one changes nothing, demoting one removes exactly
//! it, and the window's presses reproduce each of the seat's saves byte for byte. The
//! window replays the seat's own trace; its colours and bands are those of the market
//! and signing routes, and nothing comes from the game's layout.
use crate::{
    buy_round::{self, Chooser, MODE, Team},
    checks::{GOLD, Part, pixel, scale},
    desktop::GAME_SIZE,
    json::{at, last, list, text},
    market::{Band, CARD_BOXES, HEADER, annotation, card_boxes},
    run::{self, Inputs, Replay, Run},
    seat::{self, Target, Transcript, truthy},
    signing::PENDING_DEMOTION,
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use unfolded_dev_tools::digest;

const LAUNCHER: &str = "scripts/native-buy-round --names";

/// Python's `ROOKIES`: the cards of the two Rookie Natural starters SF holds.
fn rookies() -> [Value; 2] {
    [("ST-004", 10), ("ST-005", 102)]
        .map(|(identity, instance)| json!({"identity": identity, "instance": instance}))
}

/// The route's opening capture: the window's header shows its final colour.
pub const OPENING: &[Part] = &[("header", |image| pixel(image, (10, 20)) == Some(HEADER))];

/// The first code point of each run of ten Unicode decimal digits (category Nd), as
/// Python 3.14's `unicodedata` (Unicode 16.0) lists them: `\d` matches exactly these.
const DIGIT_ZEROS: [u32; 76] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x10d40, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0,
    0x11650, 0x116c0, 0x116d0, 0x116da, 0x11730, 0x118e0, 0x11950, 0x11bf0, 0x11c50, 0x11d50,
    0x11da0, 0x11f50, 0x16130, 0x16a60, 0x16ac0, 0x16b50, 0x16d70, 0x1ccf0, 0x1d7ce, 0x1d7d8,
    0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e5f1, 0x1e950, 0x1fbf0,
];

/// Python's `\d`: a decimal digit of any script, but not a superscript, a circled
/// digit or a Roman numeral, which `char::is_numeric` also accepts.
fn decimal(c: char) -> bool {
    DIGIT_ZEROS
        .iter()
        .any(|&zero| (zero..zero + 10).contains(&u32::from(c)))
}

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
            && (0..3).all(|_| after.next().is_some_and(decimal))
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
    let control = match seat::first(reply, name, &["component", "choice"])? {
        Some(control) if truthy(at(control, "/on_screen")?) => control,
        _ => anyhow::bail!("The named control {name} is off screen"),
    };
    let label = text(control, "/label")?;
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
        prefix: "baseball-native-names.",
        label: "Native name evidence in",
        executable: args.executable.as_deref(),
        assets: args.assets.as_deref(),
    };
    run::replay_on(replay, GAME_SIZE, Inputs::Fixture, |run| {
        for card in rookies() {
            let route = run.evidence.join(text(&card, "/identity")?);
            fs::create_dir(&route)?;
            choose_starter(run, &route, &card)?;
        }
        Ok(())
    })?;
    println!(
        "Each Rookie Natural could be selected in the native window and reopened as the same physical instance."
    );
    Ok(ExitCode::SUCCESS)
}

/// Python's `choose_starter`: sign Foxx and demote `card` through the seat, then
/// replay the seat's presses in the window on a second copy of the fixture, each
/// press reaching the seat's save exactly, and reopen that save in a seat.
fn choose_starter(run: &Run, evidence: &Path, card: &Value) -> Result<()> {
    let identity = text(card, "/identity")?;
    let agent_save = evidence.join("agent.json");
    let desktop_save = evidence.join("desktop.json");
    fs::copy(buy_round::fixture(), &agent_save)?;
    fs::copy(buy_round::fixture(), &desktop_save)?;
    let mut trace = Vec::new();
    let transcript_path = evidence.join("manager.jsonl");
    let transcript = Transcript::create(&transcript_path)?;
    let mut sf = run.open_seat_in(MODE, &transcript, evidence, &agent_save, "sf")?;
    let mut seat = Chooser {
        seat: &mut sf,
        team: Team::Sf,
        save: &agent_save,
    };
    let mut choose = |seat: &mut Chooser, target| seat.choose(&mut trace, target);

    choose(&mut seat, Target::Choice("buy-first-sf"))?;
    named_label(&seat.seat.observe()?, "inspect-slot-5", "Frankie Foxx")?;
    let market = choose(&mut seat, Target::Component("inspect-slot-5"))?;
    let sign = format!("sign-5-{}", at(&market, "/offers/4/player/card/instance")?);
    named_label(&seat.seat.observe()?, &sign, "Frankie Foxx")?;
    let pending = choose(&mut seat, Target::Choice(&sign))?;
    let mut both = Vec::new();
    for player in list(&pending, "/rosters/0/in_play")? {
        if *at(player, "/name")? == "Rookie Natural" {
            both.push(at(player, "/card")?.clone());
        }
    }
    ensure!(
        both == rookies(),
        "Expected the two distinct Rookie Natural starters"
    );
    let visible = seat.seat.observe()?;
    let [first, second] = rookies().map(|rookie| {
        let inspect = format!("inspect-{}", text(&rookie, "/identity")?);
        named_label(&visible, &inspect, "Rookie Natural")
    });
    ensure!(
        at(first?, "/position")? != at(second?, "/position")?,
        "The two starters share one inspect location"
    );
    let before = fs::read(&agent_save)?;
    let inspect = format!("inspect-{identity}");
    let inspection = choose(&mut seat, Target::Component(&inspect))?;
    ensure!(
        inspection == pending && fs::read(&agent_save)? == before,
        "Inspecting a starter changed the manager decision or save"
    );
    let demote = format!("demote-{identity}-{}", at(card, "/instance")?);
    named_label(&seat.seat.observe()?, &demote, "Rookie Natural")?;
    let committed = choose(&mut seat, Target::Choice(&demote))?;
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
    // The frame before the last committing press: the next capture shows its result
    // and must not already hold there.
    let mut unpressed = None;
    let after_press = |name: &str, parts: &[Part], before: Option<RgbImage>| {
        let path = path(name);
        match before {
            Some(before) => desktop.capture_from(GAME_SIZE, &path, parts, &before),
            None => desktop.capture_when(GAME_SIZE, &path, parts, None),
        }
    };
    for entry in &trace {
        let before = fs::read(&desktop_save)?;
        if entry.target.name() == "buy-first-sf" {
            unpressed = Some(desktop.frame(GAME_SIZE)?);
            desktop.click(entry.point, 1)?;
        } else if entry.target.name() == "inspect-slot-5" {
            let market = after_press("market.png", CARD_BOXES, unpressed.take())?;
            let face = card_boxes(&market).context("The market shows no faces")?[4];
            let press = || desktop.press_directly(face.center());
            let offer =
                desktop.capture_until_after(GAME_SIZE, &path("offer.png"), press, |image| {
                    annotation(image, face, scale, GOLD, Band::ACTION)
                        .is_none()
                        .then_some("action")
                })?;
            action = annotation(&offer, face, scale, GOLD, Band::ACTION);
        } else if entry.target.name() == inspect {
            let pending_frame = after_press("pending.png", PENDING_DEMOTION, unpressed.take())?;
            let index = in_play
                .iter()
                .position(|played| *played == card)
                .context("The starter is not In Play")?;
            let face = *card_boxes(&pending_frame)
                .context("The demotion shows no faces")?
                .get(index)
                .context("The demotion shows too few faces")?;
            let press = || desktop.press_directly(face.center());
            let path = path("selected.png");
            let selected = desktop.capture_until_after(GAME_SIZE, &path, press, |image| {
                annotation(image, face, scale, GOLD, Band::DEMOTION)
                    .is_none()
                    .then_some("action")
            })?;
            action = annotation(&selected, face, scale, GOLD, Band::DEMOTION);
        } else {
            let point = action
                .take()
                .with_context(|| format!("No rendered action for {}", entry.label))?;
            unpressed = Some(desktop.frame(GAME_SIZE)?);
            desktop.press_directly(point)?;
        }
        if matches!(entry.target, Target::Choice(_)) {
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
