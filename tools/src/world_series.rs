//! `scripts/native-world-series` (#306): the World Series screens as a manager sees
//! them, from both seats at 1080 × 720, the default 1280 × 800 window (#322) and
//! 3756 × 2074, with OS-delivered input.
//!
//! Every position is staged by the deterministic `ELEVEN_GAMES` trace
//! ([`staged_series`]): New York leads 4-3 between Games 7 and 8 and wins the World
//! Series 6-5 in Game 11 at San Francisco. Each window opens with a Claude Code
//! opposing manager, so the Press Box strip is docked as in single-window play; no
//! live manager joins. For each seat and size the route:
//! - captures the between-games screen and its series ticket;
//! - reopens the finished series and requires the result page;
//! - presses **Back to the final play** and requires the deciding game's final desk,
//!   then **Open World Series result** and requires the page again, through xdotool;
//! - goes back to the desk, closes the window, and requires a reopen to land on the
//!   result page;
//! - requires none of this to change the save, since the page and the desk are views.
//!
//! On every one of these screens the closed Press Box strip must show its background
//! above and below its Play and Talk chips. At 1280 × 800, the Press Box's fractional
//! scale once wrapped the chips' text, and an overflowing chip ran from under the
//! strip's top border off the bottom of the window: both chips between games, the Talk
//! chip alone on the result page (#313).
//!
//! It also opens the `--review-last-free-agent` Buy Round (#301) after New York's
//! purchases have emptied the Free Agent Deck, and requires slot 5 to stay empty.
//!
//! The points below are the harness's own study coordinates: the selected design's
//! measurements (`art/manager-review/world-series/REVIEW.md`) for the result page and
//! the ticket, and the accepted #306 captures for the desk and the market, with the
//! 1280 × 800 points read from #322's captures. Nothing here reads the game's layout
//! code.
use crate::{
    checks::{CONTROL_PAPER, DUGOUT_PAPER, Part, pixel},
    desktop::{self, Desktop, Launch},
    source::{Executable, collection, evidence_directory},
    staged_series::{self, trace::Stop},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use unfolded_dev_tools::digest;

const LAUNCHER: &str = "scripts/native-world-series";
/// The client sizes, smallest first: the review's two sizes and, between them, the
/// default window, where the Press Box scale is a fractional 1.11 (#313, #322).
pub const SIZES: [(u32, u32); 3] = [(1080, 720), (1280, 800), (3756, 2074)];
const SEATS: [&str; 2] = ["sf", "ny"];
/// The window of a series save, whatever game it has reached.
const SERIES_TITLE: &str = "Baseball Highlights / Expert Game 1";
/// The window of the Buy Round reviews.
const REVIEW_TITLE: &str = "Baseball Highlights / Expert Buy Round";

/// The page background behind the result page and the between-games screen.
const PAGE: [u8; 3] = [21, 40, 47];
/// The result page's **Leave the ballpark** and the desk's **Open World Series
/// result**: the primary action's amber, which the desk draws two steps lighter.
const LEAVE: [u8; 3] = [255, 194, 122];
const OPEN_RESULT: [u8; 3] = [255, 197, 125];
/// Start Game N, lit for the club that may start it.
const START: [u8; 3] = [245, 199, 122];
/// A won game's runs on the ticket, shaded in the winner's band colour.
const SF_WON: [u8; 3] = [230, 186, 123];
const NY_WON: [u8; 3] = [161, 187, 184];

/// The closed Press Box strip's background.
const STRIP: [u8; 3] = [24, 42, 48];

/// A point at each of [`SIZES`].
type Study = [(i64, i64); SIZES.len()];

/// Which of [`SIZES`] a frame `width` pixels wide was captured at: the widest size no
/// wider than it.
pub fn size_index(width: u32) -> usize {
    SIZES.iter().rposition(|size| size.0 <= width).unwrap_or(0)
}

/// The point of `study` for `image`'s size.
fn at(image: &RgbImage, study: Study) -> (i64, i64) {
    study[size_index(image.width())]
}

fn shows(image: &RgbImage, study: Study, colour: [u8; 3]) -> bool {
    pixel(image, at(image, study)) == Some(colour)
}

/// The closed Press Box strip shows only its background in the row just under its top
/// border and in the window's bottom row, so no Play or Talk chip has grown out of it
/// (#313). The strip is the bottom 38 design pixels, under a 2-pixel border, scaled by
/// the Press Box UI scale, min(width / 1080, height / 720) and at least 1. Before the
/// #313 fix, at 1280 × 800, an overflowing chip ran from the border's lower edge off the
/// bottom of the window. After it, the chips leave 6 rows clear of each checked row,
/// and the strip's buttons 4.
fn strip_clear(image: &RgbImage) -> bool {
    let (width, height) = image.dimensions();
    let scale = (f64::from(width) / 1080.)
        .min(f64::from(height) / 720.)
        .max(1.);
    // The first whole row under the border, and one more for its rounding.
    let under_border = (f64::from(height) - 36. * scale).ceil() as u32 + 1;
    [under_border, height - 1]
        .into_iter()
        .all(|y| (0..width).all(|x| image.get_pixel(x, y).0 == STRIP))
}

/// The closed Press Box strip with every chip inside it.
const PRESS_BOX_STRIP: Part = ("press box chips inside the strip", strip_clear);

// The result page is the review's 1080 × 682 frame above the Press Box strip: at
// 1080 × 720 as drawn, and otherwise scaled by the Press Box UI scale s and centred,
// x' = (width - 1080 s) / 2 + s x and y' = s y. At 1280 × 800, s = 1.1111 and
// x' = 40 + 1.1111 x; at 3756 × 2074, s = 2.8806 and x' = 322.5 + 2.8806 x.

/// **Back to the final play**: the centre of the button, (430, 494) in the design.
pub const BACK: Study = [(430, 494), (518, 549), (1561, 1423)];
/// The button's paper left of its label, (340, 494).
const BACK_PAPER: Study = [(340, 494), (418, 549), (1302, 1423)];
/// **Leave the ballpark** left of its label, (560, 494).
const LEAVE_FILL: Study = [(560, 494), (662, 549), (1936, 1423)];
/// The ticket's paper beside the Game label, (60, 240).
const RESULT_TICKET: Study = [(60, 240), (107, 267), (495, 691)];
/// The page below the Dugout buttons, (540, 620).
const BELOW_ACTIONS: Study = [(540, 620), (640, 689), (1878, 1786)];

/// **Open World Series result** on the deciding game's Scorebook: the centre of the
/// button, and its fill left of its label.
pub const OPEN: Study = [(845, 557), (1001, 635), (2862, 1680)];
const OPEN_FILL: Study = [(650, 557), (800, 635), (2216, 1680)];

// The between-games ticket is 1.2 s times the 536 × 100 design, centred, at y = 548 s:
// at (218, 548) at 1080 × 720, (282.7, 608.9) at 1280 × 800, and (951.6, 1578.5) at
// 3756 × 2074.

/// The ticket's paper at both ends of its SF row, design (5.8, 60) and (530.8, 60).
const TICKET_LEFT: Study = [(225, 620), (290, 689), (972, 1786)];
const TICKET_RIGHT: Study = [(855, 620), (990, 689), (2786, 1786)];
/// Game 1's SF runs, which San Francisco won, design (53.3, 45).
const GAME_ONE_SF: Study = [(282, 602), (354, 669), (1136, 1734)];
/// Game 2's NY runs, which New York won, design (91.7, 76.7).
const GAME_TWO_NY: Study = [(328, 640), (405, 711), (1268, 1844)];
/// Start Game 8 left of its flag.
const START_FILL: Study = [(440, 463), (529, 514), (1502, 1334)];

/// The result page from either seat.
pub const RESULT_PAGE: &[Part] = &[
    ("ticket", |image| shows(image, RESULT_TICKET, CONTROL_PAPER)),
    ("back to the final play", |image| {
        shows(image, BACK_PAPER, DUGOUT_PAPER)
    }),
    ("leave the ballpark", |image| {
        shows(image, LEAVE_FILL, LEAVE)
    }),
    ("page below the actions", |image| {
        shows(image, BELOW_ACTIONS, PAGE)
    }),
    PRESS_BOX_STRIP,
];

/// The deciding game's final desk: **Open World Series result** where the Scorebook
/// would offer the Buy Round, and no result page.
pub const DECIDING_DESK: &[Part] = &[
    ("open world series result", |image| {
        shows(image, OPEN_FILL, OPEN_RESULT)
    }),
    ("no result page", |image| {
        !shows(image, BACK_PAPER, DUGOUT_PAPER)
    }),
    PRESS_BOX_STRIP,
];

/// The series ticket between Games 7 and 8, whichever seat.
fn between_ticket(image: &RgbImage) -> Option<&'static str> {
    if !shows(image, TICKET_LEFT, CONTROL_PAPER) || !shows(image, TICKET_RIGHT, CONTROL_PAPER) {
        return Some("ticket");
    }
    if !shows(image, GAME_ONE_SF, SF_WON) {
        return Some("game 1 shaded for SF");
    }
    if !shows(image, GAME_TWO_NY, NY_WON) {
        return Some("game 2 shaded for NY");
    }
    None
}

