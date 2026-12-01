//! `scripts/native-buy-round` with no flag: the reviewed Expert Buy Round in the
//! ordinary 1280 × 800 window, with no manager seat. SF buys first, inspects two
//! offers, signs Foxx after a secondary click that must not, closes on the pending
//! demotion, resumes it and demotes; then NY signs Maris, demotes and finishes, the
//! round completes with five cards in each Dugout, and Round history opens.
//!
//! Python's `scripts/native_buy_round.py`, readable at commit `ca9a65f`, defined what
//! is checked: the points, colours, cards, balances and messages are that route's, and
//! its readings of the market and the demotion board come from `native_market.py` and
//! `native_signing.py`. Nothing comes from the game's layout.
use crate::{
    buy_round::{MODE, TITLE, Team, payload, position},
    checks::{GOLD, PANEL_COLOUR, Part, pixel, scale},
    desktop::{self, Desktop, GAME_SIZE},
    json::{at, last, list},
    market::{Band, CARD_BOXES, FaceBox, PAPER, annotation, card_boxes},
    run::Run,
    signing::{FINISH_BUTTONS, PENDING_DEMOTION, finish_buttons},
    source::{Executable, evidence_directory},
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::json;
use std::{fs, path::PathBuf, process::ExitCode};

const LAUNCHER: &str = "scripts/native-buy-round";
// Purchase order and completion use the ordinary launch at 96 DPI.
const SF_FIRST: (i64, i64) = (966, 641);
const ROUND_HISTORY: (i64, i64) = (1160, 52);
/// The completed matchup's colour at (51, 208).
const MATCHUP: [u8; 3] = PANEL_COLOUR;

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
#[command(
    after_help = "Use scripts/native-buy-round --game-two to replay the opening on both interfaces."
)]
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
        save: evidence.join("series.json"),
        run: Run {
            executable: &executable.path,
            assets: args.assets.as_deref(),
            evidence,
        },
    }
    .run()?;
    println!(
        "Native order, both signings and refills, restart, demotions and Dugout cleanup passed"
    );
    Ok(ExitCode::SUCCESS)
}

/// The six framed faces of a market or demotion `frame`.
fn faces(frame: &RgbImage) -> Result<Vec<FaceBox>> {
    card_boxes(frame).context("Six framed faces must share one readable row")
}

/// What `read_offer` waits for beneath the face it presses.
#[derive(Clone, Copy)]
enum Offer {
    /// The offer's help, on `PAPER`.
    Help,
    /// Its Sign action, in `GOLD`.
    Sign,
}

impl Offer {
    /// The run's colour, its band and the part a timeout names.
    fn reading(self) -> ([u8; 3], Band, &'static str) {
        match self {
            Self::Help => (PAPER, Band::HELP, "help"),
            Self::Sign => (GOLD, Band::ACTION, "Sign action"),
        }
    }
}

struct Smoke<'a> {
    run: Run<'a>,
    save: PathBuf,
}

