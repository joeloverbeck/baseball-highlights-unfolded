//! `scripts/play-two-seats`: open both manager seats for the Expert playthrough on
//! the caller's own display, with distinct window titles and one shared save.
//!
//! Python's `scripts/play-two-seats`, readable at commit `ca9a65f`, defined what
//! it does. It
//! runs outside the isolated display, so unlike the smokes it leaves the game's
//! environment and the window size alone, and keeps no evidence beyond the seat logs.
use crate::{
    buy_round::{MODE, fixture},
    desktop::{Launch, xdotool},
    source::{Executable, evidence_directory, root},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::{
    fs,
    io::{self, Write},
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use unfolded_dev_tools::process::{Completion, OwnedChild, check_interrupt, interrupted, pause};

const SEATS: [&str; 2] = ["sf", "ny"];
const POLL: Duration = Duration::from_millis(250);

#[derive(clap::Args)]
pub struct Args {
    /// Play Expert Game 1. The default opens the reviewed Buy Round.
    #[arg(long)]
    game_one: bool,
    /// Deal a reproducible fresh Game 1.
    #[arg(long, requires = "game_one", conflicts_with = "save")]
    seed: Option<u64>,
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
    let save = args
        .save
        .as_deref()
        .map(|path| {
            path.canonicalize()
                .with_context(|| format!("Cannot find {}", path.display()))
        })
        .transpose()?;
    if let Some(save) = &save {
        ensure!(
            save.is_file(),
            "Expected an existing series file at {}",
            save.display()
        );
    }
    let executable = Executable::select(args.executable.as_deref(), None)?.path;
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
            if !args.game_one {
                fs::copy(fixture(), &save).context("Cannot copy the recorded starting position")?;
            }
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
    let seed = args.seed.map(|seed| seed.to_string());
    for seat in SEATS {
        let log = directory.join(format!("{seat}.log"));
        let mode: &[&str] = match (args.game_one, seat, seed.as_deref()) {
            (true, "sf", Some(seed)) => &["--seed", seed],
            (true, _, _) => &[],
            (false, _, _) => MODE,
        };
        let (game, window) = Launch::new(&executable, &save, &log, "Baseball Highlights")
            .mode(mode)
            .seat(seat)
            .assets(args.assets.as_deref())
            .startup(Duration::from_secs(30))
            .caller_display()
            .open()
            .map_err(|_| {
                anyhow!(
                    "The {} seat did not open. See {}",
                    seat.to_uppercase(),
                    log.display()
                )
            })?;
        children.push(game);
        let title = format!("Baseball Highlights / {}", seat.to_uppercase());
        xdotool(&["set_window", "--name", &title, &window])?;
        windows.push(window);
    }
    place_windows(&windows[0], &windows[1], display)?;
    if args.game_one {
        print_resume(args, &save, &executable)?;
    }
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

fn print_resume(args: &Args, save: &Path, executable: &Path) -> Result<()> {
    let save = std::path::absolute(save)?;
    let assets = args.assets.as_ref().map(std::path::absolute).transpose()?;
    let mut output = io::stdout().lock();
    write!(output, "Resume: ")?;
    quote_path(&mut output, &root().join("scripts/play-two-seats"))?;
    write!(output, " --game-one --save ")?;
    quote_path(&mut output, &save)?;
    if args.executable.is_some() {
        write!(output, " --executable ")?;
        quote_path(&mut output, executable)?;
    }
    if let Some(assets) = assets {
        write!(output, " --assets ")?;
        quote_path(&mut output, &assets)?;
    }
    writeln!(output)?;
    Ok(())
}

/// Quote a pathname for the shell without converting the filesystem bytes.
fn quote_path(output: &mut impl Write, path: &Path) -> io::Result<()> {
    output.write_all(b"'")?;
    for (index, part) in path
        .as_os_str()
        .as_bytes()
        .split(|b| *b == b'\'')
        .enumerate()
    {
        if index > 0 {
            output.write_all(br"'\''")?;
        }
        output.write_all(part)?;
    }
    output.write_all(b"'")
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
