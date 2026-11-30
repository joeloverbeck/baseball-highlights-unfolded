//! The `--game-two` route's pieces that need no display: its trace as Python wrote
//! it, the match study's stadium readings and its frame checks. Every expected value
//! was printed by Python's `native_game_two` and `native_stadium` on the same input.
mod common;

use baseball_tools::{
    game_two::{Click, controls_json},
    market::FaceBox,
    stadium::{BOARD, action_span, check_park, faces_visible, geometry},
};
use common::{built, grade};
use image::{Rgb, RgbImage};

const GOLD: [u8; 3] = [245, 199, 122];
const FRAME: [u8; 3] = [81, 107, 101];

fn face((left, top, right, bottom): (i64, i64, i64, i64)) -> FaceBox {
    FaceBox {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn the_trace_is_written_as_python_dumped_it() {
    let trace = [
        Click {
            seat: "sf",
            kind: "choice",
            name: "buy-first-sf".to_owned(),
            label: "SF buys first".to_owned(),
            point: (966, 641),
            save_digest: "ab".to_owned(),
        },
        Click {
            seat: "ny",
            kind: "component",
            name: "inspect-x".to_owned(),
            label: "Inspect Rookie − Natural, 0–0 ×".to_owned(),
            point: (1, 2),
            save_digest: "cd".to_owned(),
        },
    ];
    // `json.dumps([asdict(entry) for entry in trace], indent=2) + "\n"`.
    let python = r#"[
  {
    "seat": "sf",
    "kind": "choice",
    "name": "buy-first-sf",
    "label": "SF buys first",
    "point": [
      966,
      641
    ],
    "save_digest": "ab"
  },
  {
    "seat": "ny",
    "kind": "component",
    "name": "inspect-x",
    "label": "Inspect Rookie ESCAPEu2212 Natural, 0ESCAPEu20130 ESCAPEu00d7",
    "point": [
      1,
      2
    ],
    "save_digest": "cd"
  }
]
"#;
    // Python escapes every character outside printable ASCII.
    let python = python.replace("ESCAPE", &char::from(92).to_string());
    assert_eq!(controls_json(&trace), python);
    assert_eq!(controls_json(&[]), "[]\n");
}

#[test]
fn the_match_study_places_the_park_and_six_hand_faces() {
    let (scale, park, faces) = geometry((1080, 720));
    assert_eq!(scale, 0.5625);
    assert_eq!(park, (22, 143, 604, 483));
    assert_eq!(
        faces.map(|face| (face.left, face.top, face.right, face.bottom)),
        [
            (636, 201, 760, 375),
            (777, 201, 902, 375),
            (919, 201, 1044, 375),
            (636, 412, 760, 586),
            (777, 412, 902, 586),
            (919, 412, 1044, 586),
        ]
    );
    let (scale, park, faces) = geometry((3840, 2160));
    assert_eq!(scale, 2.0);
    assert_eq!(park, (78, 310, 2146, 1516));
    assert_eq!(
        (faces[0].left, faces[0].top, faces[5].right, faces[5].bottom),
        (2260, 516, 3712, 1884)
    );
}

fn board() -> RgbImage {
    RgbImage::from_pixel(1080, 720, Rgb(BOARD))
}

#[test]
fn a_hand_face_shows_by_its_top_frame() {
    let first = face((636, 201, 760, 375));
    // The run must reach 124 − round(22 × 0.5625) = 112 pixels on one of rows 201–203.
    let painted = |row: u32, length: u32| {
        let mut image = board();
        for x in 640..640 + length {
            image.put_pixel(x, row, Rgb(FRAME));
        }
        image
    };
    assert!(faces_visible(&painted(203, 112), &[first], 0.5625));
    assert!(!faces_visible(&painted(203, 111), &[first], 0.5625));
    assert!(!faces_visible(&painted(204, 112), &[first], 0.5625));
    // Every face given must show.
    let second = face((777, 201, 902, 375));
    assert!(!faces_visible(&painted(202, 112), &[first, second], 0.5625));
    assert!(faces_visible(&board(), &[], 0.5625));
}

#[test]
fn a_play_action_spans_its_gold_rows_a_fifth_across() {
    let first = face((636, 201, 760, 375));
    // Column 636 + 124 // 5 = 660, rows 375 + 10 to 375 + 31.
    let mut image = board();
    for y in 390..396 {
        image.put_pixel(660, y, Rgb(GOLD));
    }
    image.put_pixel(661, 386, Rgb(GOLD));
    assert_eq!(action_span(&image, first, 0.5625), Some((390, 396)));
    image.put_pixel(660, 385, Rgb(GOLD));
    image.put_pixel(660, 405, Rgb(GOLD));
    image.put_pixel(660, 406, Rgb(GOLD));
    assert_eq!(action_span(&image, first, 0.5625), Some((385, 406)));
    assert_eq!(action_span(&board(), first, 0.5625), None);
}

/// A park drawn within (22, 143, 604, 483) on the board, in many colours.
fn park() -> RgbImage {
    let mut image = board();
    for y in 143..483 {
        for x in 22..604 {
            image.put_pixel(x, y, Rgb([(x * 3 % 256) as u8, (y * 5 % 256) as u8, 100]));
        }
    }
    image
}

#[test]
fn the_park_fills_its_bounds_with_rendered_art() {
    let bounds = (22, 143, 604, 483);
    check_park(&park(), bounds).unwrap();
    let mut flat = park();
    for y in 143..483 {
        for x in 22..604 {
            flat.put_pixel(x, y, Rgb([90, 120, 60]));
        }
    }
    assert_eq!(
        check_park(&flat, bounds).unwrap_err().to_string(),
        "The stadium art must be rendered inside its viewport"
    );
    assert_eq!(
        check_park(&board(), bounds).unwrap_err().to_string(),
        "The rendered stadium must fill the 1034 × 603 design bounds, sampled \
         ((21, 40, 47), (21, 40, 47), (21, 40, 47), (21, 40, 47)) / \
         ((21, 40, 47), (21, 40, 47), (21, 40, 47), (21, 40, 47))"
    );
}

/// A 1080 × 720 frame of `colour` with the matchup panel's colour at (43, 187) when
/// `matchup`.
fn page(colour: [u8; 3], matchup: bool) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, Rgb(colour));
    if matchup {
        image.put_pixel(43, 187, Rgb([36, 60, 64]));
    }
    image
}

