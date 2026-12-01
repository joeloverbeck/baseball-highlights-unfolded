//! The `baseball-tools` executable: the [`Cli`] routes, after the interrupt handler.
use baseball_tools::cli::Cli;
use clap::Parser;
use std::process::ExitCode;
use unfolded_dev_tools::process;

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(error) = process::install_interrupt_handler() {
        eprintln!("{error:#}");
        return ExitCode::FAILURE;
    }
    match cli.run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
