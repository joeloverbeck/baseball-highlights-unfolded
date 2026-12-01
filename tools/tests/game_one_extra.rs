//! `scripts/native-buy-round --game-one --extra-inning`'s desktop checks, ported from
//! `scripts/native_game_one.py`'s `extra_inning_desktop`: each capture is
//! `capture_review` with a `ready` that first needs the Scorebook's gold border at
//! match-study (300, 786). The frames are synthetic, painted at the client pixels
//! `native_glove.design_point((1080, 720), x, y)` gives, and the expected verdicts are
//! what Python's predicates give for the same frames.
mod common;

use common::{built, fill, grade, save};
use image::{Rgb, RgbImage};

const BOARD: Rgb<u8> = Rgb([21, 40, 47]);
const PAPER: Rgb<u8> = Rgb([235, 214, 176]);
const GOLD: Rgb<u8> = Rgb([245, 199, 122]);
const PANEL: Rgb<u8> = Rgb([32, 56, 62]);
const FRAME: Rgb<u8> = Rgb([81, 107, 101]);

/// A 1080 × 720 regulation desk as `capture_review` waits for it: the lower board at
/// (10, 636), both face borders at (78, 510) and (548, 510) and a rendered park,
/// with the Scorebook's gold border at (169, 498).
fn desk() -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BOARD);
    for x in [78, 548] {
        image.put_pixel(x, 510, FRAME);
    }
    for y in 143..483 {
        for x in 22..604 {
            image.put_pixel(x, y, Rgb([(x * 7 % 251) as u8, (y * 5 % 241) as u8, 90]));
        }
    }
    image.put_pixel(169, 500, GOLD);
    image
}

/// Both singles on paper at (641, 257) and (862, 257), stroked at (737, 252) and
/// (957, 252), their actions at row 803, (641, 508) and (862, 508), on the panel.
fn singles() -> RgbImage {
    let mut image = desk();
    for (x, stroke) in [(641, 737), (862, 957)] {
        image.put_pixel(x, 257, PAPER);
        image.put_pixel(stroke, 252, PAPER);
        image.put_pixel(x, 508, PANEL);
    }
    image
}

/// Grade `image` against `check` with `verdict`, and require that verdict, naming
/// the part that `failed` for a rejection.
fn expect(check: &str, image: &RgbImage, verdict: &str, failed: Option<&str>) {
    let scratch = built();
    let capture = save(scratch.path(), "capture.png", image);
    let (status, stdout, _) = grade(&[check, &format!("--{verdict}"), &capture]);
    let reason = failed.map_or(String::new(), |part| format!(" (failed: {part})"));
    assert_eq!(
        stdout,
        format!("ok       {verdict} {capture}{reason}\nFrame check holds for {check}.\n"),
        "{check}"
    );
    assert_eq!(status, 0, "{check}");
}

/// Without the gold border, every extra-inning capture's `ready` fails.
fn without_border(mut image: RgbImage) -> RgbImage {
    image.put_pixel(169, 500, BOARD);
    image
}

#[test]
fn the_visitor_observes_the_reveal_with_no_choices() {
    expect("game_one.extra_reveal", &desk(), "accept", None);
    // The border may sit two pixels above or below its point.
    let mut raised = without_border(desk());
    raised.put_pixel(169, 496, GOLD);
    expect("game_one.extra_reveal", &raised, "accept", None);
    let mut beyond = without_border(desk());
    beyond.put_pixel(169, 495, GOLD);
    expect("game_one.extra_reveal", &beyond, "reject", Some("ready"));
    let mut offered = desk();
    offered.put_pixel(862, 262, PAPER);
    expect("game_one.extra_reveal", &offered, "reject", Some("ready"));
    let mut bare = desk();
    fill(&mut bare, (22, 143), (604, 483), BOARD);
    expect("game_one.extra_reveal", &bare, "reject", Some("stadium"));
}

#[test]
fn home_selects_the_first_single_at_the_extra_inning_action_row() {
    expect("game_one.extra_glove_pending", &singles(), "accept", None);
    expect(
        "game_one.extra_glove_pending",
        &without_border(singles()),
        "reject",
        Some("ready"),
    );
    let mut selected = singles();
    selected.put_pixel(737, 252, GOLD);
    selected.put_pixel(641, 508, GOLD);
    expect("game_one.extra_glove_selected", &selected, "accept", None);
    expect(
        "game_one.extra_glove_selected",
        &without_border(selected.clone()),
        "reject",
        Some("ready"),
    );
    expect(
        "game_one.extra_glove_pending",
        &selected,
        "reject",
        Some("ready"),
    );
    expect(
        "game_one.extra_glove_selected",
        &singles(),
        "reject",
        Some("ready"),
    );
    // The Visitor Save's row, 736, is not this desk's.
    let mut save_row = singles();
    save_row.put_pixel(641, 508, BOARD);
    save_row.put_pixel(641, 470, PANEL);
    expect(
        "game_one.extra_glove_pending",
        &save_row,
        "reject",
        Some("ready"),
    );
}

#[test]
fn the_settled_scorebook_shows_its_paper() {
    let mut settled = desk();
    settled.put_pixel(642, 260, PAPER);
    expect("game_one.extra_settled", &settled, "accept", None);
    expect(
        "game_one.extra_settled",
        &without_border(settled),
        "reject",
        Some("ready"),
    );
    expect("game_one.extra_settled", &desk(), "reject", Some("ready"));
}
