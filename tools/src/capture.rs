//! `scripts/native-capture`: open a seeded deal or a copy of a save in the ordinary
//! desktop app and capture it.
//!
//! For a one-off look at a position the named routes do not reach: each size gets a
//! settled full-window capture, a capture after each click, and with `--crop header`
//! the top 56 opening-design units, which hold no card faces. Clicks wait for a
//! changed frame to settle. If the frame stays unchanged until the deadline, the
//! step keeps that frame and reports it. The app runs on a scratch copy and the
//! copy must stay unchanged unless `--allow-change` is given.
//!
//! Python's `scripts/native_capture.py`, readable at commit `ca9a65f`, defined what it does.
use crate::{
    checks::{Part, first_failure, more_colours_than, round, scale},
    desktop::{self, Desktop, Launch},
    source::{Executable, collection, evidence_directory},
    wait::{TIMEOUT, wait_for_optional},
};
use anyhow::{Context, Result, ensure};
use image::{RgbImage, imageops};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use unfolded_dev_tools::digest;

const LAUNCHER: &str = "scripts/native-capture";
/// Any window of the desktop app, whatever its launch mode.
const ANY_TITLE: &str = "Baseball Highlights / .*";
const DEFAULT_SIZE: (u32, u32) = (1080, 720);

/// Python's `rendered`: a drawn frame has many colours; an unpainted client has a
/// handful. Pillow's `image.getcolors(64) is None`.
pub const RENDERED: &[Part] = &[("rendered", |image| {
    more_colours_than(
        image,
        (0, 0),
        (i64::from(image.width()), i64::from(image.height())),
        64,
    )
})];

#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("start").required(true).args(["seed", "save"])))]
pub struct Args {
    /// Deal a fresh Expert game one from this seed
    #[arg(long, allow_negative_numbers = true)]
    seed: Option<i128>,
    /// Open a scratch copy of this save
    #[arg(long)]
    save: Option<PathBuf>,
    /// A review option the save needs to reopen, such as --review-last-free-agent; repeatable
    #[arg(long = "launch-option", requires = "save", allow_hyphen_values = true)]
    launch_options: Vec<String>,
    /// Client size such as 1080x720; repeat for several (default 1080x720)
    #[arg(long, value_parser = size)]
    size: Vec<(u32, u32)>,
    /// The seat whose window to open
    #[arg(long, default_value = "sf", value_parser = ["sf", "ny"])]
    seat: String,
    /// Client pixel X,Y to click after the first capture; repeatable, one --size only
    #[arg(long, value_parser = point, allow_hyphen_values = true)]
    click: Vec<(i64, i64)>,
    /// Also save the header strip of each capture
    #[arg(long, value_enum)]
    crop: Option<Crop>,
    /// Let the clicks make a move
    #[arg(long)]
    allow_change: bool,
    /// The audited owner-local art collection
    #[arg(long)]
    assets: Option<PathBuf>,
    /// An existing desktop build to use instead of building
    #[arg(long)]
    executable: Option<PathBuf>,
    /// Launch with an opposing manager (e.g. codex) to capture the Combined Press Box
    #[arg(long)]
    opponent: Option<String>,
    /// Display name for the opposing manager (requires --opponent)
    #[arg(long, requires = "opponent")]
    manager_name: Option<String>,
}

/// What `--crop` also saves: Python's only choice, the header strip.
#[derive(Clone, Copy, clap::ValueEnum)]
enum Crop {
    Header,
}

/// Python's `size`: `WIDTHxHEIGHT`, either case.
fn size(text: &str) -> Result<(u32, u32), String> {
    let text = text.to_lowercase();
    let mut values = text.split('x').map(|value| value.trim().parse::<u32>());
    match (values.next(), values.next(), values.next()) {
        (Some(Ok(width)), Some(Ok(height)), None) => Ok((width, height)),
        _ => Err(format!("invalid size value: '{text}'")),
    }
}

/// Python's `point`: `X,Y`.
fn point(text: &str) -> Result<(i64, i64), String> {
    let mut values = text.split(',').map(|value| value.trim().parse::<i64>());
    match (values.next(), values.next(), values.next()) {
        (Some(Ok(x)), Some(Ok(y)), None) => Ok((x, y)),
        _ => Err(format!("invalid point value: '{text}'")),
    }
}

/// Python's `header`: the top 56 of the 1080 × 720 opening design's units, scaled to
/// fit the frame and centred vertically, across the frame's whole width.
pub fn header(image: &RgbImage) -> RgbImage {
    let (width, height) = image.dimensions();
    let scale = scale((width, height));
    let top = round((f64::from(height) - 720.0 * scale) / 2.0);
    let strip = round(56.0 * scale);
    imageops::crop_imm(image, 0, top as u32, width, strip as u32).to_image()
}

pub fn run(args: Args) -> Result<ExitCode> {
    let sizes = if args.size.is_empty() {
        vec![DEFAULT_SIZE]
    } else {
        args.size.clone()
    };
    ensure!(
        args.click.is_empty() || sizes.len() == 1,
        "Client-pixel clicks need exactly one --size"
    );
    let widest = sizes.iter().map(|size| size.0).max().unwrap_or(0).max(1280);
    let tallest = sizes.iter().map(|size| size.1).max().unwrap_or(0).max(800);
    desktop::check_display(LAUNCHER, (widest, tallest))?;

    let built = Executable::select(args.executable.as_deref(), None)?;
    let root = evidence_directory("baseball-native-capture-")?;
    println!("Capture evidence {}", root.display());
    built.record(&root)?;
    let executable = built.retain(&root)?.path;
    let assets = collection(args.assets.as_deref())?;
    for size in sizes {
        open_and_capture(
            &executable,
            &assets,
            &root.join(format!("{}x{}", size.0, size.1)),
            size,
            &args,
        )?;
    }
    Ok(ExitCode::SUCCESS)
}

