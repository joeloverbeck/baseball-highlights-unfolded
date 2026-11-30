//! `scripts/native-buy-round` with no flag: the reviewed Expert Buy Round in the
//! ordinary 1280 × 800 window, with no manager seat. SF buys first, inspects two
//! offers, signs Foxx after a secondary click that must not, closes on the pending
//! demotion, resumes it and demotes; then NY signs Maris, demotes and finishes, the
//! round completes with five cards in each Dugout, and Round history opens.
//!
//! Ported from `scripts/native_buy_round.py`, which defines what is checked: the
//! points, colours, cards, balances and messages are that route's, and its readings
//! of the market and the demotion board come from `native_market.py` and
//! `native_signing.py`. Nothing comes from the game's layout.
use crate::{
    buy_round::{MODE, TITLE, position},
    checks::{GOLD, Part, pixel},
    desktop::{self, Desktop, GAME_SIZE, Launch},
    market::{CARD_BOXES, FaceBox, PAPER, annotation, card_boxes},
    signing::{FINISH_BUTTONS, PENDING_DEMOTION, demotion_action, finish_buttons},
    source::{Executable, evidence_directory},
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

const LAUNCHER: &str = "scripts/native-buy-round";
// Purchase order and completion use the ordinary launch at 96 DPI.
const SF_FIRST: (i64, i64) = (966, 641);
const ROUND_HISTORY: (i64, i64) = (1160, 52);
/// The completed matchup's colour at (51, 208).
const MATCHUP: [u8; 3] = [36, 60, 64];

/// The route's `opening.png` check: the SF-first button is lit, the red of the pixel
/// 13 above [`SF_FIRST`] over 230.
pub const OPENING: &[Part] = &[("SF first", |image| {
    pixel(image, (SF_FIRST.0, SF_FIRST.1 - 13)).is_some_and(|[red, ..]| red > 230)
})];

/// The route's `completed_matchup`: the completed round shows its matchup.
pub const FINISHED: &[Part] = &[("completed matchup", |image| {
    pixel(image, (51, 208)) == Some(MATCHUP)
})];

/// The route's `history.png` check, `not completed_matchup(image)`.
pub const HISTORY: &[Part] = &[("history over the matchup", |image| {
    pixel(image, (51, 208)) != Some(MATCHUP)
})];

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
    desktop::check_display(LAUNCHER, GAME_SIZE)?;
    let evidence = evidence_directory("baseball-native-buy-round.")?;
    println!("Native Buy Round evidence in {}", evidence.display());
    let executable = Executable::select(args.executable.as_deref(), None)?;
    executable.record(&evidence)?;
    Smoke {
        executable: &executable.path,
        assets: args.assets.as_deref(),
        save: evidence.join("series.json"),
        evidence: &evidence,
        scale: f64::min(
            f64::from(GAME_SIZE.0) / 1080.0,
            f64::from(GAME_SIZE.1) / 720.0,
        ),
    }
    .run()?;
    println!(
        "Native order, both signings and refills, restart, demotions and Dugout cleanup passed"
    );
    Ok(ExitCode::SUCCESS)
}

/// `value` at `pointer`, failing when it is missing, as Python's `KeyError` and
/// `IndexError` did.
fn at<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
    value
        .pointer(pointer)
        .with_context(|| format!("The save reported no {pointer}"))
}

fn list<'a>(value: &'a Value, pointer: &str) -> Result<&'a Vec<Value>> {
    at(value, pointer)?
        .as_array()
        .with_context(|| format!("The save reported no list at {pointer}"))
}

/// The identity of the last card in the list at `pointer`, Python's `[-1]["identity"]`.
fn last_identity<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
    let card = list(value, pointer)?
        .last()
        .with_context(|| format!("The save reported an empty {pointer}"))?;
    at(card, "/identity")
}

/// The save's `payload`, Python's `record(save)`.
fn record(save: &Path) -> Result<Value> {
    let mut record: Value = serde_json::from_slice(&fs::read(save)?)
        .with_context(|| format!("Cannot read the save {}", save.display()))?;
    record
        .get_mut("payload")
        .map(Value::take)
        .context("The save reported no /payload")
}

