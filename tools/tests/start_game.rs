//! `scripts/native-buy-round --start-game`'s frame checks, graded through
//! `baseball-tools frame-check`. The frames are synthetic 1080 × 720 pictures painted
//! at the points `scripts/native_game_start.py`'s closures sample:
//! `club_panel` (36, 60, 64) at (43, 187), `gold` at (464, 490) and `dugout_faces`
//! at x 145, 342, 540, 738 and 935 on y 324.
use image::{Rgb, RgbImage};
use std::{fs, path::Path, process::Command};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const BACKGROUND: Rgb<u8> = Rgb([12, 32, 36]);
const FACES: [u32; 5] = [145, 342, 540, 738, 935];

/// The club panel beside the matchup, with SF's Start Game 2 lit gold or not.
fn matchup(gold: bool) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BACKGROUND);
    image.put_pixel(43, 187, Rgb([36, 60, 64]));
    if gold {
        image.put_pixel(464, 490, Rgb([245, 199, 122]));
    } else {
        image.put_pixel(464, 490, Rgb([201, 151, 150]));
    }
    image
}

/// An open Dugout: the panel covered and a face at each of the five slots.
fn dugout() -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BACKGROUND);
    image.put_pixel(43, 187, Rgb([230, 220, 200]));
    for x in FACES {
        image.put_pixel(x, 324, Rgb([230, 220, 200]));
    }
    image
}

fn grade(check: &str, accept: &str, reject: &str) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["frame-check", check, "--accept", accept, "--reject", reject])
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

fn evidence(frames: &[(&str, RgbImage)]) -> tempfile::TempDir {
    let scratch = tempfile::tempdir().unwrap();
    fs::write(
        scratch.path().join("source.txt"),
        format!("commit {COMMIT}\n"),
    )
    .unwrap();
    for (name, frame) in frames {
        frame.save(scratch.path().join(name)).unwrap();
    }
    scratch
}

fn holds(root: &Path, check: &str, accept: &str, reject: &str, failed: &str) {
    let base = root.display();
    let (status, stdout) = grade(
        check,
        &format!("{base}/{accept}"),
        &format!("{base}/{reject}"),
    );
    assert_eq!(
        stdout,
        format!(
            "ok       accept {base}/{accept}\n\
             ok       reject {base}/{reject} (failed: {failed})\n\
             Frame check holds for {check}.\n"
        )
    );
    assert_eq!(status, 0);
}

#[test]
fn only_sf_sees_start_game_two_lit_beside_the_matchup() {
    let scratch = evidence(&[("sf.png", matchup(true)), ("ny.png", matchup(false))]);
    let root = scratch.path();
    holds(
        root,
        "start_game.matchup_sf",
        "sf.png",
        "ny.png",
        "gold start",
    );
    holds(
        root,
        "start_game.matchup_ny",
        "ny.png",
        "sf.png",
        "no gold start",
    );
}

#[test]
fn an_open_dugout_covers_the_club_panel_with_five_faces() {
    let mut empty_slot = dugout();
    empty_slot.put_pixel(FACES[3], 324, Rgb([64, 94, 99]));
    let scratch = evidence(&[
        ("open.png", dugout()),
        ("closed.png", matchup(true)),
        ("empty-slot.png", empty_slot),
    ]);
    let root = scratch.path();
    holds(
        root,
        "start_game.dugout_faces",
        "open.png",
        "closed.png",
        "club panel hidden",
    );
    holds(
        root,
        "start_game.dugout_faces",
        "open.png",
        "empty-slot.png",
        "five faces",
    );
}

#[test]
fn the_club_panel_shows_while_waiting_and_leaves_once_game_two_starts() {
    let scratch = evidence(&[("waiting.png", matchup(false)), ("started.png", dugout())]);
    let root = scratch.path();
    holds(
        root,
        "start_game.club_panel",
        "waiting.png",
        "started.png",
        "club panel",
    );
    holds(
        root,
        "start_game.started",
        "started.png",
        "waiting.png",
        "club panel hidden",
    );
}