/// Between Games 7 and 8 from SF, which starts Game 8.
pub const BETWEEN_SF: &[Part] = &[
    ("series ticket", |image| between_ticket(image).is_none()),
    ("start game 8 lit", |image| shows(image, START_FILL, START)),
    PRESS_BOX_STRIP,
];
/// Between Games 7 and 8 from NY, which waits for SF to start it.
pub const BETWEEN_NY: &[Part] = &[
    ("series ticket", |image| between_ticket(image).is_none()),
    ("start game 8 not lit", |image| {
        !shows(image, START_FILL, START)
    }),
    PRESS_BOX_STRIP,
];

#[derive(clap::Args)]
pub struct Args {
    /// The audited owner-local art collection
    #[arg(long)]
    assets: Option<PathBuf>,
    /// An existing desktop build to use instead of building
    #[arg(long)]
    executable: Option<PathBuf>,
}

/// The staged saves the route copies for each window.
struct Staged {
    between: PathBuf,
    over: PathBuf,
    empty_slot: PathBuf,
}

pub fn run(args: Args) -> Result<ExitCode> {
    desktop::check_display(LAUNCHER, SIZES[SIZES.len() - 1])?; // the largest
    let built = Executable::select(args.executable.as_deref(), None)?;
    let evidence = evidence_directory("baseball-world-series.")?;
    println!("World Series evidence {}", evidence.display());
    built.record(&evidence)?;
    let executable = built.retain(&evidence)?.path;
    let assets = collection(args.assets.as_deref())?;
    let staged = evidence.join("staged");
    fs::create_dir(&staged)?;
    let saves = Staged {
        between: staged.join("between-games-7-8.json"),
        over: staged.join("series-over.json"),
        empty_slot: staged.join("last-free-agent.json"),
    };
    staged_series::stage(&saves.between, Stop::BetweenGames { after: 7 })?;
    staged_series::stage(&saves.over, Stop::End)?;
    staged_series::stage_last_free_agent(&saves.empty_slot)?;
    let route = Route {
        executable: &executable,
        assets: &assets,
        evidence: &evidence,
        saves,
        opened: std::cell::Cell::new(0),
    };
    for size in SIZES {
        for seat in SEATS {
            route.empty_slot(size, seat)?;
            route.between_games(size, seat)?;
            route.ending(size, seat)?;
        }
        println!(
            "{} × {}: both seats passed between Games 7 and 8, the ending and the empty slot.",
            size.0, size.1
        );
    }
    Ok(ExitCode::SUCCESS)
}

