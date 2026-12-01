//! The default Buy Round route's frame checks, graded by `baseball-tools frame-check`
//! on synthetic frames of the route's 1280 × 800 window, painted from the points
//! and colours in `scripts/native_buy_round.py`: the red of (966, 628) above 230 on
//! the opening, (36, 60, 64) at (51, 208) on the completed matchup, and, from
//! `native_signing.py`, frame runs below 53 % of the height and the Finish paper
//! (235, 214, 176) on row `round(76 × 1.111…)` = 84.
//! That Python file is readable at commit `ca9a65f`.
mod common;

use common::{built, holds, paint, verdicts, window};
use image::{Rgb, RgbImage};

#[test]
fn the_opening_waits_for_a_lit_sf_first_button() {
    let scratch = built();
    let base = scratch.path().display();
    let mut lit = window();
    lit.put_pixel(966, 628, Rgb([231, 0, 0]));
    lit.save(scratch.path().join("lit.png")).unwrap();
    let mut dim = window();
    dim.put_pixel(966, 628, Rgb([230, 255, 255]));
    dim.save(scratch.path().join("dim.png")).unwrap();
    // The button's own point, 13 below the pixel read, does not count.
    let mut below = window();
    below.put_pixel(966, 641, Rgb([255, 0, 0]));
    below.save(scratch.path().join("below.png")).unwrap();

    let (status, stdout) = verdicts(
        "buy_round.opening",
        &format!("{base}/lit.png"),
        &format!("{base}/[bd]*.png"),
    );

    assert_eq!(
        stdout,
        format!(
            "ok       accept {base}/lit.png\n\
             ok       reject {base}/below.png (failed: SF first)\n\
             ok       reject {base}/dim.png (failed: SF first)\n\
             Frame check holds for buy_round.opening.\n"
        )
    );
    assert_eq!(status, 0);
}

#[test]
fn round_history_replaces_the_completed_matchup() {
    let scratch = built();
    let mut finished = window();
    finished.put_pixel(51, 208, Rgb([36, 60, 64]));
    finished.save(scratch.path().join("finished.png")).unwrap();
    let mut history = window();
    history.put_pixel(51, 208, Rgb([36, 60, 65]));
    history.save(scratch.path().join("history.png")).unwrap();

    let (finished, history) = ("finished.png", "history.png");
    let root = scratch.path();
    holds(
        root,
        "buy_round.finished",
        finished,
        history,
        "completed matchup",
    );
    let failed = "history over the matchup";
    holds(root, "buy_round.history", history, finished, failed);
}

/// The demotion board at 1280 × 800: six 120-pixel faces from x = 100, 150 apart,
/// framed on rows 100 and 300 and, when `replenished`, the market's on rows 430 and
/// 560, with `buttons` runs of Finish paper on row 84.
fn demotion_board(replenished: bool, buttons: u32) -> RgbImage {
    let frame = [81, 107, 101];
    let mut image = window();
    for face in 0..6 {
        let left = 100 + face * 150;
        let rows: &[u32] = if replenished {
            &[100, 300, 430, 560]
        } else {
            &[100, 300]
        };
        for &y in rows {
            paint(&mut image, y, left..left + 120, frame);
        }
    }
    for button in 0..buttons {
        let left = 700 + button * 150;
        paint(&mut image, 84, left..left + 60, [235, 214, 176]);
    }
    image
}

#[test]
fn the_pending_demotion_and_its_finish_row_are_graded_at_the_routes_size() {
    let scratch = built();
    demotion_board(true, 2)
        .save(scratch.path().join("pending.png"))
        .unwrap();
    demotion_board(false, 2)
        .save(scratch.path().join("unreplenished.png"))
        .unwrap();
    demotion_board(true, 1)
        .save(scratch.path().join("one-button.png"))
        .unwrap();
    let root = scratch.path();
    let failed = "secondary offers";
    holds(
        root,
        "signing.pending_demotion",
        "pending.png",
        "unreplenished.png",
        failed,
    );
    let failed = "two finish buttons";
    holds(
        root,
        "signing.finish_buttons",
        "pending.png",
        "one-button.png",
        failed,
    );
}
