//! `scripts/stage-world-series DIRECTORY` (#306): the named late-series saves of the
//! deterministic `ELEVEN_GAMES` World Series trace (#300), for the owner checkpoint,
//! the live manager runs and the native World Series route.
//!
//! Saves from other builds are disposable (`docs/foundation/engineering.md`), so the
//! saves are written by the checkout's own rules library rather than committed. Each
//! is a fresh series at its own path, played by the trace's script to its stop, so it
//! keeps its own previous boundary for explicit recovery.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

/// The #300 trace driver the display-independent tests use, shared rather than copied.
#[allow(dead_code)]
#[path = "../../tests/support/world_series.rs"]
pub mod trace;

use trace::{ELEVEN_GAMES, Stop};

/// A staged save: its file name, the trace position and what it is for.
pub struct Staged {
    pub name: &'static str,
    pub stop: Stop,
    pub purpose: &'static str,
}

/// Every staged save, in series order.
pub const SAVES: &[Staged] = &[
    Staged {
        name: "between-games-7-8.json",
        stop: Stop::BetweenGames { after: 7 },
        purpose: "between Games 7 and 8, New York leading 4-3",
    },
    Staged {
        name: "game-10-final.json",
        stop: Stop::Final { game: 10 },
        purpose: "Game 10 final, tied 5-5: the owner checkpoint",
    },
    // The shortest live run that still crosses a Buy Round and the deciding game, in
    // its own file so the Codex run and the owner never play the same save.
    Staged {
        name: "codex-late-series.json",
        stop: Stop::Final { game: 10 },
        purpose: "Game 10 final, tied 5-5: the Codex late-series checkpoint",
    },
    Staged {
        name: "game-11-start.json",
        stop: Stop::Started { game: 11 },
        purpose: "the deciding Game 11 just started, tied 5-5",
    },
    Staged {
        name: "series-over.json",
        stop: Stop::End,
        purpose: "New York won the World Series 6-5 in Game 11",
    },
];

#[derive(clap::Args)]
pub struct Args {
    /// The directory to write the saves in; none of them may exist yet
    directory: PathBuf,
}

pub fn run(args: Args) -> Result<ExitCode> {
    for (path, staged) in write(&args.directory)?.iter().zip(SAVES) {
        println!("{}  {}", path.display(), staged.purpose);
    }
    Ok(ExitCode::SUCCESS)
}

/// Write every staged save in `directory`, creating it if needed, and return their
/// absolute paths, which a launch from any folder can use. Refuses before writing
/// anything if any of them already exists.
pub fn write(directory: &Path) -> Result<Vec<PathBuf>> {
    for save in SAVES {
        let path = directory.join(save.name);
        ensure!(
            !path.exists(),
            "{} already exists; stage the World Series saves in another directory",
            path.display()
        );
    }
    fs::create_dir_all(directory)
        .with_context(|| format!("Cannot create {}", directory.display()))?;
    let directory = fs::canonicalize(directory)?;
    let paths: Vec<PathBuf> = SAVES.iter().map(|save| directory.join(save.name)).collect();
    for (path, save) in paths.iter().zip(SAVES) {
        stage(path, save.stop)?;
    }
    Ok(paths)
}

/// Stage the trace at the unused `path`, stopped at `stop`.
pub fn stage(path: &Path, stop: Stop) -> Result<()> {
    ensure!(!path.exists(), "{} already exists", path.display());
    drop(trace::stage(path, ELEVEN_GAMES, stop));
    Ok(())
}

/// The `--review-last-free-agent` Buy Round (#301) at the unused `path` once its
/// Free Agent Deck has run out: New York chose to buy first, signed Peewee Rizzuto
/// from slot 2 (Mickey Maris, the last Free Agent, refills it) and Frankie Foxx from
/// slot 5, which stays empty, demoting after each, and finished buying. San
/// Francisco buys next. The playtest instructions walk the same purchases.
pub fn stage_last_free_agent(path: &Path) -> Result<()> {
    use baseball_highlights_unfolded::{Action, BuyRoundFixture, Decision, Game, Seat};

    ensure!(!path.exists(), "{} already exists", path.display());
    let mut game =
        Game::open_buy_round_fixture(path, BuyRoundFixture::LastFreeAgent).map_err(|error| {
            anyhow::anyhow!("Cannot open the review at {}: {error}", path.display())
        })?;
    let submit = |game: &mut Game, seat: Seat, action: Action| -> Result<()> {
        game.submit(game.observe(seat).submission(action))
            .map(drop)
            .map_err(|error| anyhow::anyhow!("The staged review refused a purchase: {error}"))
    };
    let first = Seat::NewYork;
    submit(&mut game, Seat::SanFrancisco, Action::ChooseOrder { first })?;
    for slot in [2u8, 5] {
        let offer = game.observe(first).offers[usize::from(slot - 1)].clone();
        let card = offer
            .with_context(|| format!("Slot {slot} holds no offer to sign"))?
            .player
            .card;
        submit(&mut game, first, Action::Sign { slot, card })?;
        let Some(Decision::Demote { eligible }) = game.observe(first).decision else {
            anyhow::bail!("Signing from slot {slot} owed no demotion");
        };
        submit(&mut game, first, Action::Demote { card: eligible[0] })?;
    }
    submit(&mut game, first, Action::Pass)?;
    ensure!(
        game.observe(Seat::SanFrancisco).offers[4].is_none(),
        "Slot 5 must stay empty once the Free Agent Deck is"
    );
    Ok(())
}