#[test]
fn the_matchup_and_dugout_checks_grade_retained_frames() {
    let evidence = built();
    let base = evidence.path();
    page([200, 20, 20], true)
        .save(base.join("matchup.png"))
        .unwrap();
    page([200, 20, 20], false)
        .save(base.join("dugout.png"))
        .unwrap();
    page(BOARD, false).save(base.join("board.png")).unwrap();
    let mut covered = page([200, 20, 20], false);
    // One of the five Dugout points, (738, 324), still shows the panel.
    covered.put_pixel(738, 324, Rgb([64, 94, 99]));
    covered.save(base.join("covered.png")).unwrap();
    let at = |name: &str| format!("{}/{name}.png", base.display());

    let (status, stdout, _) = grade(&[
        "game_two.matchup",
        "--accept",
        &at("matchup"),
        "--reject",
        &at("dugout"),
    ]);
    assert_eq!(status, 0, "{stdout}");
    assert!(stdout.contains(&format!(
        "ok       reject {} (failed: matchup)",
        at("dugout")
    )));

    let (status, stdout, _) = grade(&[
        "game_two.dugouts",
        "--accept",
        &at("dugout"),
        "--reject",
        &at("matchup"),
        "--reject",
        &at("board"),
        "--reject",
        &at("covered"),
    ]);
    assert_eq!(status, 0, "{stdout}");
    assert!(stdout.contains(&format!(
        "ok       reject {} (failed: matchup hidden)",
        at("matchup")
    )));
    assert!(stdout.contains(&format!(
        "ok       reject {} (failed: dugout faces)",
        at("covered")
    )));
}

#[test]
fn the_waiting_managers_order_page_has_dark_buttons() {
    let evidence = built();
    let base = evidence.path();
    // `order_ready`'s points at 1080 × 720: the ledger at (30, 529), the offer face
    // over (329..351, 184..205) and the buttons at (821, 562) and (994, 562).
    let mut observer = RgbImage::from_pixel(1080, 720, Rgb([12, 32, 36]));
    observer.put_pixel(30, 529, Rgb([36, 59, 64]));
    for y in 184..205 {
        for x in 329..351 {
            observer.put_pixel(x, y, Rgb([(x * 7 % 256) as u8, (y * 11 % 256) as u8, 90]));
        }
    }
    let mut chooser = observer.clone();
    for x in [821, 994] {
        observer.put_pixel(x, 562, Rgb([26, 41, 33]));
        chooser.put_pixel(x, 562, Rgb(GOLD));
    }
    observer.save(base.join("observer.png")).unwrap();
    chooser.save(base.join("chooser.png")).unwrap();
    let at = |name: &str| format!("{}/{name}.png", base.display());
    let (status, stdout, _) = grade(&[
        "order.observer_ready",
        "--accept",
        &at("observer"),
        "--reject",
        &at("chooser"),
    ]);
    assert_eq!(status, 0, "{stdout}");
    assert!(stdout.contains("(failed: observer buttons)"));
}
