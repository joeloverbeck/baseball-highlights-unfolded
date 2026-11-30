//! The native smoke harness behind `scripts/native-buy-round` with no flag, `--order`
//! and `--market`, `scripts/native-stadium --camera` and `scripts/frame-check`.
use baseball_tools::{camera, default_round, frame_check, market, order};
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
    /// Verify the reviewed Buy Round in the ordinary Ubuntu window.
    BuyRound(default_round::Args),
    /// Check public purchase-order information and the only available actions.
    Order(order::Args),
    /// Verify Press Box offer reading through the manager seat and X11.
    Market(market::Args),
    /// Focused X11 replay of the Harbor Arcade framing accepted in #80.
    Camera(camera::Args),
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
        Route::BuyRound(args) => default_round::run(args),
        Route::Order(args) => order::run(args),
        Route::Market(args) => market::run(args),
        Route::Camera(args) => camera::run(args),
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
