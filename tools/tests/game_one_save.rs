//! `scripts/native-buy-round --game-one`'s regulation, Visitor Save and extra-inning
//! commitment checks and readings, ported from `scripts/native_game_one.py`. The
//! frames are synthetic, painted at the client pixels Python gives at each size:
//! `native_glove.design_point((1080, 720), x, y)` for the match study, Python's
//! `extra_desk`, `extra_face_point` and `OpeningDesk` for the others. Expected
//! messages are Python's for the same frames.
//! That Python file is readable at commit `ca9a65f`.
mod common;

use baseball_tools::game_one::{
    ExtraDesk, check_save_projections, extra_outlined, read_save_checkpoint, regulation_hand,
};
use common::{BOARD, DESK_GOLD, DISABLED, FRAME, GOLD, HELP_PAPER as HELP, PANEL, PAPER};
use common::{SCOREBOOK_POINTS, desk, expect, fill, noise, paint_scorebook, verdict};
use image::{Rgb, RgbImage};
use std::fs;

/// Both Save targets with the unified single Use Glove button at `action_y=723`,
/// client row 463.
fn targets() -> RgbImage {
    common::targets(463)
}

#[test]
fn the_pending_save_waits_for_no_choices_and_a_runner_on_first() {
    let mut pending = desk();
    fill(&mut pending, (361, 359), (372, 370), Rgb([20, 80, 200]));
    expect("game_one.save_pending", &pending, "accept", None);
    expect("game_one.save_pending", &desk(), "reject", Some("ready"));
    let mut offered = pending.clone();
    offered.put_pixel(709, 259, PAPER);
    expect("game_one.save_pending", &offered, "reject", Some("ready"));
    let mut bare = pending;
    fill(&mut bare, (22, 143), (604, 483), BOARD);
    expect("game_one.save_pending", &bare, "reject", Some("stadium"));
}

#[test]
fn the_save_sources_wait_for_the_painted_back_and_on_deck_help() {
    let mut sources = desk();
    noise(&mut sources, (817, 296), (873, 392));
    expect("game_one.save_sources", &sources, "accept", None);
    let mut plain = desk();
    fill(&mut plain, (817, 296), (873, 392), PANEL);
    expect("game_one.save_sources", &plain, "reject", Some("ready"));

    let mut help = desk();
    help.put_pixel(956, 530, HELP);
    expect("game_one.save_on_deck_help", &help, "accept", None);
    expect(
        "game_one.save_on_deck_help",
        &desk(),
        "reject",
        Some("ready"),
    );
}

#[test]
fn save_targets_read_their_actions_at_the_saves_row() {
    expect("game_one.save_glove_pending", &targets(), "accept", None);
    let mut selected = targets();
    selected.put_pixel(971, 252, GOLD);
    selected.put_pixel(889, 463, GOLD);
    expect("game_one.save_glove_selected", &selected, "accept", None);
    expect(
        "game_one.save_glove_pending",
        &selected,
        "reject",
        Some("ready"),
    );
    expect(
        "game_one.save_glove_selected",
        &targets(),
        "reject",
        Some("ready"),
    );
    // Moving the action off row 723 fails the check.
    let mut wrong_row = targets();
    wrong_row.put_pixel(889, 463, BOARD);
    wrong_row.put_pixel(889, 421, PANEL);
    expect(
        "game_one.save_glove_pending",
        &wrong_row,
        "reject",
        Some("ready"),
    );
}

#[test]
fn the_final_scorebook_is_read_at_its_paper() {
    let mut last = desk();
    paint_scorebook(&mut last);
    expect("game_one.save_final", &last, "accept", None);
    expect("game_one.save_final", &desk(), "reject", Some("ready"));
    // Each paper point is needed.
    for (x, y) in SCOREBOOK_POINTS {
        let mut missing = last.clone();
        missing.put_pixel(x, y, BOARD);
        expect("game_one.save_final", &missing, "reject", Some("ready"));
    }
}

/// #157: the Save targets' paper covers the Scorebook's first point, so the pending
/// and selected desks before Use Glove must not pass as final.
#[test]
fn the_save_glove_desk_is_not_the_final_scorebook() {
    let mut pending = targets();
    let (x, y) = SCOREBOOK_POINTS[0];
    pending.put_pixel(x, y, PAPER);
    expect("game_one.save_final", &pending, "reject", Some("ready"));
    let mut selected = pending;
    selected.put_pixel(971, 252, GOLD);
    selected.put_pixel(889, 463, GOLD);
    expect("game_one.save_final", &selected, "reject", Some("ready"));
}