struct Smoke<'a> {
    executable: &'a Path,
    assets: Option<&'a Path>,
    evidence: &'a Path,
    save: PathBuf,
    scale: f64,
}

impl Smoke<'_> {
    fn launch(&self, log: &str, seat: Option<&str>) -> Result<Desktop> {
        let log = self.evidence.join(log);
        let launch = Launch::new(self.executable, &self.save, &log, TITLE)
            .mode(MODE)
            .assets(self.assets);
        Desktop::launch(match seat {
            Some(seat) => launch.seat(seat),
            None => launch,
        })
    }

    fn png(&self, name: &str) -> PathBuf {
        self.evidence.join(format!("{name}.png"))
    }

    fn bytes(&self) -> Result<Vec<u8>> {
        Ok(fs::read(&self.save)?)
    }

    /// Wait, as `description`, until the save's `field` reads `expected`.
    fn wait_until(&self, field: &str, expected: &str, description: &str) -> Result<()> {
        wait_for(description, TIMEOUT, || {
            Ok((*at(&position(&self.save)?, field)? == expected).then_some(()))
        })
    }

    fn market_faces(&self, desktop: &Desktop, name: &str) -> Result<Vec<FaceBox>> {
        let frame = desktop.capture_when(GAME_SIZE, &self.png(name), CARD_BOXES, None)?;
        card_boxes(&frame).context("Six framed faces must share one readable row")
    }

    /// Press `face`, then wait for its help (`PAPER`) or Sign action (`GOLD`,
    /// `action`) and return where it is.
    fn read_offer(
        &self,
        desktop: &Desktop,
        face: FaceBox,
        name: &str,
        colour: [u8; 3],
        action: bool,
    ) -> Result<(i64, i64)> {
        let read = |image: &_| annotation(image, face, self.scale, colour, action);
        let part = if action { "Sign action" } else { "help" };
        desktop.press_directly(face.center())?;
        let frame = desktop.capture_until(GAME_SIZE, &self.png(name), |image| {
            read(image).is_none().then_some(part)
        })?;
        read(&frame).with_context(|| format!("No {part} beside the face in {name}.png"))
    }

    fn pending_faces(&self, desktop: &Desktop, name: &str) -> Result<Vec<FaceBox>> {
        let frame = desktop.capture_when(GAME_SIZE, &self.png(name), PENDING_DEMOTION, None)?;
        card_boxes(&frame).context("Six framed faces must share one readable row")
    }

    /// Demote the second In Play face, require `expected` to reach the Minor Leagues,
    /// then finish buying.
    fn demote_and_pass(&self, desktop: &Desktop, seat: &str, expected: &str) -> Result<()> {
        let face = self.pending_faces(desktop, &format!("{seat}-pending"))?[1];
        desktop.press_directly(face.center())?;
        let send = |image: &_| demotion_action(image, face, self.scale, GOLD);
        let frame =
            desktop.capture_until(GAME_SIZE, &self.png(&format!("{seat}-demotion")), |image| {
                send(image).is_none().then_some("Send to Minors")
            })?;
        desktop.press_directly(send(&frame).context("No Send to Minors beneath the face")?)?;
        self.wait_until(
            "/phase",
            "Shopping",
            &format!("{seat} to finish its demotion"),
        )?;
        let position = position(&self.save)?;
        let club = at(
            &position,
            if seat == "sf" { "/clubs/0" } else { "/clubs/1" },
        )?;
        ensure!(
            *last_identity(club, "/minor_leagues")? == expected,
            "The selected card was not demoted"
        );
        ensure!(
            list(club, "/lineup")?.len() + list(club, "/in_play")?.len() == 15,
            "{seat} did not return to 15 active players"
        );
        let frame = desktop.capture_when(
            GAME_SIZE,
            &self.png(&format!("{seat}-demoted")),
            FINISH_BUTTONS,
            None,
        )?;
        let finish = *finish_buttons(&frame, self.scale)
            .first()
            .context("No Finish buying button")?;
        desktop.press_directly(finish)
    }

    fn run(&self) -> Result<()> {
        let desktop = self.launch("first.log", None)?;
        let series = at(&record(&self.save)?, "/series")?.clone();
        let before = position(&self.save)?;
        ensure!(
            *at(&before, "/phase")? == "Order" && *at(&before, "/balances")? == json!([6, 7]),
            "Expected an order decision with SF $6 and NY $7"
        );
        desktop.capture_when(GAME_SIZE, &self.png("opening"), OPENING, None)?;
        desktop.click(SF_FIRST, 1)?;
        self.wait_until("/buyer", "san_francisco", "SF to buy first")?;
        let offers = self.market_faces(&desktop, "sf-opening")?;
        let initial = self.bytes()?;
        self.read_offer(&desktop, offers[1], "rizzuto", PAPER, false)?;
        let sign_foxx = self.read_offer(&desktop, offers[4], "foxx", GOLD, true)?;
        ensure!(
            self.bytes()? == initial,
            "Inspection changed the saved series"
        );
        desktop.click(sign_foxx, 3)?;
        ensure!(
            self.bytes()? == initial,
            "Secondary click changed the saved series"
        );
        desktop.press_directly(sign_foxx)?;
        self.wait_until("/phase", "Demotion", "Foxx to sign")?;
        let after = position(&self.save)?;
        ensure!(
            *at(&after, "/balances")? == json!([2, 7])
                && *at(&after, "/row/4/identity")? == "FA-067",
            "Expected $2 and Mickey Maris in slot 5"
        );
        ensure!(
            *last_identity(&after, "/clubs/0/lineup")? == "FA-065",
            "Foxx did not top SF's Lineup"
        );
        self.pending_faces(&desktop, "refill")?;
        let pending = self.bytes()?;
        desktop.close()?;

        let desktop = self.launch("resumed.log", None)?;
        ensure!(
            self.bytes()? == pending,
            "The resumed save differs from the pending demotion"
        );
        ensure!(
            *at(&record(&self.save)?, "/series")? == series,
            "Resumed a different series"
        );
        self.demote_and_pass(&desktop, "sf", "ST-004")?;
        self.wait_until("/buyer", "new_york", "NY to take over")?;
        desktop.close()?;

        let desktop = self.launch("ny.log", Some("ny"))?;
        let offers = self.market_faces(&desktop, "ny-opening")?;
        let sign_maris = self.read_offer(&desktop, offers[4], "maris", GOLD, true)?;
        desktop.press_directly(sign_maris)?;
        self.wait_until("/phase", "Demotion", "Maris to sign")?;
        let signed = position(&self.save)?;
        ensure!(
            *at(&signed, "/balances")? == json!([0, 0])
                && *at(&signed, "/row/4/identity")? == "FA-068",
            "NY must spend $7 and reveal Babe Bench in slot 5"
        );
        ensure!(
            *last_identity(&signed, "/clubs/1/lineup")? == "FA-067",
            "Maris did not top NY's Lineup"
        );
        self.demote_and_pass(&desktop, "ny", "ST-056")?;
        self.wait_until("/phase", "Complete", "both managers to finish")?;
        let complete = position(&self.save)?;
        ensure!(
            *at(&complete, "/balances")? == json!([0, 0]),
            "Revenue carried forward"
        );
        for (club, expected) in list(&complete, "/clubs")?.iter().zip(["ST-004", "ST-056"]) {
            ensure!(
                list(club, "/in_play")?.is_empty(),
                "In Play cards remained after cleanup"
            );
            ensure!(
                list(club, "/dugout")?.len() == 5 && list(club, "/lineup")?.len() == 10,
                "Expected five cards in the Dugout and ten in the Lineup"
            );
            let minors = list(club, "/minor_leagues")?
                .iter()
                .map(|card| at(card, "/identity"))
                .collect::<Result<Vec<_>>>()?;
            ensure!(
                minors == [expected],
                "Expected only {expected} in the Minor Leagues"
            );
        }
        desktop.capture_when(GAME_SIZE, &self.png("finished"), FINISHED, None)?;
        let before_history = self.bytes()?;
        desktop.click(ROUND_HISTORY, 1)?;
        desktop.capture_when(GAME_SIZE, &self.png("history"), HISTORY, None)?;
        ensure!(
            self.bytes()? == before_history,
            "Opening history changed the saved series"
        );
        desktop.close()
    }
}
