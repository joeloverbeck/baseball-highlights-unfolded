//! The command line behind `scripts/native-buy-round` with no flag, `--order`,
//! `--game-two`, `--game-one` (its full route, `--opening`, `--save-case`,
//! `--extra-inning`, `--long-extra-inning`, `--earned-buy-round` and
//! `--earned-buy-round-after-extras`), `--pinch-hit`, `--runner-targets`, `--market`,
//! `--full-market`, `--signing`, `--names` and `--start-game`, `scripts/native-stadium`
//! with and without `--camera`, `scripts/native-glove`, `scripts/native-capture`,
//! `scripts/native-world-series`, `scripts/stage-world-series`,
//! `scripts/play-two-seats`, `scripts/frame-check`, `scripts/pixels`, shared
//! `unfolded-tabletop` pin checking (`check-shared-pins`), the shared check of
//! one Bevy and one wgpu version in `Cargo.lock` (`check-bevy-version`), and focused
//! selection or delivery-mode runs (`--delivery`) of `scripts/check`, and the
//! shared `record-check` recorder and `build-slot` admission command used by
//! `scripts/delivery-detached`.
use crate::{
    camera, capture, default_round, frame_check, full_market, game_one, game_two, glove, market,
    names, order, pinch_hit, pixels, play_two_seats, runner_targets, select, signing, stadium,
    staged_series, start_game, world_series,
};
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::process::ExitCode;
use unfolded_dev_tools::{bevy_version, build_slot, check, process, shared_pins};

/// The command line. Long options behave as argparse's did on the Python routes: a
/// unique prefix names its flag, an ambiguous one is refused, and a repeated option
/// keeps its last value. The settings are global, so the camera route, which was never
/// Python, accepts prefixes too.
#[derive(Parser)]
#[command(
    name = "baseball-tools",
    infer_long_args = true,
    args_override_self = true
)]
pub struct Cli {
    #[command(subcommand)]
    command: Route,
}

#[derive(Subcommand)]
enum Route {
    /// Verify the reviewed Buy Round in the ordinary Ubuntu window.
    BuyRound(default_round::Args),
    /// Check public purchase-order information and the only available actions.
    Order(order::Args),
    /// Replay the reviewed Expert continuation through both manager interfaces.
    GameTwo(game_two::Args),
    /// Exercise Expert game one through the desktop and both manager seats.
    GameOne(game_one::Args),
    /// Compare the Dugout rail through both manager seats and ordinary desktop clicks.
    PinchHit(pinch_hit::Args),
    /// Exercise both runner decisions from genuine Expert deals through seats and desktop clicks.
    RunnerTargets(runner_targets::Args),
    /// Verify Press Box offer reading through the manager seat and X11.
    Market(market::Args),
    /// Verify signing, demotion and the buying handoff through both manager interfaces.
    Signing(signing::Args),
    /// Verify all original Free Agents in the Press Box and a purchase beyond the old art set.
    FullMarket(full_market::Args),
    /// Choose an exact same-name starter through the manager seat and Ubuntu window.
    Names(names::Args),
    /// Inspect both public Dugouts and start Game 2 from the completed Expert Buy Round.
    StartGame(start_game::Args),
    /// Verify the game-two stadium and hand through the manager seats and X11.
    Stadium(stadium::Args),
    /// Focused X11 replay of the Harbor Arcade framing accepted in #80.
    Camera(camera::Args),
    /// Verify both Glove fixtures through the manager seats and ordinary X11 window.
    Glove(glove::Args),
    /// Open a seeded deal or a copy of a save in the ordinary desktop app and capture it.
    Capture(capture::Args),
    /// Capture the World Series screens from both seats with OS input and a reopen.
    WorldSeries(world_series::Args),
    /// Write the named late-series World Series saves of the deterministic trace.
    StageWorldSeries(staged_series::Args),
    /// Open both manager seats for the Expert playthrough.
    PlayTwoSeats(play_two_seats::Args),
    /// Grade a smoke's frame check against retained captures before rerunning the smoke.
    FrameCheck(frame_check::Args),
    /// Count the colours retained captures show at points (`--at`), or list the colour
    /// runs along a line (`--line`).
    ///
    /// Coordinates default to the 1920 × 1080 match study, scaled and centred on each
    /// capture. Pass `--space raw` for window pixels measured on a capture at its own
    /// size, such as a 1280×800 `scripts/native-capture` PNG, or `--space fraction`
    /// for fractions of its width and height.
    Pixels(pixels::Args),
    /// Run focused changed/selected tests or delivery-mode verification (`--delivery`) with exact accounting.
    Check(select::Args),
    /// Verify every unfolded-tabletop pin across Cargo manifests names one 40-character revision.
    CheckSharedPins(shared_pins::Args),
    /// Verify that a lockfile holds one Bevy version and one wgpu version, with wgpu-hal
    /// from unfolded-tabletop's patch.
    CheckBevyVersion(bevy_version::Args),
    /// Record a check with its output and source fingerprints.
    RecordCheck(check::CheckArgs),
    /// Wait for a quiet build slot and run a heavy command.
    BuildSlot(build_slot::Args),
}

impl Cli {
    /// Run the chosen route.
    pub fn run(self) -> Result<ExitCode> {
        match self.command {
            Route::BuyRound(args) => default_round::run(args),
            Route::Order(args) => order::run(args),
            Route::GameTwo(args) => game_two::run(args),
            Route::GameOne(args) => game_one::run(args),
            Route::PinchHit(args) => pinch_hit::run(args),
            Route::RunnerTargets(args) => runner_targets::run(args),
            Route::Market(args) => market::run(args),
            Route::Signing(args) => signing::run(args),
            Route::FullMarket(args) => full_market::run(args),
            Route::Names(args) => names::run(args),
            Route::StartGame(args) => start_game::run(args),
            Route::Stadium(args) => stadium::run(args),
            Route::Camera(args) => camera::run(args),
            Route::Glove(args) => glove::run(args),
            Route::Capture(args) => capture::run(args),
            Route::StageWorldSeries(args) => staged_series::run(args),
            Route::WorldSeries(args) => world_series::run(args),
            Route::PlayTwoSeats(args) => play_two_seats::run(args),
            Route::FrameCheck(args) => frame_check::run(args),
            Route::Pixels(args) => pixels::run(args),
            Route::Check(args) => select::run(args),
            Route::CheckSharedPins(args) => Ok(ExitCode::from(shared_pins::run(args))),
            Route::CheckBevyVersion(args) => Ok(ExitCode::from(bevy_version::run(args))),
            Route::RecordCheck(args) => match check::run(args) {
                Err(error) if process::interrupted() => {
                    eprintln!("{error:#}");
                    Ok(ExitCode::from(130))
                }
                result => result.map(ExitCode::from),
            },
            Route::BuildSlot(args) => match build_slot::run(args) {
                Err(error) if process::interrupted() => {
                    eprintln!("{error:#}");
                    Ok(ExitCode::from(130))
                }
                result => result.map(ExitCode::from),
            },
        }
    }
}