/// `OpeningDesk((1280, 800))` puts the readings at (51, 597) and Set On Deck at
/// (872, 743).
#[test]
fn the_fresh_opening_needs_its_readings_and_set_on_deck_disabled() {
    let opening = |readings: bool, set_on_deck: Rgb<u8>| {
        let mut image = RgbImage::from_pixel(1280, 800, Rgb([1, 2, 3]));
        if readings {
            image.put_pixel(51, 597, Rgb([23, 50, 56]));
        }
        image.put_pixel(872, 743, set_on_deck);
        image
    };
    expect(
        "game_one.fresh_opening",
        &opening(true, DISABLED),
        "accept",
        None,
    );
    expect(
        "game_one.fresh_opening",
        &opening(false, DISABLED),
        "reject",
        Some("readings"),
    );
    expect(
        "game_one.fresh_opening",
        &opening(true, DESK_GOLD),
        "reject",
        Some("Set On Deck disabled"),
    );
}

/// Python's `extra_desk` at each size: the desk and field widths, the three face
/// points, Commit from hand's and Pinch hit's points and the selection outlines'.
#[test]
fn the_extra_inning_desk_returns_pythons_points_at_every_size() {
    type Point = (i64, i64);
    /// A size, the desk and field widths, faces, Commit, Pinch hit and outlines.
    type Desk = ((u32, u32), f64, f64, [Point; 3], Point, Point, [Point; 3]);
    let expected: [Desk; 5] = [
        (
            (1080, 720),
            1080.0,
            328.0,
            [(493, 300), (721, 300), (949, 300)],
            (855, 666),
            (670, 666),
            [(380, 300), (608, 300), (836, 300)],
        ),
        (
            (1280, 800),
            1152.0,
            366.0,
            [(596, 333), (862, 333), (1129, 333)],
            (1030, 740),
            (824, 740),
            [(464, 333), (731, 333), (997, 333)],
        ),
        (
            (3840, 2160),
            1280.0,
            434.0,
            [(1842, 900), (2622, 900), (3402, 900)],
            (3165, 1998),
            (2610, 1998),
            [(1456, 900), (2236, 900), (3016, 900)],
        ),
        (
            (3756, 2074),
            1280.0,
            434.0,
            [(1803, 864), (2552, 864), (3301, 864)],
            (3073, 1918),
            (2541, 1918),
            [(1433, 864), (2182, 864), (2931, 864)],
        ),
        (
            (3440, 1440),
            1280.0,
            434.0,
            [(1668, 600), (2188, 600), (2708, 600)],
            (2550, 1332),
            (2180, 1332),
            [(1411, 600), (1931, 600), (2451, 600)],
        ),
    ];
    for (size, width, field, faces, commit, pinch, outlines) in expected {
        let desk = ExtraDesk::new(size);
        assert_eq!((desk.width, desk.field), (width, field), "{size:?}");
        assert_eq!(
            [0, 1, 2].map(|slot| desk.face_point(slot)),
            faces,
            "{size:?}"
        );
        assert_eq!(
            (desk.commit(), desk.pinch_hit()),
            (commit, pinch),
            "{size:?}"
        );
        let outline = |slot| desk.at(desk.face(slot).0 - 4.5, 300.0);
        assert_eq!([0, 1, 2].map(outline), outlines, "{size:?}");
        // Each outline marks its own slot.
        let mut image = RgbImage::from_pixel(size.0, size.1, BOARD);
        let (x, y) = outlines[1];
        image.put_pixel(x as u32, y as u32, DESK_GOLD);
        assert_eq!(extra_outlined(&image), [1], "{size:?}");
    }
}

/// The 1080 × 720 commitment desk: the heading's crop starts at (384, 92), each of
/// the prompt's 27 characters advances 16 pixels, and the faces, Commit from hand
/// and Pinch hit are at Python's points.
fn commitment(heading: u32, ink: Rgb<u8>) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BOARD);
    image.put_pixel(386, 100, ink);
    image.put_pixel(386 + heading - 1, 104, ink);
    for x in [493, 721, 949] {
        noise(&mut image, (x - 20, 280), (x + 20, 320));
    }
    image.put_pixel(855, 666, DISABLED);
    image.put_pixel(670, 666, DISABLED);
    image
}

#[test]
fn the_commitment_desk_names_its_missing_part() {
    let check = "game_one.extra_commitment_opened";
    // Pillow's luminance makes (255, 212, 0) 201, ink; the older formula gave 200.
    let ink = Rgb([255, 212, 0]);
    expect(check, &commitment(432, ink), "accept", None);
    expect(check, &commitment(430, ink), "accept", None);
    expect(
        check,
        &commitment(429, ink),
        "reject",
        Some("commitment prompt"),
    );
    expect(
        check,
        &commitment(416, ink),
        "reject",
        Some("commitment prompt"),
    );
    expect(
        check,
        &commitment(432, Rgb([200, 200, 200])),
        "reject",
        Some("commitment prompt"),
    );
    let mut blank = commitment(432, ink);
    fill(&mut blank, (701, 280), (741, 320), PANEL);
    expect(check, &blank, "reject", Some("three painted hand faces"));
    let mut lit = commitment(432, ink);
    lit.put_pixel(855, 666, DESK_GOLD);
    expect(check, &lit, "reject", Some("Commit from hand disabled"));
    let mut pinch = commitment(432, ink);
    pinch.put_pixel(670, 666, Rgb([23, 50, 56]));
    expect(check, &pinch, "reject", Some("Pinch hit disabled"));
}