impl Smoke<'_> {
    /// Python's `launch(…, seat=…)`: no window move, and a seat only for NY.
    fn launch(&self, log: &str, seat: Option<Team>) -> Result<Desktop> {
        let log = self.run.evidence.join(log);
        let launch = self.run.game(MODE, TITLE, &self.save, &log);
        Desktop::launch(match seat {
            Some(team) => launch.seat(team.name()),
            None => launch,
        })
    }

    fn png(&self, name: &str) -> PathBuf {
        self.run.evidence.join(format!("{name}.png"))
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

    /// Capture `name` once `parts` hold. After an input, pass it as `input`: the
    /// checks must not already hold on the frame grabbed before it.
    fn capture(
        &self,
        desktop: &Desktop,
        name: &str,
        parts: &[Part],
        input: Option<&dyn Fn() -> Result<()>>,
    ) -> Result<RgbImage> {
        let path = self.png(name);
        match input {
            Some(input) => desktop.capture_after(GAME_SIZE, &path, parts, input),
            None => desktop.capture_when(GAME_SIZE, &path, parts, None),
        }
    }

    /// Press `face`, then wait for `offer` beneath it and return where it is.
    fn read_offer(
        &self,
        desktop: &Desktop,
        face: FaceBox,
        name: &str,
        offer: Offer,
    ) -> Result<(i64, i64)> {
        let (colour, band, part) = offer.reading();
        let read = |image: &_| annotation(image, face, scale(GAME_SIZE), colour, band);
        let press = || desktop.press_directly(face.center());
        let frame = desktop.capture_until_after(GAME_SIZE, &self.png(name), press, |image| {
            read(image).is_none().then_some(part)
        })?;
        read(&frame).with_context(|| format!("No {part} beside the face in {name}.png"))
    }

    /// Demote `team`'s second In Play face of `pending`, require `expected` to reach
    /// its Minor Leagues, and return where Finish buying is.
    fn demote(
        &self,
        desktop: &Desktop,
        team: Team,
        pending: &RgbImage,
        expected: &str,
    ) -> Result<(i64, i64)> {
        let seat = team.name();
        let face = faces(pending)?[1];
        let send = |image: &_| annotation(image, face, scale(GAME_SIZE), GOLD, Band::DEMOTION);
        let path = self.png(&format!("{seat}-demotion"));
        let press = || desktop.press_directly(face.center());
        let frame = desktop.capture_until_after(GAME_SIZE, &path, press, |image| {
            send(image).is_none().then_some("Send to Minors")
        })?;
        let send = send(&frame).context("No Send to Minors beneath the face")?;
        let frame = self.capture(
            desktop,
            &format!("{seat}-demoted"),
            FINISH_BUTTONS,
            Some(&|| {
                desktop.press_directly(send)?;
                self.wait_until(
                    "/phase",
                    "Shopping",
                    &format!("{seat} to finish its demotion"),
                )
            }),
        )?;
        let position = position(&self.save)?;
        let club = at(&position, &format!("/clubs/{}", team.index()))?;
        ensure!(
            *at(last(club, "/minor_leagues")?, "/identity")? == expected,
            "The selected card was not demoted"
        );
        ensure!(
            list(club, "/lineup")?.len() + list(club, "/in_play")?.len() == 15,
            "{seat} did not return to 15 active players"
        );
        finish_buttons(&frame, scale(GAME_SIZE))
            .first()
            .copied()
            .context("No Finish buying button")
    }

    fn run(&self) -> Result<()> {
        let desktop = self.launch("first.log", None)?;
        let series = at(&payload(&self.save)?, "/series")?.clone();
        let before = position(&self.save)?;
        ensure!(
            *at(&before, "/phase")? == "Order" && *at(&before, "/balances")? == json!([6, 7]),
            "Expected an order decision with SF $6 and NY $7"
        );
        self.capture(&desktop, "opening", OPENING, None)?;
        let market = self.capture(
            &desktop,
            "sf-opening",
            CARD_BOXES,
            Some(&|| {
                desktop.click(SF_FIRST, 1)?;
                self.wait_until("/buyer", Team::Sf.buyer(), "SF to buy first")
            }),
        )?;
        let offers = faces(&market)?;
        let initial = self.bytes()?;
        self.read_offer(&desktop, offers[1], "rizzuto", Offer::Help)?;
        let sign_foxx = self.read_offer(&desktop, offers[4], "foxx", Offer::Sign)?;
        ensure!(
            self.bytes()? == initial,
            "Inspection changed the saved series"
        );
        desktop.click(sign_foxx, 3)?;
        ensure!(
            self.bytes()? == initial,
            "Secondary click changed the saved series"
        );
        self.capture(
            &desktop,
            "refill",
            PENDING_DEMOTION,
            Some(&|| {
                desktop.press_directly(sign_foxx)?;
                self.wait_until("/phase", "Demotion", "Foxx to sign")
            }),
        )?;
        let after = position(&self.save)?;
        ensure!(
            *at(&after, "/balances")? == json!([2, 7])
                && *at(&after, "/row/4/identity")? == "FA-067",
            "Expected $2 and Mickey Maris in slot 5"
        );
        ensure!(
            *at(last(&after, "/clubs/0/lineup")?, "/identity")? == "FA-065",
            "Foxx did not top SF's Lineup"
        );
        let pending = self.bytes()?;
        desktop.close()?;

        let desktop = self.launch("resumed.log", None)?;
        ensure!(
            self.bytes()? == pending,
            "The resumed save differs from the pending demotion"
        );
        ensure!(
            *at(&payload(&self.save)?, "/series")? == series,
            "Resumed a different series"
        );
        let resumed = self.capture(&desktop, "sf-pending", PENDING_DEMOTION, None)?;
        let finish = self.demote(&desktop, Team::Sf, &resumed, "ST-004")?;
        desktop.press_directly(finish)?;
        self.wait_until("/buyer", Team::Ny.buyer(), "NY to take over")?;
        desktop.close()?;

        let desktop = self.launch("ny.log", Some(Team::Ny))?;
        let market = self.capture(&desktop, "ny-opening", CARD_BOXES, None)?;
        let sign_maris = self.read_offer(&desktop, faces(&market)?[4], "maris", Offer::Sign)?;
        let pending = self.capture(
            &desktop,
            "ny-pending",
            PENDING_DEMOTION,
            Some(&|| {
                desktop.press_directly(sign_maris)?;
                self.wait_until("/phase", "Demotion", "Maris to sign")
            }),
        )?;
        let signed = position(&self.save)?;
        ensure!(
            *at(&signed, "/balances")? == json!([0, 0])
                && *at(&signed, "/row/4/identity")? == "FA-068",
            "NY must spend $7 and reveal Babe Bench in slot 5"
        );
        ensure!(
            *at(last(&signed, "/clubs/1/lineup")?, "/identity")? == "FA-067",
            "Maris did not top NY's Lineup"
        );
        let finish = self.demote(&desktop, Team::Ny, &pending, "ST-056")?;
        self.capture(
            &desktop,
            "finished",
            FINISHED,
            Some(&|| {
                desktop.press_directly(finish)?;
                self.wait_until("/phase", "Complete", "both managers to finish")
            }),
        )?;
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
        let before_history = self.bytes()?;
        self.capture(
            &desktop,
            "history",
            HISTORY,
            Some(&|| desktop.click(ROUND_HISTORY, 1)),
        )?;
        ensure!(
            self.bytes()? == before_history,
            "Opening history changed the saved series"
        );
        desktop.close()
    }
}
