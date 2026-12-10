use baseball_tools::{
    Result, bail,
    desktop::{Desktop, Launch, xdotool},
    ensure,
};
use image::{Rgb, RgbImage, imageops};
use std::{env, fs, path::PathBuf};

const SIZE: (u32, u32) = (1280, 800);
const GOLD: Rgb<u8> = Rgb([245, 199, 122]);

fn focused(frame: &RgbImage) -> bool {
    (645..=752).any(|y| *frame.get_pixel(1110, y) == GOLD)
}

fn draft_pixels(frame: &RgbImage) -> RgbImage {
    imageops::crop_imm(frame, 1000, 658, 253, 85).to_image()
}

fn main() -> Result<()> {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [game, assets, evidence] = args.as_slice() else {
        bail!("Usage: press_box_replay GAME ASSETS EVIDENCE_DIRECTORY");
    };
    let runtime = tempfile::Builder::new()
        .prefix("bh-replay.")
        .tempdir_in("/tmp")?;
    let save = evidence.join("scratch.json");
    let log = evidence.join("desktop.log");
    let sockets = runtime.path().join("sockets");
    let managers = runtime.path().join("managers");
    let desktop = Desktop::launch(
        Launch::new(game, &save, &log, "Baseball Highlights / .*")
            .mode(&["--seed", "61"])
            .seat("sf")
            .assets(Some(assets))
            .opponent("codex", None, Some(&sockets), Some(&managers))
            .origin((0, 0)),
    )?;
    desktop.resize_sync(SIZE)?;
    desktop.capture_until(SIZE, &evidence.join("01-toggle.png"), |frame| {
        (*frame.get_pixel(1204, 779) != Rgb([238, 193, 119])).then_some("Press Box toggle")
    })?;
    let save_before = fs::read(&save)?;

    desktop.capture_until_after(
        SIZE,
        &evidence.join("02-expanded.png"),
        || desktop.click((1204, 779), 1),
        |frame| (*frame.get_pixel(1267, 580) != Rgb([18, 32, 37])).then_some("expanded transcript"),
    )?;
    desktop.capture_until_after(
        SIZE,
        &evidence.join("03-focused.png"),
        || desktop.click((1105, 725), 1),
        |frame| (!focused(frame)).then_some("composer focus border"),
    )?;
    let draft = format!(
        "START MARKER. {}END MARKER.",
        "Watch the runner and read the signs. ".repeat(13),
    );
    desktop.capture_until_after(
        SIZE,
        &evidence.join("04-long-draft.png"),
        || xdotool(&["type", "--clearmodifiers", "--delay", "10", &draft]).map(drop),
        |frame| (*frame.get_pixel(1110, 645) != GOLD).then_some("composer at its height cap"),
    )?;

    desktop.move_pointer((1105, 711))?;
    // The height cap can render before the last typed characters.
    let bottom = desktop.capture_settled(
        SIZE,
        &evidence.join("04-settled-draft.png"),
        &[("composer at its height cap", |frame| {
            *frame.get_pixel(1110, 645) == GOLD
        })],
    )?;
    let bottom_pixels = draft_pixels(&bottom);
    xdotool(&["click", "--repeat", "18", "--delay", "60", "4"])?;
    let earlier =
        desktop.capture_until_from(SIZE, &evidence.join("05-wheel-up.png"), &bottom, |frame| {
            (draft_pixels(frame) == bottom_pixels).then_some("draft scroll position changed")
        })?;
    desktop.capture_until_after(
        SIZE,
        &evidence.join("06-blurred.png"),
        || desktop.key(&["Escape"]),
        |frame| focused(frame).then_some("composer unfocused"),
    )?;
    let refocused = desktop.capture_until_after(
        SIZE,
        &evidence.join("07-refocused.png"),
        || desktop.click((1105, 711), 1),
        |frame| (!focused(frame)).then_some("composer refocused"),
    )?;
    ensure!(
        draft_pixels(&earlier) == draft_pixels(&refocused),
        "refocusing moved the idle draft"
    );
    desktop.close()?;
    ensure!(
        fs::read(save)? == save_before,
        "the replay changed gameplay"
    );
    println!(
        "Passed Press Box mixed-input replay. {}",
        evidence.display()
    );
    Ok(())
}