/// `regulation_desktop`'s `hand` capture at 1080 × 720: Python's `geometry` puts the
/// top faces at (636, 201, 760), (777, 201, 902) and (919, 201, 1044), each framed
/// by a run at least 12 pixels shorter than its width, the park at (22, 143)–(604,
/// 483), and reads the board at (313, 485).
#[test]
fn a_regulation_hand_needs_its_faces_the_park_and_the_board_below() {
    let mut image = desk();
    for (left, right) in [(636, 760), (777, 902), (919, 1044)] {
        fill(&mut image, (left, 202), (right - 12, 203), FRAME);
    }
    assert!(regulation_hand(&image, 3, 0).is_ok());
    assert_eq!(regulation_hand(&image, 4, 0), Err("faces"));
    let mut short = image.clone();
    short.put_pixel(919 + 111, 202, BOARD);
    assert_eq!(regulation_hand(&short, 3, 0), Err("faces"));
    let mut covered = image.clone();
    covered.put_pixel(313, 485, PANEL);
    assert_eq!(regulation_hand(&covered, 3, 0), Err("board"));
    fill(&mut image, (22, 143), (604, 483), PANEL);
    assert_eq!(regulation_hand(&image, 3, 0), Err("harbor"));
}

#[test]
fn regulation_clicks_the_shifted_one_card_hand() {
    let mut image = desk();
    assert_eq!(regulation_hand(&image, 1, 0), Err("faces"));

    // At 1080 × 720, NY's last hand in the retained step 26 capture starts on row 212.
    fill(&mut image, (636, 212), (760, 213), FRAME);
    let face = regulation_hand(&image, 1, 0).expect("NY's last card should be ready");
    assert_eq!(face.top_center(), (698, 212));
    assert_eq!(face.center(), (698, 299));
}

/// `check_save_projections` at 1080 × 720: each ticket's inner edge is read
/// from (704, 259) and (889, 259) down to row 448 (`action_top` 697), and ink below
/// it between x 704–868 and 889–1053.
#[test]
fn save_projections_need_each_card_and_no_ink_below_it() {
    let card = || {
        let mut image = RgbImage::from_pixel(1080, 720, BOARD);
        for x in [704, 889] {
            fill(&mut image, (x, 259), (x + 1, 400), PAPER);
        }
        image
    };
    let verdict = |image: &RgbImage| verdict(check_save_projections(image, 697.0));
    assert_eq!(verdict(&card()), "ok");
    let mut missing = card();
    fill(&mut missing, (889, 259), (890, 400), BOARD);
    assert_eq!(verdict(&missing), "Missing Glove projection card for box 2");
    let mut spilled = card();
    spilled.put_pixel(750, 401, Rgb([60, 40, 30]));
    assert_eq!(
        verdict(&spilled),
        "Glove projection text spills below box 1"
    );
    let mut close = card();
    close.put_pixel(750, 400, Rgb([60, 40, 30]));
    assert_eq!(
        verdict(&close),
        "ok",
        "ink beside the card's last row is not below it"
    );
    // Paper down to row 446 leaves an empty strip; to 447, Pillow's crop refused.
    let mut long = card();
    fill(&mut long, (704, 400), (705, 447), PAPER);
    assert_eq!(verdict(&long), "ok");
    long.put_pixel(704, 447, PAPER);
    assert_eq!(verdict(&long), "Coordinate 'lower' is less than 'upper'");
}

/// Python's `read_save_checkpoint` messages.
#[test]
fn a_replay_needs_a_complete_distinct_manager_checkpoint() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let message = |glove| verdict(read_save_checkpoint(root, glove).map(drop));
    let missing = format!("Missing completed manager evidence in {}", root.display());
    let incomplete = format!("Incomplete manager checkpoint in {}", root.display());
    assert_eq!(message(false), missing);
    fs::write(root.join("pending.json"), "pending").unwrap();
    fs::write(root.join("managers.json"), "pending").unwrap();
    assert_eq!(message(false), incomplete);
    fs::write(root.join("managers.json"), "committed").unwrap();
    assert_eq!(message(false), "ok");
    assert_eq!(message(true), missing);
    fs::write(root.join("glove.json"), "committed").unwrap();
    assert_eq!(message(true), incomplete);
    fs::write(root.join("glove.json"), "").unwrap();
    assert_eq!(message(true), incomplete);
    fs::write(root.join("glove.json"), "glove").unwrap();
    assert_eq!(message(true), "ok");
}
