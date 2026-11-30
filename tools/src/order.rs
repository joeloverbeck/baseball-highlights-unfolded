//! `scripts/native-buy-round --order`: check public purchase-order information and
//! the only available actions, through both manager seats and, unless
//! `--seats-only`, the ordinary X11 window at 1080 × 720 and 3840 × 2160.
//!
//! Ported from `scripts/native_purchase_order.py`, which defines what is checked: the
//! fixture's public revenue ledger, the chooser's two actions, an unchanged save while
//! the page is hovered and clicked, and the saved first buyer.
use crate::{
    buy_round::{self, MODE, TITLE, position},
    checks::{GOLD, Part, more_colours_than, pixel, point},
    desktop::{self, Desktop, Launch},
    seat::{self, ManagerSeat, Target, Transcript, controls},
    source::{Executable, evidence_directory},
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

const LAUNCHER: &str = "scripts/native-buy-round --order";

/// The fixture's public revenue ledger, in In Play order.
const CONTRIBUTORS: [(&str, u64, [(&str, u64); 6]); 2] = [
    (
        "SF",
        6,
        [
            ("Rookie Cyborg", 2),
            ("Rookie Natural", 2),
            ("Rookie Natural", 1),
            ("Rookie Robot", 1),
            ("Veteran Natural", 0),
            ("Veteran Robot", 0),
        ],
    ),
    (
        "NY",
        7,
        [
            ("Rookie Natural", 1),
            ("Veteran Natural", 1),
            ("Veteran Cyborg", 1),
            ("Veteran Robot", 2),
            ("Veteran Natural", 0),
            ("Veteran Robot", 2),
        ],
    ),
];

const LEDGER: [u8; 3] = [36, 59, 64];

/// The purchase-order page as its chooser sees it: the revenue ledger, a rendered
/// offer face and both first-buyer actions available. Python's
/// `order_ready(image, chooser=True)`, its one condition split into named parts.
pub const CHOOSER_READY: &[Part] = &[
    ("ledger", ledger),
    ("rendered offer", rendered_offer),
    ("chooser buttons", |image| buttons(image, GOLD)),
];

/// The same page as the waiting manager sees it, with both first-buyer buttons dark:
/// Python's `order_ready(image, chooser=False)`.
pub const OBSERVER_READY: &[Part] = &[
    ("ledger", ledger),
    ("rendered offer", rendered_offer),
    ("observer buttons", |image| buttons(image, [26, 41, 33])),
];

fn ledger(image: &RgbImage) -> bool {
    pixel(image, point(image.dimensions(), 0.028, 0.735)) == Some(LEDGER)
}

fn rendered_offer(image: &RgbImage) -> bool {
    let size = image.dimensions();
    more_colours_than(
        image,
        point(size, 0.305, 0.255),
        point(size, 0.325, 0.285),
        8,
    )
}

fn buttons(image: &RgbImage, colour: [u8; 3]) -> bool {
    [0.76, 0.92]
        .into_iter()
        .all(|x| pixel(image, point(image.dimensions(), x, 0.78)) == Some(colour))
}

#[derive(clap::Args)]
pub struct Args {
    /// The audited owner-local art collection
    #[arg(long)]
    assets: Option<PathBuf>,
    /// An existing desktop build to use instead of building
    #[arg(long)]
    executable: Option<PathBuf>,
    /// Exercise only the two manager seats
    #[arg(long)]
    seats_only: bool,
}

pub fn run(args: Args) -> Result<ExitCode> {
    if !args.seats_only {
        desktop::check_display(LAUNCHER, (3840, 2160))?;
    }
    let executable = Executable::select(args.executable.as_deref(), None)?;
    let evidence = evidence_directory("baseball-purchase-order.")?;
    println!("Evidence {}", evidence.display());
    executable.record(&evidence)?;
    for (first, size) in [(First::Sf, (1080, 720)), (First::Ny, (3840, 2160))] {
        let run = Run {
            executable: &executable.path,
            assets: args.assets.as_deref(),
            evidence: evidence.join(first.label()),
            first,
        };
        fs::create_dir(&run.evidence)?;
        run.exercise_seats()?;
        if !args.seats_only {
            run.exercise_native(size)?;
        }
    }
    println!("Both manager seats accounted for all 12 contributions and saw either first buyer.");
    if !args.seats_only {
        println!(
            "Native X11 order information stayed passive and both first-buyer choices passed at 1080 × 720 and 3840 × 2160."
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// The manager the chooser names first buyer in one run.
#[derive(Clone, Copy)]
enum First {
    Sf,
    Ny,
}

impl First {
    /// The run's evidence directory and the choice's suffix.
    fn label(self) -> &'static str {
        match self {
            Self::Sf => "sf",
            Self::Ny => "ny",
        }
    }

    /// How the observation and the save name the first buyer.
    fn buyer(self) -> &'static str {
        match self {
            Self::Sf => "san_francisco",
            Self::Ny => "new_york",
        }
    }

    /// The chooser's button for this first buyer, as fractions of the client.
    fn button(self) -> (f64, f64) {
        match self {
            Self::Sf => (0.76, 0.80),
            Self::Ny => (0.92, 0.80),
        }
    }
}

/// One run of the route: a first buyer chosen through both seats and, unless
/// `--seats-only`, through the window.
struct Run<'a> {
    executable: &'a Path,
    assets: Option<&'a Path>,
    evidence: PathBuf,
    first: First,
}

fn fixture() -> Result<Vec<u8>> {
    let path = buy_round::fixture();
    fs::read(&path).with_context(|| format!("Cannot read {}", path.display()))
}

impl Run<'_> {
    fn exercise_seats(&self) -> Result<()> {
        let (executable, assets, evidence) = (self.executable, self.assets, &self.evidence);
        let save = evidence.join("series.json");
        let start = fixture()?;
        fs::write(&save, &start)?;
        let transcript = Transcript::create(&evidence.join("manager-transcript.jsonl"))?;
        let mut seats = Vec::new();
        for name in ["sf", "ny"] {
            let command = seat::command(executable, &save, name, MODE, assets);
            let log = evidence.join(format!("{name}-agent.log"));
            seats.push(ManagerSeat::open(command, name, &log, &transcript)?);
        }
        for (index, seat) in seats.iter_mut().enumerate() {
            let initial = seat.observe()?;
            let view = &initial["observation"];
            ensure!(
                view["acting_manager"] == "san_francisco",
                "SF earned the order choice"
            );
            let decision = if index == 0 {
                json!({"decision": "choose_order"})
            } else {
                Value::Null
            };
            ensure!(
                view["decision"] == decision,
                "Only the chooser may change the order"
            );
            let choices: BTreeSet<_> = controls(&initial)
                .filter_map(|control| control["choice"].as_str())
                .filter(|choice| choice.starts_with("buy-first-"))
                .collect();
            let expected: BTreeSet<_> = if index == 0 {
                ["buy-first-sf", "buy-first-ny"].into()
            } else {
                BTreeSet::new()
            };
            ensure!(
                choices == expected,
                "The chooser must see both actions, and the observer sees neither"
            );
            let revenues = view["revenue"].as_array().cloned().unwrap_or_default();
            let rosters = view["rosters"].as_array().cloned().unwrap_or_default();
            for (((abbreviation, total, ledger), revenue), roster) in
                CONTRIBUTORS.iter().zip(&revenues).zip(&rosters)
            {
                ensure!(
                    revenue["total"] == *total,
                    "Wrong earned total for {abbreviation}"
                );
                let contributions = revenue["contributions"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let in_play = roster["in_play"].as_array().cloned().unwrap_or_default();
                ensure!(
                    contributions.len() == ledger.len() && in_play.len() == ledger.len(),
                    "Expected all six contributions for {abbreviation}"
                );
                for ((&(name, amount), contribution), player) in
                    ledger.iter().zip(&contributions).zip(&in_play)
                {
                    ensure!(
                        player["name"] == name
                            && *contribution == json!({"card": player["card"], "amount": amount}),
                        "Incorrect public contribution for {name}"
                    );
                }
            }
            ensure!(
                controls(&initial).all(|control| control["component"].is_null()),
                "Order information should not advertise inspection actions"
            );
            ensure!(
                fs::read(&save)? == start,
                "Observing earnings changed the save"
            );
        }
        // Python's route pressed the choice without `activate`'s reachability check.
        let revision = seat::revision(&seats[0].observe()?)?;
        let choice = format!("buy-first-{}", self.first.label());
        seats[0].press(revision, Target::Choice(&choice))?;
        let buyer = self.first.buyer();
        for seat in &mut seats {
            let reply = seat.observe()?;
            let view = &reply["observation"];
            ensure!(
                view["first_buyer"] == buyer && view["buyer"] == buyer,
                "Both seats must see the selected first buyer"
            );
            let last = view["events"].as_array().and_then(|events| events.last());
            ensure!(
                last == Some(
                    &json!({"event": "order_chosen", "chooser": "san_francisco", "first": buyer})
                ),
                "Both seats must see who chose the first buyer"
            );
        }
        // The Python harness left its seats in reverse order of opening.
        while let Some(seat) = seats.pop() {
            seat.quit()?;
        }
        Ok(())
    }

    fn exercise_native(&self, size: (u32, u32)) -> Result<()> {
        let evidence = &self.evidence;
        let save = evidence.join("native.json");
        let before = fixture()?;
        fs::write(&save, &before)?;
        let log = evidence.join("native.log");
        let desktop = Desktop::launch(
            Launch::new(self.executable, &save, &log, TITLE)
                .mode(MODE)
                .seat("sf")
                .assets(self.assets)
                .origin((0, 0)),
        )?;
        desktop.resize(size)?;
        let at = |x, y| point(size, x, y);
        let initial =
            desktop.capture_when(size, &evidence.join("order.png"), CHOOSER_READY, None)?;
        for (index, (x, y)) in [(0.30, 0.30), (0.14, 0.605), (0.14, 0.657)]
            .into_iter()
            .enumerate()
        {
            desktop.click(at(x, y), 1)?;
            let path = evidence.join(format!("passive-{}.png", index + 1));
            let passive = desktop.capture_when(size, &path, CHOOSER_READY, None)?;
            ensure!(
                passive == initial,
                "Hover or click changed the read-only buy-order page"
            );
            ensure!(
                fs::read(&save)? == before,
                "Clicking order information changed the save"
            );
        }
        let (x, y) = self.first.button();
        desktop.click(at(x, y), 1)?;
        let buyer = self.first.buyer();
        wait_for("the selected order to be saved", TIMEOUT, || {
            Ok((position(&save)?["first_buyer"] == buyer).then_some(()))
        })?;
        Ok(())
    }
}
