//! `baseball-tools frame-check` grades the Glove desk's checks, ported from
//! `scripts/native_glove.py`. The frames are synthetic 1080 × 720 desks painted at
//! the client pixels Python's `design_point` gives for that size, printed by
//! `native_glove.design_point((1080, 720), x, y)` and `design_rect`: the lower board
//! at (10, 636), the face borders at (78, 510) and (548, 510), the park
//! (22, 143)–(604, 483), the outcome cards at (641, 257) and (862, 257) with their
//! strokes at (737, 252) and (957, 252), their actions at (641, 421) and (862, 421)
//! and their focus rings at (737, 249) and (957, 249), the Use Glove focus below box
//! 2 at (957, 395), the batter's focus at (548, 506), the batter's help at (593, 205),
//! the defender's at (285, 206), and the runners on first and second at (366, 364)
//! and (313, 326).
use image::{Rgb, RgbImage};
use std::{fs, path::Path, process::Command};

const BOARD: Rgb<u8> = Rgb([21, 40, 47]);
const PAPER: Rgb<u8> = Rgb([235, 214, 176]);
const GOLD: Rgb<u8> = Rgb([245, 199, 122]);
const PANEL: Rgb<u8> = Rgb([32, 56, 62]);
const FRAME: Rgb<u8> = Rgb([81, 107, 101]);
const FOCUS: Rgb<u8> = Rgb([255, 242, 205]);
const HELP: Rgb<u8> = Rgb([248, 238, 217]);

fn fill(
    image: &mut RgbImage,
    (left, top): (u32, u32),
    (right, bottom): (u32, u32),
    colour: Rgb<u8>,
) {
    for y in top..bottom {
        for x in left..right {
            image.put_pixel(x, y, colour);
        }
    }
}

/// A resolved desk: the board, both face borders, a rendered park and no outcome
/// cards.
fn resolved() -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BOARD);
    for x in [78, 548] {
        image.put_pixel(x, 510, FRAME);
    }
    for y in 143..483 {
        for x in 22..604 {
            image.put_pixel(x, y, Rgb([128 + (x % 64) as u8, 64 + (y % 64) as u8, 60]));
        }
    }
    image
}

/// SF's pending desk: both outcome cards on paper, neither selected.
fn pending() -> RgbImage {
    let mut image = resolved();
    fill(&mut image, (630, 255), (700, 300), PAPER);
    fill(&mut image, (850, 255), (920, 300), PAPER);
    for x in [737, 957] {
        image.put_pixel(x, 252, PAPER);
    }
    for x in [641, 862] {
        image.put_pixel(x, 421, PANEL);
    }
    image
}

/// SF's desk with box `selected` previewed.
fn previewed(selected: u32) -> RgbImage {
    let mut image = pending();
    let (stroke, action) = if selected == 1 {
        (737, 641)
    } else {
        (957, 862)
    };
    image.put_pixel(stroke, 252, GOLD);
    image.put_pixel(action, 421, GOLD);
    image
}

fn pawn(image: &mut RgbImage, (x, y): (u32, u32)) {
    fill(image, (x - 5, y - 5), (x + 6, y + 6), Rgb([20, 80, 200]));
}

struct Evidence(tempfile::TempDir);

impl Evidence {
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        fs::write(
            scratch.path().join("source.txt"),
            "commit 0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();
        Self(scratch)
    }

    fn save(&self, name: &str, image: &RgbImage) -> String {
        let path = self.0.path().join(name);
        image.save(&path).unwrap();
        path.display().to_string()
    }
}

/// Grade one capture against `check`, expecting `verdict` and, for a rejection, the
/// named part; return the line printed.
fn grade(check: &str, capture: &str, verdict: &str, failed: Option<&str>) {
    let flag = if verdict == "accept" {
        "--accept"
    } else {
        "--reject"
    };
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["frame-check", check, flag, capture])
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let reason = failed.map_or(String::new(), |part| format!(" (failed: {part})"));
    assert_eq!(
        stdout,
        format!("ok       {verdict} {capture}{reason}\nFrame check holds for {check}.\n"),
        "{check} on {}",
        Path::new(capture).display()
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn the_pending_desk_offers_both_outcomes_with_neither_selected() {
    let evidence = Evidence::new();
    let capture = evidence.save("sf-pending.png", &pending());

    grade("glove.pending", &capture, "accept", None);
    grade("glove.selected_1", &capture, "reject", Some("ready"));
    grade("glove.ny_pending", &capture, "reject", Some("ready"));
    grade("glove.no_choices", &capture, "reject", Some("no choices"));
    grade("glove.faces_visible", &capture, "accept", None);
    grade("glove.stadium_rendered", &capture, "accept", None);
}

#[test]
fn a_preview_strokes_its_box_and_lights_its_action() {
    let evidence = Evidence::new();
    let second = evidence.save("sf-preview-1.png", &previewed(2));

    grade("glove.selected_2", &second, "accept", None);
    grade("glove.selected_1", &second, "reject", Some("ready"));
    grade("glove.pending", &second, "reject", Some("ready"));

    let mut moved = previewed(2);
    moved.put_pixel(957, 397, FOCUS);
    let moved = evidence.save("sf-selected-with-focus-moved.png", &moved);
    grade("glove.focus_moved_2", &moved, "accept", None);
    grade("glove.focus_moved_1", &moved, "reject", Some("ready"));
}

#[test]
fn keyboard_focus_and_help_are_read_at_their_own_points() {
    let evidence = Evidence::new();
    let mut focused = pending();
    focused.put_pixel(737, 247, FOCUS);
    let focused = evidence.save("sf-keyboard-box-1.png", &focused);
    grade("glove.keyboard_box_1", &focused, "accept", None);
    grade("glove.keyboard_box_2", &focused, "reject", Some("ready"));

    let mut help = pending();
    help.put_pixel(548, 508, FOCUS);
    help.put_pixel(593, 205, HELP);
    let help = evidence.save("sf-batter-help.png", &help);
    grade("glove.batter_help", &help, "accept", None);
    grade("glove.batter_dismissed", &help, "reject", Some("ready"));
    grade("glove.defender_help", &help, "reject", Some("ready"));
}

#[test]
fn the_resolved_desk_needs_the_park_and_the_right_runners() {
    let evidence = Evidence::new();
    let mut single = resolved();
    pawn(&mut single, (366, 364));
    let single = evidence.save("sf-resolved.png", &single);
    grade("glove.resolved_2", &single, "accept", None);
    grade("glove.resolved_1", &single, "reject", Some("ready"));
    grade("glove.ny_pending", &single, "accept", None);

    let mut stranded = resolved();
    pawn(&mut stranded, (313, 326));
    let stranded = evidence.save("stranded.png", &stranded);
    grade("glove.resolved_1", &stranded, "reject", Some("ready"));

    let mut empty = resolved();
    fill(&mut empty, (22, 143), (604, 483), BOARD);
    let empty = evidence.save("empty-park.png", &empty);
    grade("glove.resolved_1", &empty, "reject", Some("stadium"));
    grade("glove.stadium_rendered", &empty, "reject", Some("stadium"));

    let mut unpainted = resolved();
    unpainted.put_pixel(10, 636, PANEL);
    let unpainted = evidence.save("unpainted.png", &unpainted);
    grade(
        "glove.resolved_1",
        &unpainted,
        "reject",
        Some("lower board"),
    );
}
