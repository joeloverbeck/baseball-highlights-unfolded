//! `scripts/play-two-seats`: open both manager seats for the Expert playthrough on
//! the caller's own display, with distinct window titles and one shared save.
//!
//! Ported from the Python `scripts/play-two-seats`, which defines what it does. It
//! runs outside the isolated display, so unlike the smokes it leaves the game's
//! environment and the window size alone, and keeps no evidence beyond the seat logs.
use crate::{
    buy_round::{MODE, fixture},
    desktop::xdotool,
    source::{build, evidence_directory},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::{
    fs::{self, File},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::{Duration, Instant},
};
use unfolded_dev_tools::process::{Completion, OwnedChild, check_interrupt, interrupted, pause};

const SEATS: [&str; 2] = ["sf", "ny"];
const POLL: Duration = Duration::from_millis(250);

#[derive(clap::Args)]
pub struct Args {
    /// Resume an existing shared series
    #[arg(long)]
    save: Option<PathBuf>,
    /// Use an already built game
    #[arg(long)]
    executable: Option<PathBuf>,
    /// Use an audited card collection at this path
    #[arg(long)]
    assets: Option<PathBuf>,
}

/// Play until both seats close. An interrupt, `SIGINT` or `SIGTERM`, exits 130
/// without a message, as Python's `KeyboardInterrupt` did; either way every seat
/// still running is ended.
pub fn run(args: Args) -> Result<ExitCode> {
    let mut children = Vec::new();
    let result = play(&args, &mut children);
    drop(children);
    match result {
        Err(_) if interrupted() => Ok(ExitCode::from(130)),
        other => other.map(|()| ExitCode::SUCCESS),
    }
}

/// Whether `path` is a file someone may execute.
fn executable_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

/// Python's `shutil.which(program) is not None`.
fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|directory| executable_file(&directory.join(program)))
    })
}

fn existing(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .with_context(|| format!("Cannot find {}", path.display()))
}

fn play(args: &Args, children: &mut Vec<OwnedChild>) -> Result<()> {
    ensure!(
        on_path("xdotool"),
        "Install xdotool to launch and arrange both seats."
    );
    let geometry = xdotool(&["getdisplaygeometry"])?;
    let display = geometry
        .split_whitespace()
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()
        .and_then(|size| <[u32; 2]>::try_from(size).ok())
        .ok_or_else(|| anyhow!("xdotool reported an invalid display geometry: {geometry}"))?;
    let save = args.save.as_deref().map(existing).transpose()?;
    if let Some(save) = &save {
        ensure!(
            save.is_file(),
            "Expected an existing series file at {}",
            save.display()
        );
    }
    let executable = match &args.executable {
        Some(executable) => existing(executable)?,
        None => build()?,
    };
    ensure!(
        executable_file(&executable),
        "Expected a game executable at {}",
        executable.display()
    );

    let directory = evidence_directory("baseball-playthrough.")?;
    let save = match save {
        Some(save) => save,
        None => {
            let save = directory.join("series.json");
            fs::copy(fixture(), &save).context("Cannot copy the recorded starting position")?;
            save
        }
    };
    println!(
        "Game executable: {}\nShared save: {}\nSeat logs: {}",
        executable.display(),
        save.display(),
        directory.display()
    );

    let mut windows = Vec::new();
    for seat in SEATS {
        windows.push(launch(
            &executable,
            &save,
            args.assets.as_deref(),
            seat,
            &directory,
            children,
        )?);
    }
    place_windows(&windows[0], &windows[1], display)?;
    println!(
        "Both seats are open. SF window {}, NY window {}.",
        windows[0], windows[1]
    );

    loop {
        let mut running = false;
        for (game, seat) in children.iter_mut().zip(SEATS) {
            match game.wait(Duration::ZERO)? {
                Completion::Exited(status) if !status.success() => bail!(
                    "The {} seat exited. See {}",
                    seat.to_uppercase(),
                    directory.join(format!("{seat}.log")).display()
                ),
                Completion::Exited(_) => {}
                Completion::TimedOut => running = true,
                Completion::Interrupted => check_interrupt()?,
            }
        }
        if !running {
            return Ok(());
        }
        pause(POLL)?;
    }
}

/// Start `seat`'s window, its output in `<seat>.log`, and give it the seat's title
/// once xdotool finds it, within 30 s; return the window.
fn launch(
    executable: &Path,
    save: &Path,
    assets: Option<&Path>,
    seat: &str,
    directory: &Path,
    children: &mut Vec<OwnedChild>,
) -> Result<String> {
    let log = directory.join(format!("{seat}.log"));
    let output = File::create(&log)?;
    let mut command = Command::new(executable);
    command
        .args(MODE)
        .arg("--save")
        .arg(save)
        .args(["--seat", seat]);
    if let Some(assets) = assets {
        command.arg("--assets").arg(assets);
    }
    command.stdout(output.try_clone()?).stderr(output);
    children.push(OwnedChild::spawn(&mut command).context("Cannot start the game")?);
    let game = children.last_mut().expect("just pushed");
    let pid = game.id().to_string();
    let deadline = Instant::now() + Duration::from_secs(30);
    while matches!(game.wait(Duration::ZERO)?, Completion::TimedOut) && Instant::now() < deadline {
        let found = xdotool(&[
            "search",
            "--all",
            "--onlyvisible",
            "--limit",
            "1",
            "--pid",
            &pid,
            "--name",
            "^Baseball Highlights",
        ]);
        if let Ok(window) = found
            && !window.is_empty()
        {
            let title = format!("Baseball Highlights / {}", seat.to_uppercase());
            xdotool(&["set_window", "--name", &title, &window])?;
            return Ok(window);
        }
        pause(POLL)?;
    }
    check_interrupt()?;
    bail!(
        "The {} seat did not open. See {}",
        seat.to_uppercase(),
        log.display()
    )
}

/// Side by side at 1920 × 1080 on a display of at least 4000 × 1160, side by side
/// at their own size on one of at least 2680 × 880, and otherwise where they opened;
/// then raise SF, then NY.
fn place_windows(sf: &str, ny: &str, [width, height]: [u32; 2]) -> Result<()> {
    if width >= 4000 && height >= 1160 {
        for (window, left) in [(sf, "40"), (ny, "2010")] {
            xdotool(&["windowsize", window, "1920", "1080"])?;
            xdotool(&["windowmove", window, left, "60"])?;
        }
    } else if width >= 2680 && height >= 880 {
        xdotool(&["windowmove", sf, "30", "50"])?;
        xdotool(&["windowmove", ny, "1350", "50"])?;
    }
    xdotool(&["windowraise", sf])?;
    xdotool(&["windowraise", ny])?;
    Ok(())
}
