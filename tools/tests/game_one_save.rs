//! `scripts/native-buy-round --game-one`'s regulation, Visitor Save and extra-inning
//! commitment checks and readings, ported from `scripts/native_game_one.py`. The
//! frames are synthetic, painted at the client pixels Python gives at each size:
//! `native_glove.design_point((1080, 720), x, y)` for the match study, Python's
//! `extra_desk`, `extra_face_point` and `OpeningDesk` for the others. Expected
//! messages are Python's for the same frames.
mod common;

use baseball_tools::game_one::{
    ExtraDesk, check_save_projections, extra_outlined, read_save_checkpoint, regulation_hand,
};
use common::{built, grade, save};
use image::{Rgb, RgbImage};
use std::fs;

const BOARD: Rgb<u8> = Rgb([21, 40, 47]);
const PAPER: Rgb<u8> = Rgb([235, 214, 176]);
const GOLD: Rgb<u8> = Rgb([245, 199, 122]);
const PANEL: Rgb<u8> = Rgb([32, 56, 62]);
const FRAME: Rgb<u8> = Rgb([81, 107, 101]);
const HELP: Rgb<u8> = Rgb([248, 238, 217]);
const DISABLED: Rgb<u8> = Rgb([38, 58, 61]);
const DESK_GOLD: Rgb<u8> = Rgb([255, 197, 125]);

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

/// Paint `(left, top)..(right, bottom)` with more than 50 colours.
fn noise(image: &mut RgbImage, (left, top): (u32, u32), (right, bottom): (u32, u32)) {
    for y in top..bottom {
        for x in left..right {
            image.put_pixel(x, y, Rgb([(x * 7 % 251) as u8, (y * 5 % 241) as u8, 90]));
        }
    }
}

/// A 1080 × 720 regulation desk as `capture_review` waits for it: the lower board at
/// (10, 636), both face borders at (78, 510) and (548, 510) and a rendered park
/// (22, 143)–(604, 483).
fn desk() -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BOARD);
    for x in [78, 548] {
        image.put_pixel(x, 510, FRAME);
    }
    noise(&mut image, (22, 143), (604, 483));
    image
}

/// Both Save targets on paper at (641, 257) and (862, 257), stroked at (737, 252)
/// and (957, 252), their actions at Python's `action_y=736`, (641, 470) and
/// (862, 470), on the panel.
fn targets() -> RgbImage {
    let mut image = desk();
    for (x, stroke, action) in [(641, 737, 641), (862, 957, 862)] {
        image.put_pixel(x, 257, PAPER);
        image.put_pixel(stroke, 252, PAPER);
        image.put_pixel(action, 470, PANEL);
    }
    image
}

/// Grade `image` against `check` with `verdict` and require it, naming the part
/// that `failed` for a rejection.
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

#[test]
fn the_pending_save_waits_for_no_choices_and_a_runner_on_first() {
    let mut pending = desk();
    fill(&mut pending, (361, 359), (372, 370), Rgb([20, 80, 200]));
    expect("game_one.save_pending", &pending, "accept", None);
    expect("game_one.save_pending", &desk(), "reject", Some("ready"));
    let mut offered = pending.clone();
    offered.put_pixel(641, 262, PAPER);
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
    selected.put_pixel(957, 252, GOLD);
    selected.put_pixel(862, 470, GOLD);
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
    // The Glove route's own row, 648, is not the Save's.
    let mut glove_row = targets();
    for x in [641, 862] {
        glove_row.put_pixel(x, 470, BOARD);
        glove_row.put_pixel(x, 421, PANEL);
    }
    expect(
        "game_one.save_glove_pending",
        &glove_row,
        "reject",
        Some("ready"),
    );
}

#[test]
fn the_final_scorebook_is_read_at_its_paper() {
    let mut last = desk();
    last.put_pixel(642, 260, PAPER);
    expect("game_one.save_final", &last, "accept", None);
    expect("game_one.save_final", &desk(), "reject", Some("ready"));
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
    assert_eq!(regulation_hand(&image, 3), None);
    assert_eq!(regulation_hand(&image, 4), Some("faces"));
    let mut short = image.clone();
    short.put_pixel(919 + 111, 202, BOARD);
    assert_eq!(regulation_hand(&short, 3), Some("faces"));
    let mut covered = image.clone();
    covered.put_pixel(313, 485, PANEL);
    assert_eq!(regulation_hand(&covered, 3), Some("board"));
    fill(&mut image, (22, 143), (604, 483), PANEL);
    assert_eq!(regulation_hand(&image, 3), Some("harbor"));
}

/// Python's `check_save_projections` at 1080 × 720: each card's inner edge is read
/// from (636, 262) and (856, 262) down to row 475 (`action_top` 745), and ink below
/// it between x 640–838 and 860–1059.
#[test]
fn save_projections_need_each_card_and_no_ink_below_it() {
    let card = || {
        let mut image = RgbImage::from_pixel(1080, 720, BOARD);
        for x in [636, 856] {
            fill(&mut image, (x, 262), (x + 1, 400), PAPER);
        }
        image
    };
    let verdict = |image: &RgbImage| {
        check_save_projections(image, 745.0)
            .map_or_else(|error| error.to_string(), |()| "ok".into())
    };
    assert_eq!(verdict(&card()), "ok");
    let mut missing = card();
    fill(&mut missing, (856, 262), (857, 400), BOARD);
    assert_eq!(verdict(&missing), "Missing Glove projection card for box 2");
    let mut spilled = card();
    spilled.put_pixel(700, 401, Rgb([60, 40, 30]));
    assert_eq!(
        verdict(&spilled),
        "Glove projection text spills below box 1"
    );
    let mut close = card();
    close.put_pixel(700, 400, Rgb([60, 40, 30]));
    assert_eq!(
        verdict(&close),
        "ok",
        "ink beside the card's last row is not below it"
    );
    // Paper down to row 473 leaves an empty strip; to 474, Pillow's crop refused.
    let mut long = card();
    fill(&mut long, (636, 400), (637, 474), PAPER);
    assert_eq!(verdict(&long), "ok");
    long.put_pixel(636, 474, PAPER);
    assert_eq!(verdict(&long), "Coordinate 'lower' is less than 'upper'");
}

/// Python's `read_save_checkpoint` messages.
#[test]
fn a_replay_needs_a_complete_distinct_manager_checkpoint() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let message = |glove| {
        read_save_checkpoint(root, glove).map_or_else(|error| error.to_string(), |_| "ok".into())
    };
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