/// One client size: launch on a scratch save, capture the settled window, click and
/// capture again, close, and require the scratch save to be unchanged.
fn open_and_capture(
    executable: &Path,
    assets: &Path,
    root: &Path,
    (width, height): (u32, u32),
    args: &Args,
) -> Result<()> {
    fs::create_dir(root).with_context(|| format!("Cannot create {}", root.display()))?;
    let save = root.join("scratch.json");
    let seed = args.seed.map(|seed| seed.to_string());
    let mode: Vec<&str> = match &seed {
        Some(seed) => vec!["--seed", seed],
        None => {
            let source = args
                .save
                .as_deref()
                .expect("clap requires --seed or --save");
            fs::copy(source, &save)
                .with_context(|| format!("Cannot copy the save {}", source.display()))?;
            args.launch_options.iter().map(String::as_str).collect()
        }
    };
    let log = root.join("desktop.log");
    let mut launch = Launch::new(executable, &save, &log, ANY_TITLE)
        .mode(&mode)
        .seat(&args.seat)
        .assets(Some(assets))
        .origin((0, 0))
        .startup(Duration::from_secs(30));
    let socket_dir = root.join("sockets");
    let manager_dir = root.join("managers");
    if let Some(provider) = args.opponent.as_deref() {
        launch = launch.opponent(
            provider,
            args.manager_name.as_deref(),
            Some(&socket_dir),
            Some(&manager_dir),
        );
    }
    let desktop = Desktop::launch(launch)?;
    let size = (width, height);
    desktop.resize_to(
        size,
        Some((0, 0)),
        &format!("actual {width} × {height} client"),
    )?;
    let before = digest(&save)?;
    let mut shots = vec![desktop.capture_settled(size, &root.join("step-0.png"), RENDERED)?];
    for (step, &target) in (1..).zip(&args.click) {
        shots.push(capture_click(
            &root.join(format!("step-{step}.png")),
            TIMEOUT,
            || desktop.frame(size),
            || desktop.click(target, 1),
        )?);
    }
    desktop.close()?;
    if !args.allow_change {
        ensure!(
            digest(&save)? == before,
            "The clicks changed the scratch save in {}",
            root.display()
        );
    }
    if let Some(Crop::Header) = args.crop {
        for (step, shot) in shots.iter().enumerate() {
            header(shot).save(root.join(format!("step-{step}-header.png")))?;
        }
    }
    println!(
        "{width} × {height}: {} captures in {}",
        shots.len(),
        root.display()
    );
    Ok(())
}

fn capture_click(
    path: &Path,
    timeout: Duration,
    mut grab: impl FnMut() -> Result<RgbImage>,
    click: impl FnOnce() -> Result<()>,
) -> Result<RgbImage> {
    let before = grab()?;
    click()?;

    let description = format!("a changed, settled frame. See {}", path.display());
    let mut latest = None;
    let mut saw_change = false;
    let result = wait_for_optional(&description, timeout, || {
        let frame = grab()?;
        let changed = frame != before;
        saw_change |= changed;
        let settled =
            changed && latest.as_ref() == Some(&frame) && first_failure(RENDERED, &frame).is_none();
        latest = Some(frame);
        Ok(settled.then_some(()))
    });
    if let Some(frame) = &latest {
        frame.save(path)?;
    }
    let settled = result?;
    let frame = latest.with_context(|| format!("No frame captured. See {}", path.display()))?;
    if settled.is_none() {
        ensure!(
            !saw_change && first_failure(RENDERED, &frame).is_none(),
            "Timed out waiting for {description}"
        );
        eprintln!("{}: frame did not change after click", path.display());
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    use std::cell::Cell;

    fn rendered_frame(screen: u8) -> RgbImage {
        RgbImage::from_fn(65, 1, |x, _| Rgb([x as u8, screen, 0]))
    }

    #[test]
    fn capture_click_skips_a_settled_pre_click_frame() {
        let evidence = tempfile::tempdir().unwrap();
        let path = evidence.path().join("step-1.png");
        let before = rendered_frame(1);
        let after = rendered_frame(2);
        let mut frames = [&before, &before, &after, &after].into_iter();
        let clicked = Cell::new(false);

        let saved = capture_click(
            &path,
            Duration::from_secs(5),
            || {
                if clicked.get() {
                    Ok(frames.next().expect("the final frames settle").clone())
                } else {
                    Ok(before.clone())
                }
            },
            || {
                clicked.set(true);
                Ok(())
            },
        )
        .unwrap();

        assert_eq!(saved, after);
        assert_eq!(image::open(&path).unwrap().to_rgb8(), after);
    }

    #[test]
    fn capture_click_keeps_the_unchanged_frame_at_the_deadline() {
        let evidence = tempfile::tempdir().unwrap();
        let path = evidence.path().join("step-1.png");
        let unchanged = rendered_frame(1);

        let saved = capture_click(
            &path,
            Duration::from_millis(300),
            || Ok(unchanged.clone()),
            || Ok(()),
        )
        .unwrap();

        assert_eq!(saved, unchanged);
        assert_eq!(image::open(&path).unwrap().to_rgb8(), unchanged);
    }
}
