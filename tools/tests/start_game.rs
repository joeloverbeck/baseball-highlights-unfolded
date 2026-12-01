//! `scripts/native-buy-round --start-game`'s frame checks, graded through
//! `baseball-tools frame-check`. The frames are synthetic 1080 × 720 pictures painted
//! at the points `scripts/native_game_start.py`'s closures sampled:
//! `club_panel` (36, 60, 64) at (43, 187), `gold` at (464, 490) and `dugout_faces`
//! at x 145, 342, 540, 738 and 935 on y 324.
//! That Python file is readable at commit `ca9a65f`.
//! Issue #142 added the complete panel: Close Dugout's paper at (432, 626) and the
//! table beside both closed-panel Inspect Dugout labels at (43, 518) and (1037, 518).
mod common;

use baseball_tools::start_game::card_keys;
use common::{built, holds};
use image::{Rgb, RgbImage};
use serde_json::json;

const BACKGROUND: Rgb<u8> = Rgb([12, 32, 36]);
const FACES: [u32; 5] = [145, 342, 540, 738, 935];
/// The table the game draws behind its panels.
const TABLE: Rgb<u8> = Rgb([21, 40, 47]);
/// The paper of the Close Dugout and Inspect Dugout buttons.
const PAPER: Rgb<u8> = Rgb([247, 232, 204]);
/// Close Dugout's paper, left of its label.
const CLOSE: (u32, u32) = (432, 626);
/// The closed panel's Inspect SF and Inspect NY Dugout buttons, beside their labels.
const INSPECT: [(u32, u32); 2] = [(43, 518), (1037, 518)];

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

/// An open Dugout: the panel covered, a face at each of the five slots, Close Dugout
/// offered and no Inspect Dugout button left on the table.
fn dugout() -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BACKGROUND);
    image.put_pixel(43, 187, Rgb([230, 220, 200]));
    for x in FACES {
        image.put_pixel(x, 324, Rgb([230, 220, 200]));
    }
    image.put_pixel(CLOSE.0, CLOSE.1, PAPER);
    for (x, y) in INSPECT {
        image.put_pixel(x, y, TABLE);
    }
    image
}

fn evidence(frames: &[(&str, RgbImage)]) -> tempfile::TempDir {
    let scratch = built();
    for (name, frame) in frames {
        frame.save(scratch.path().join(name)).unwrap();
    }
    scratch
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

/// Issue #142's mixed frame at 3840 × 2160: the five faces painted over the closed
/// panel, whose Inspect SF (paper) and hovered Inspect NY (gold) buttons remain and
/// whose Close Dugout has not been drawn.
#[test]
fn a_half_drawn_dugout_is_not_yet_open() {
    let mut mixed = dugout();
    mixed.put_pixel(CLOSE.0, CLOSE.1, TABLE);
    mixed.put_pixel(INSPECT[0].0, INSPECT[0].1, PAPER);
    mixed.put_pixel(INSPECT[1].0, INSPECT[1].1, Rgb([245, 199, 122]));
    let mut frames = vec![
        ("open.png".to_owned(), dugout()),
        ("mixed.png".to_owned(), mixed),
    ];
    for (index, (x, y)) in INSPECT.into_iter().enumerate() {
        let mut lingering = dugout();
        lingering.put_pixel(x, y, PAPER);
        frames.push((format!("inspect-{index}.png"), lingering));
    }
    let frames: Vec<_> = frames
        .iter()
        .map(|(name, frame)| (name.as_str(), frame.clone()))
        .collect();
    let scratch = evidence(&frames);
    let root = scratch.path();
    holds(
        root,
        "start_game.dugout_faces",
        "open.png",
        "mixed.png",
        "close dugout",
    );
    for index in 0..INSPECT.len() {
        holds(
            root,
            "start_game.dugout_faces",
            "open.png",
            &format!("inspect-{index}.png"),
            "inspect controls gone",
        );
    }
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

#[test]
fn a_card_without_its_identity_or_instance_fails_instead_of_matching_nothing() {
    let cards = [
        json!({"identity": "ST-002", "instance": 43}),
        json!({"identity": "ST-005"}),
    ];
    assert_eq!(
        card_keys(&cards[..1]).unwrap(),
        [("ST-002", 43)],
        "A whole card reads as its identity and instance"
    );
    assert_eq!(
        card_keys(&cards).unwrap_err().to_string(),
        r#"A card has no instance: {"identity":"ST-005"}"#
    );
    assert_eq!(
        card_keys(&[json!({"instance": 7})])
            .unwrap_err()
            .to_string(),
        r#"A card has no identity: {"instance":7}"#
    );
}
