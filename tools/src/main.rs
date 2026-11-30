//! The native smoke harness behind `scripts/native-buy-round --order`, `--market`,
//! `--signing` and `--start-game`, `scripts/native-stadium --camera`,
//! `scripts/native-glove` and `scripts/frame-check`.
use baseball_tools::{camera, frame_check, glove, market, order, signing, start_game};
use clap::{Parser, Subcommand};
use std::process::ExitCode;
use unfolded_dev_tools::process;

#[derive(Parser)]
#[command(name = "baseball-tools")]
struct Cli {
    #[command(subcommand)]
    command: Route,
}

#[derive(Subcommand)]
enum Route {
    /// Check public purchase-order information and the only available actions.
    Order(order::Args),
    /// Verify Press Box offer reading through the manager seat and X11.
    Market(market::Args),
    /// Verify signing, demotion and the buying handoff through both manager interfaces.
    Signing(signing::Args),
    /// Inspect both public Dugouts and start Game 2 from the completed Expert Buy Round.
    StartGame(start_game::Args),
    /// Focused X11 replay of the Harbor Arcade framing accepted in #80.
    Camera(camera::Args),
    /// Verify both Glove fixtures through the manager seats and ordinary X11 window.
    Glove(glove::Args),
    /// Grade a smoke's frame check against retained captures before rerunning the smoke.
    FrameCheck(frame_check::Args),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(error) = process::install_interrupt_handler() {
        eprintln!("{error:#}");
        return ExitCode::FAILURE;
    }
    let result = match cli.command {
        Route::Order(args) => order::run(args),
        Route::Market(args) => market::run(args),
        Route::Signing(args) => signing::run(args),
        Route::StartGame(args) => start_game::run(args),
        Route::Camera(args) => camera::run(args),
        Route::Glove(args) => glove::run(args),
        Route::FrameCheck(args) => frame_check::run(args),
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
