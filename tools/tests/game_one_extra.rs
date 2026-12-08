//! `scripts/native-buy-round --game-one --extra-inning`'s desktop checks, ported from
//! `scripts/native_game_one.py`'s `extra_inning_desktop`: each capture is
//! `capture_review` with a `ready` that first needs the Scorebook's gold border at
//! match-study (300, 786). The frames are synthetic, painted at the client pixels
//! `native_glove.design_point((1080, 720), x, y)` gives, and the expected verdicts are
//! what Python's predicates give for the same frames.
//! That Python file is readable at commit `ca9a65f`.
mod common;

use common::{BOARD, GOLD, PANEL, PAPER, SCOREBOOK_POINTS, expect, fill, paint_scorebook};
use image::RgbImage;

/// The shared regulation desk with the Scorebook's gold border at (169, 518), here
/// two pixels below it.
fn desk() -> RgbImage {
    let mut image = common::desk();
    image.put_pixel(169, 520, GOLD);
    image
}

/// [`desk`] with both singles offered and the unified Use Glove action at `action_y=723`,
/// client row 463.
fn singles() -> RgbImage {
    let mut image = common::targets(463);
    image.put_pixel(169, 520, GOLD);
    image
}

/// Without the gold border, every extra-inning capture's `ready` fails.
fn without_border(mut image: RgbImage) -> RgbImage {
    image.put_pixel(169, 520, BOARD);
    image
}

#[test]
fn the_visitor_observes_the_reveal_with_no_choices() {
    expect("game_one.extra_reveal", &desk(), "accept", None);
    // The border may sit two pixels above or below its point.
    let mut raised = without_border(desk());
    raised.put_pixel(169, 516, GOLD);
    expect("game_one.extra_reveal", &raised, "accept", None);
    let mut beyond = without_border(desk());
    beyond.put_pixel(169, 515, GOLD);
    expect("game_one.extra_reveal", &beyond, "reject", Some("ready"));
    let mut offered = desk();
    offered.put_pixel(894, 259, PAPER);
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
    selected.put_pixel(786, 252, GOLD);
    selected.put_pixel(889, 463, GOLD);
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
    // Moving the action off row 723 fails the check.
    let mut wrong_row = singles();
    wrong_row.put_pixel(889, 463, BOARD);
    wrong_row.put_pixel(889, 470, PANEL);
    expect(
        "game_one.extra_glove_pending",
        &wrong_row,
        "reject",
        Some("ready"),
    );
}

#[test]
fn the_settled_scorebook_shows_its_paper() {
    let mut settled = desk();
    paint_scorebook(&mut settled);
    expect("game_one.extra_settled", &settled, "accept", None);
    expect(
        "game_one.extra_settled",
        &without_border(settled.clone()),
        "reject",
        Some("ready"),
    );
    expect("game_one.extra_settled", &desk(), "reject", Some("ready"));
    // Each paper point is needed.
    for (x, y) in SCOREBOOK_POINTS {
        let mut missing = settled.clone();
        missing.put_pixel(x, y, BOARD);
        expect("game_one.extra_settled", &missing, "reject", Some("ready"));
    }
}

/// #157: the Glove targets' paper covers the Scorebook's first point, so the pending
/// and selected desks before Use Glove must not pass as settled.
#[test]
fn the_glove_desk_is_not_the_settled_scorebook() {
    let mut pending = singles();
    let (x, y) = SCOREBOOK_POINTS[0];
    pending.put_pixel(x, y, PAPER);
    expect("game_one.extra_settled", &pending, "reject", Some("ready"));
    let mut selected = pending;
    selected.put_pixel(786, 252, GOLD);
    selected.put_pixel(889, 463, GOLD);
    expect("game_one.extra_settled", &selected, "reject", Some("ready"));
}
