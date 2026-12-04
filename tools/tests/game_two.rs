//! The `--game-two` route's pieces that need no display: its trace as Python wrote
//! it, the match study's stadium readings and its frame checks. Every expected value
//! was printed by Python's `native_game_two` and `native_stadium` on the same input.
mod common;

use baseball_tools::{
    buy_round::{Click, Team},
    game_two::{Control, controls_json},
    glove::HitBox,
    market::FaceBox,
    seat::Target,
    stadium::{
        BOARD, Geometry, action_span, check_park, faces_visible, geometry, locate_hand_faces,
    },
};
use common::{built, verdicts};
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
            seat: Team::Sf,
            target: Target::Choice("buy-first-sf".to_owned()),
            label: "SF buys first".to_owned(),
            point: (966, 641),
            save_digest: "ab".to_owned(),
        },
        Click {
            seat: Team::Ny,
            target: Target::Component("inspect-x".to_owned()),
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
fn each_recorded_control_is_read_by_the_names_python_tested() {
    let [first, second] = HitBox::BOTH;
    let cases = [
        ("buy-first-sf", Control::BuyFirst),
        ("inspect-slot-5", Control::InspectSlot(5)),
        ("sign-5-28", Control::Sign),
        ("pass", Control::Pass),
        ("open-dugout-ny", Control::OpenDugout("ny")),
        ("close-dugout", Control::CloseDugout),
        ("start-game-two", Control::StartGameTwo),
        ("glove-hit-box-1", Control::GlovePreview(first)),
        ("glove-hit-box-2", Control::GlovePreview(second)),
        ("commit-glove-target", Control::CommitGlove),
        ("inspect-ST-004", Control::Card("ST-004")),
        ("demote-ST-004-45", Control::Card("ST-004-45")),
        ("play-FA-065", Control::Card("FA-065")),
        // Python tested `startswith("open-dugout-")`, so another `open-` name is a card.
        ("open-other", Control::Card("other")),
    ];
    for (name, control) in cases {
        assert_eq!(Control::of(name).unwrap(), control, "{name}");
    }
    for name in ["glove-hit-box-3", "inspect-slot-x", "pitch"] {
        assert_eq!(
            Control::of(name).unwrap_err().to_string(),
            format!("No physical route to {name}")
        );
    }
}

#[test]
fn the_match_study_places_the_park_and_six_hand_faces() {
    let Geometry {
        scale,
        park,
        hand_faces: faces,
    } = geometry((1080, 720));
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
    let Geometry {
        scale,
        park,
        hand_faces: faces,
    } = geometry((3840, 2160));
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
fn locate_hand_faces_tracks_a_uniform_heading_wrap_shift_and_rejects_misaligned_rows() {
    let stadium = geometry((1080, 720));
    let paint_faces = |offsets: &[i64]| {
        let mut image = board();
        for (&face, &dy) in stadium.hand_faces.iter().zip(offsets) {
            let row = u32::try_from(face.top + dy).unwrap();
            let left = u32::try_from(face.left).unwrap();
            for x in left..left + 120 {
                image.put_pixel(x, row, Rgb(FRAME));
            }
        }
        image
    };

    // Unshifted 5-card hand resolves at dy = 0.
    let unshifted = paint_faces(&[0, 0, 0, 0, 0]);
    let located = locate_hand_faces(&unshifted, &stadium, 5).expect("unshifted hand");
    assert_eq!(located, stadium.hand_faces[..5]);

    // A wrapped Glove summary shifts both rows uniformly downward (e.g. +16 px at 1080x720).
    let shifted = paint_faces(&[16, 16, 16, 16, 16]);
    let located = locate_hand_faces(&shifted, &stadium, 5).expect("uniformly shifted hand");
    assert_eq!(located[0].top, stadium.hand_faces[0].top + 16);
    assert_eq!(located[3].top, stadium.hand_faces[3].top + 16);
    assert_eq!(located[0].bottom, stadium.hand_faces[0].bottom + 16);

    // Non-uniform row shifts or shifts beyond the heading-wrap band are rejected.
    let misaligned = paint_faces(&[16, 16, 16, 24, 24]);
    assert!(locate_hand_faces(&misaligned, &stadium, 5).is_none());
    let too_far = paint_faces(&[45, 45, 45, 45, 45]);
    assert!(locate_hand_faces(&too_far, &stadium, 5).is_none());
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
    assert_eq!(action_span(&image, first, 0.5625, GOLD), Some((390, 396)));
    image.put_pixel(660, 385, Rgb(GOLD));
    image.put_pixel(660, 405, Rgb(GOLD));
    image.put_pixel(660, 406, Rgb(GOLD));
    assert_eq!(action_span(&image, first, 0.5625, GOLD), Some((385, 406)));
    assert_eq!(action_span(&board(), first, 0.5625, GOLD), None);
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
    let (status, stdout) = verdicts("order.observer_ready", &at("observer"), &at("chooser"));
    assert_eq!(status, 0, "{stdout}");
    assert!(stdout.contains("(failed: observer buttons)"));
}