struct Route<'a> {
    executable: &'a Path,
    assets: &'a Path,
    evidence: &'a Path,
    saves: Staged,
    /// Windows opened so far, which number their socket directories.
    opened: std::cell::Cell<usize>,
}

impl Route<'_> {
    /// A window for `seat` at `size` on `save`, with an opposing Claude Code manager
    /// when `review` is empty, since a review takes no manager. `name` keeps its log
    /// and sockets apart from other windows'.
    fn open(
        &self,
        save: &Path,
        size: (u32, u32),
        seat: &str,
        name: &str,
        review: &[&str],
    ) -> Result<Desktop> {
        let log = self.evidence.join(format!("{name}.log"));
        // Short, since a local socket path holds at most 107 bytes.
        self.opened.set(self.opened.get() + 1);
        let sockets = self.evidence.join(format!("s{}", self.opened.get()));
        let managers = self.evidence.join("managers");
        let title = if review.is_empty() {
            SERIES_TITLE
        } else {
            REVIEW_TITLE
        };
        let mut launch = Launch::new(self.executable, save, &log, title)
            .mode(review)
            .seat(seat)
            .assets(Some(self.assets))
            .origin((0, 0))
            .startup(Duration::from_secs(30));
        if review.is_empty() {
            launch = launch.opponent("claude-code", None, Some(&sockets), Some(&managers));
        }
        let desktop = Desktop::launch(launch)?;
        desktop.resize_to(
            size,
            Some((0, 0)),
            &format!("actual {} × {} client", size.0, size.1),
        )?;
        Ok(desktop)
    }

    /// A scratch copy of `source` for one window's run, and its digest.
    fn copy(&self, source: &Path, name: &str) -> Result<(PathBuf, String)> {
        let save = self.evidence.join(format!("{name}.json"));
        fs::copy(source, &save)
            .with_context(|| format!("Cannot copy the save {}", source.display()))?;
        let unchanged = digest(&save)?;
        Ok((save, unchanged))
    }

    fn capture(&self, name: &str) -> PathBuf {
        self.evidence.join(format!("{name}.png"))
    }

    /// Between Games 7 and 8: the ticket, and Start Game 8 lit only for SF.
    fn between_games(&self, size: (u32, u32), seat: &str) -> Result<()> {
        let name = format!("{}x{}-{seat}-between-games", size.0, size.1);
        let (save, unchanged) = self.copy(&self.saves.between, &name)?;
        let desktop = self.open(&save, size, seat, &name, &[])?;
        let parts = if seat == "sf" { BETWEEN_SF } else { BETWEEN_NY };
        desktop.capture_settled(size, &self.capture(&name), parts)?;
        desktop.close()?;
        ensure!(
            digest(&save)? == unchanged,
            "Viewing the between-games screen changed {}",
            save.display()
        );
        Ok(())
    }

    /// The finished series: the reopen lands on the result page; Back to the final
    /// play shows the deciding desk; Open World Series result shows the page again;
    /// and a reopen after going back lands on the page. None of it changes the save.
    fn ending(&self, size: (u32, u32), seat: &str) -> Result<()> {
        let label = format!("{}x{}-{seat}", size.0, size.1);
        let name = format!("{label}-series-over");
        let (save, unchanged) = self.copy(&self.saves.over, &name)?;
        let path = |step: &str| self.capture(&format!("{label}-{step}"));
        let desktop = self.open(&save, size, seat, &name, &[])?;
        desktop.capture_settled(size, &path("1-result-reopened"), RESULT_PAGE)?;
        let point = |study: Study| study[size_index(size.0)];
        desktop.capture_after(size, &path("2-deciding-desk"), DECIDING_DESK, || {
            desktop.click(point(BACK), 1)
        })?;
        desktop.capture_after(size, &path("3-result"), RESULT_PAGE, || {
            desktop.click(point(OPEN), 1)
        })?;
        desktop.capture_after(size, &path("4-back-again"), DECIDING_DESK, || {
            desktop.click(point(BACK), 1)
        })?;
        desktop.close()?;
        ensure!(
            digest(&save)? == unchanged,
            "Opening the result or going back changed {}",
            save.display()
        );
        let reopened = self.open(&save, size, seat, &format!("{name}-reopen"), &[])?;
        reopened.capture_settled(size, &path("5-result-after-reopen"), RESULT_PAGE)?;
        reopened.close()?;
        ensure!(
            digest(&save)? == unchanged,
            "Reopening the finished series changed {}",
            save.display()
        );
        Ok(())
    }

    /// The emptied Free Agent slot in the `--review-last-free-agent` Buy Round.
    fn empty_slot(&self, size: (u32, u32), seat: &str) -> Result<()> {
        let name = format!("{}x{}-{seat}-empty-slot", size.0, size.1);
        let (save, unchanged) = self.copy(&self.saves.empty_slot, &name)?;
        let desktop = self.open(&save, size, seat, &name, &["--review-last-free-agent"])?;
        desktop.capture_settled(size, &self.capture(&name), EMPTY_SLOT)?;
        desktop.close()?;
        ensure!(
            digest(&save)? == unchanged,
            "Viewing the empty slot changed {}",
            save.display()
        );
        Ok(())
    }
}

// The Buy Row as the #306 captures of `--review-last-free-agent` show it.

/// The middle of slot 5's outline, and below it where an offer's price would be.
const SLOT_FIVE: Study = [(820, 220), (971, 253), (2843, 685)];
const SLOT_FIVE_PRICE: Study = [(820, 330), (971, 385), (2843, 1064)];
/// Slot 4's face, a printed card.
const SLOT_FOUR_FACE: Study = [(663, 200), (782, 230), (2283, 656)];
/// The middle of the Free Agent Deck pile.
const FREE_AGENT_DECK: Study = [(64, 246), (71, 292), (185, 817)];

/// Slot 5 left empty by the exhausted Free Agent Deck: no face and no price, while
/// slot 4 still shows its card, and the deck draws as an empty pile.
pub const EMPTY_SLOT: &[Part] = &[
    ("slot 4 face", |image| !shows(image, SLOT_FOUR_FACE, PAGE)),
    ("slot 5 empty", |image| shows(image, SLOT_FIVE, PAGE)),
    ("no slot 5 price", |image| {
        shows(image, SLOT_FIVE_PRICE, PAGE)
    }),
    ("empty free agent deck", |image| {
        shows(image, FREE_AGENT_DECK, PAGE)
    }),
];
