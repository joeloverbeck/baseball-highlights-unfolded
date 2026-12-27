//! The tools beside the game: the two-window launcher behind `scripts/play-two-seats`,
//! the staged late-series saves behind `scripts/stage-world-series`, and the checks of
//! the shared `unfolded-tabletop` pins and of the one Bevy version that `scripts/check`
//! runs.
mod play_two_seats;
mod staged_series;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::process::ExitCode;
use unfolded_dev_tools::{bevy_version, process, shared_pins};

#[derive(Parser)]
#[command(
    name = "baseball-tools",
    infer_long_args = true,
    args_override_self = true
)]
struct Cli {
    #[command(subcommand)]
    tool: Tool,
}

#[derive(Subcommand)]
enum Tool {
    /// Open both manager seats for the Expert playthrough.
    PlayTwoSeats(play_two_seats::Args),
    /// Write the named late-series World Series saves of the deterministic trace.
    StageWorldSeries(staged_series::Args),
    /// Verify every unfolded-tabletop pin across Cargo manifests names one 40-character revision.
    CheckSharedPins(shared_pins::Args),
    /// Verify that a lockfile holds one Bevy version and one wgpu version, with wgpu-hal
    /// from unfolded-tabletop's patch.
    CheckBevyVersion(bevy_version::Args),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    run(cli.tool).unwrap_or_else(|error| {
        eprintln!("{error:#}");
        ExitCode::FAILURE
    })
}

fn run(tool: Tool) -> Result<ExitCode> {
    process::install_interrupt_handler()?;
    match tool {
        Tool::PlayTwoSeats(args) => play_two_seats::run(args),
        Tool::StageWorldSeries(args) => staged_series::run(args),
        Tool::CheckSharedPins(args) => Ok(ExitCode::from(shared_pins::run(args))),
        Tool::CheckBevyVersion(args) => Ok(ExitCode::from(bevy_version::run(args))),
    }
}
