//! `scripts/native-stadium`'s frame checks and readings. Every expected box, point and
//! message below is what `scripts/native_stadium.py` computes or prints for the same
//! input: its `geometry` for the three client sizes, and its checks on synthetic
//! 1080 × 720 frames painted at the points they sample.
mod common;

use baseball_tools::{
    checks::GOLD,
    market::{FOCUS, FRAME},
    seat::{ManagerSeat, Transcript},
    stadium::{self, Layout},
    start_game::HANDS,
};
use common::{built, grade};
use image::{Rgb, RgbImage};
use serde_json::{Value, json};
use std::{path::Path, process::Command};

const BOARD: Rgb<u8> = Rgb([21, 40, 47]);
/// Python's `geometry((1080, 720))`: the park, then the six faces.
const PARK: (u32, u32, u32, u32) = (22, 143, 604, 483);
const FACES: [(i64, i64, i64, i64); 6] = [
    (636, 201, 760, 375),
    (777, 201, 902, 375),
    (919, 201, 1044, 375),
    (636, 412, 760, 586),
    (777, 412, 902, 586),
    (919, 412, 1044, 586),
];

#[test]
fn the_layout_is_pythons_reading_of_the_match_study_at_each_size() {
    let boxes = |layout: Layout| {
        (
            layout.scale,
            layout.park,
            layout
                .faces
                .map(|face| (face.left, face.top, face.right, face.bottom)),
        )
    };
    assert_eq!(boxes(stadium::layout((1080, 720))), (0.5625, PARK, FACES));
    assert_eq!(
        boxes(stadium::layout((1280, 800))),
        (
            0.6666666666666666,
            (26, 143, 715, 545),
            [
                (753, 212, 901, 418),
                (921, 212, 1069, 418),
                (1089, 212, 1237, 418),
                (753, 462, 901, 668),
                (921, 462, 1069, 668),
                (1089, 462, 1237, 668),
            ]
        )
    );
    assert_eq!(
        boxes(stadium::layout((3840, 2160))),
        (
            2.0,
            (78, 310, 2146, 1516),
            [
                (2260, 516, 2704, 1134),
                (2764, 516, 3208, 1134),
                (3268, 516, 3712, 1134),
                (2260, 1266, 2704, 1884),
                (2764, 1266, 3208, 1884),
                (3268, 1266, 3712, 1884),
            ]
        )
    );
}

/// The board with the Harbor Arcade painted as a gradient that is never the board.
fn at_rest() -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BOARD);
    let (left, top, right, bottom) = PARK;
    for y in top..bottom {
        for x in left..right {
            image.put_pixel(x, y, Rgb([(x % 200) as u8 + 50, (y % 200) as u8 + 50, 90]));
        }
    }
    for (left, top, right, _) in FACES {
        for x in left..right {
            image.put_pixel(x as u32, top as u32, Rgb(FRAME));
        }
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

fn holds(root: &Path, check: &str, accept: &str, reject: &str, failed: &str) {
    let base = root.display();
    let (status, stdout, _) = grade(&[
        check,
        "--accept",
        &format!("{base}/{accept}"),
        "--reject",
        &format!("{base}/{reject}"),
    ]);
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
fn the_hand_is_rendered_when_the_park_has_art_and_all_six_faces_are_framed() {
    // Python's faces_visible wants a frame run of at least 124 - 12 = 112 pixels on
    // one of the face's first three rows; 111 is too short.
    let mut short = at_rest();
    for x in 636 + 111..760 {
        short.put_pixel(x, 412, BOARD);
    }
    // The second row down still counts.
    let mut lower = at_rest();
    for x in 919..1044 {
        lower.put_pixel(x, 412, BOARD);
        lower.put_pixel(x, 414, Rgb(FRAME));
    }
    let mut flat = at_rest();
    for y in PARK.1..PARK.3 {
        for x in PARK.0..PARK.2 {
            flat.put_pixel(x, y, Rgb([60, 60, 60]));
        }
    }
    // After the play the hand is gone: no face keeps its frame.
    let mut played = at_rest();
    for (left, top, right, _) in FACES {
        for x in left..right {
            played.put_pixel(x as u32, top as u32, BOARD);
        }
    }
    let scratch = evidence(&[
        ("rest.png", at_rest()),
        ("played.png", played),
        ("lower.png", lower),
        ("short.png", short),
        ("flat.png", flat),
    ]);
    let root = scratch.path();
    holds(
        root,
        "stadium.rendered",
        "rest.png",
        "short.png",
        "six faces",
    );
    holds(root, "stadium.rendered", "lower.png", "flat.png", "harbor");
    holds(
        root,
        "stadium.waiting",
        "played.png",
        "lower.png",
        "faces hidden",
    );
}

#[test]
fn the_park_fills_its_design_bounds_on_the_board() {
    // Board two pixels inside the left edge: the art does not reach the bounds.
    let mut narrow = at_rest();
    for y in PARK.1..PARK.3 {
        for x in PARK.0..PARK.0 + 3 {
            narrow.put_pixel(x, y, BOARD);
        }
    }
    // Art two pixels above the top edge: it overflows the bounds.
    let mut tall = at_rest();
    for x in PARK.0..PARK.2 {
        tall.put_pixel(x, PARK.1 - 2, Rgb([90, 90, 90]));
    }
    let mut blank = RgbImage::from_pixel(1080, 720, Rgb([60, 60, 60]));
    for y in 0..720 {
        for x in [PARK.0 - 2, PARK.2 + 2] {
            blank.put_pixel(x, y, BOARD);
        }
    }
    for x in 0..1080 {
        for y in [PARK.1 - 2, PARK.3 + 2] {
            blank.put_pixel(x, y, BOARD);
        }
    }
    let scratch = evidence(&[
        ("rest.png", at_rest()),
        ("narrow.png", narrow.clone()),
        ("tall.png", tall.clone()),
        ("blank.png", blank.clone()),
    ]);
    let root = scratch.path();
    holds(
        root,
        "stadium.park",
        "rest.png",
        "tall.png",
        "board outside",
    );
    holds(root, "stadium.park", "rest.png", "narrow.png", "art inside");
    holds(root, "stadium.park", "rest.png", "blank.png", "harbor");

    stadium::check_park(&at_rest(), PARK).unwrap();
    assert_eq!(
        stadium::check_park(&narrow, PARK).unwrap_err().to_string(),
        "The rendered stadium must fill the 1034 × 603 design bounds, sampled \
         ((21, 40, 47), (21, 40, 47), (21, 40, 47), (21, 40, 47)) / \
         ((21, 40, 47), (163, 195, 90), (52, 163, 90), (163, 131, 90))"
    );
    assert_eq!(
        stadium::check_park(&blank, PARK).unwrap_err().to_string(),
        "The stadium art must be rendered inside its viewport"
    );
}

/// Face one hovered: its gold outline 2 pixels above its top edge, and Play painted
/// from 17 design units below it, 32 tall.
fn hovered(colour: [u8; 3]) -> RgbImage {
    let mut image = at_rest();
    let (left, top, right, bottom) = FACES[0];
    for x in left - 6..right + 6 {
        for y in top - 3..top - 1 {
            image.put_pixel(x as u32, y as u32, Rgb(colour));
        }
        for y in bottom..bottom + 2 {
            image.put_pixel(x as u32, y as u32, Rgb(colour));
        }
    }
    for x in left..right {
        for y in bottom + 10..bottom + 28 {
            image.put_pixel(x as u32, y as u32, Rgb(colour));
        }
    }
    image
}

#[test]
fn outline_and_play_are_read_where_python_reads_them() {
    let layout = stadium::layout((1080, 720));
    let first = layout.faces[0];
    let gold = hovered(GOLD);
    assert!(stadium::outline(&gold, first, layout.scale, GOLD));
    assert!(!stadium::outline(&gold, first, layout.scale, FOCUS));
    assert!(!stadium::outline(
        &gold,
        layout.faces[1],
        layout.scale,
        GOLD
    ));
    assert_eq!(
        stadium::action_span(&gold, first, layout.scale, GOLD),
        Some((385, 403))
    );
    assert_eq!(
        stadium::action_span(&gold, first, layout.scale, FOCUS),
        None
    );
    // Python's visible outline beneath the face: rows 375 and 376 above Play at 385.
    assert_eq!(stadium::outline_below(&gold, first, 385), Some(376));
    let focus = hovered(FOCUS);
    assert!(stadium::outline(&focus, first, layout.scale, FOCUS));
    assert_eq!(stadium::outline_below(&focus, first, 385), Some(376));
    assert_eq!(stadium::outline_below(&at_rest(), first, 385), None);
}

#[test]
fn hand_help_must_leave_every_base_visible() {
    let scratch = tempfile::tempdir().unwrap();
    let failure = scratch.path().join("face-1-help.png");
    let rest = at_rest();
    let layout = stadium::layout((1080, 720));
    stadium::check_visible_bases(&rest, &rest.clone(), layout.park, layout.scale, &failure)
        .unwrap();
    assert!(!failure.exists());

    // Python: third base at (461, 550) is client (259, 365), ± 7 pixels. One channel
    // of one pixel at the area's last column differs.
    let mut covered = rest.clone();
    let Rgb([red, green, blue]) = *covered.get_pixel(265, 358);
    covered.put_pixel(265, 358, Rgb([red, green, blue + 1]));
    let error = stadium::check_visible_bases(&rest, &covered, layout.park, layout.scale, &failure)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "Hand help must leave third base visible. See {}",
            failure.display()
        )
    );
    assert_eq!(image::open(&failure).unwrap().to_rgb8(), covered);

    // One pixel past the area is outside it.
    let mut beside = rest.clone();
    beside.put_pixel(266, 358, Rgb([0, 0, 0]));
    stadium::check_visible_bases(
        &rest,
        &beside,
        layout.park,
        layout.scale,
        &scratch.path().join("beside.png"),
    )
    .unwrap();
}

#[test]
fn the_opening_faces_form_three_columns_and_two_rows_in_hand_order() {
    let grid = |faces: [(f64, f64); 6]| stadium::check_grid(&faces).map_err(|e| e.to_string());
    let refused =
        Err("The opening faces must form three aligned columns and two rows in hand order".into());
    // The verdicts of Python's check_grid for the same positions.
    assert_eq!(
        grid([(1., 2.), (3., 2.), (5., 2.), (1., 9.), (3., 9.), (5., 9.)]),
        Ok(())
    );
    assert_eq!(
        grid([(1., 2.), (3., 2.), (5., 2.), (1., 9.), (3., 9.), (5., 8.)]),
        refused
    );
    assert_eq!(
        grid([(1., 2.), (3., 2.), (5., 2.), (1., 9.), (4., 9.), (5., 9.)]),
        refused
    );
    assert_eq!(
        grid([(3., 2.), (1., 2.), (5., 2.), (3., 9.), (1., 9.), (5., 9.)]),
        refused
    );
    assert_eq!(
        grid([(1., 9.), (3., 9.), (5., 9.), (1., 2.), (3., 2.), (5., 2.)]),
        refused
    );
}

#[test]
fn geometry_is_written_as_pythons_json_dumps_wrote_it() {
    let reach = stadium::Reach {
        face: stadium::layout((1080, 720)).faces[0],
        gap: (698, 380),
        play: (698, 394),
    };
    // Python's json.dumps({"client": (1080, 720), "stadium": park, "hand": [...]},
    // indent=2) + "\n" for the same values.
    let numbers = |values: &[i64], indent: &str| {
        let lines: Vec<_> = values
            .iter()
            .map(|value| format!("{indent}  {value}"))
            .collect();
        format!("[\n{}\n{indent}]", lines.join(",\n"))
    };
    let expected = format!(
        "{{\n  \"client\": {},\n  \"stadium\": {},\n  \"hand\": [\n    {{\n      \
         \"face\": {},\n      \"gap\": {},\n      \"play\": {}\n    }}\n  ]\n}}\n",
        numbers(&[1080, 720], "  "),
        numbers(&[22, 143, 604, 483], "  "),
        numbers(&[636, 201, 760, 375], "      "),
        numbers(&[698, 380], "      "),
        numbers(&[698, 394], "      "),
    );
    assert_eq!(
        stadium::geometry_json((1080, 720), PARK, &[reach]),
        expected
    );
}

fn hand(cards: &[(&str, u64)]) -> Value {
    cards
        .iter()
        .map(|(identity, instance)| json!({"identity": identity, "instance": instance}))
        .collect()
}

/// What the two seats observe at the Visitor opener, as the route requires it.
fn opener() -> (Value, Value) {
    let view = |index: usize, decision: Value| {
        let mut rosters = vec![
            json!({"seat": "san_francisco"}),
            json!({"seat": "new_york"}),
        ];
        rosters[index]["hand"] = hand(&HANDS[index]);
        json!({
            "standing": {"game": 2, "home": "new_york", "wins": [0, 1]},
            "field": {"diamonds": [{"score": 0}, {"score": 0}]},
            "acting_manager": "san_francisco",
            "rosters": rosters,
            "decision": decision,
        })
    };
    let opening = json!({
        "observation": view(0, json!({"kind": "play"})),
        "table": {"stadium": {"prompt": "Play your first player"}, "hand_inspection": null,
                  "controls": [{"component": "inspect-FA-065", "choice": null}]},
    });
    let observer = json!({
        "observation": view(1, Value::Null),
        "table": {"stadium": {"prompt": "Waiting for San Francisco to open"},
                  "hand_inspection": null,
                  "controls": [{"component": null, "choice": "pass"},
                               {"component": "open-dugout-sf", "choice": null}]},
    });
    (opening, observer)
}

#[test]
fn the_home_manager_watches_the_opener_without_the_visitors_choice() {
    let (opening, observer) = opener();
    stadium::check_opening(&opening, &observer).unwrap();
    let refused = |opening: &Value, observer: &Value| {
        stadium::check_opening(opening, observer)
            .unwrap_err()
            .to_string()
    };

    let mut shown = observer.clone();
    shown["table"]["controls"][1]["component"] = json!("inspect-FA-067");
    assert_eq!(
        refused(&opening, &shown),
        "Waiting must not expose face controls for the Visitor's hand"
    );
    let mut disclosed = observer.clone();
    disclosed["observation"]["rosters"][0]["hand"] = hand(&HANDS[0]);
    assert_eq!(
        refused(&opening, &disclosed),
        "Each manager must see their own exact hand and only their own hand"
    );
    let mut deciding = observer.clone();
    deciding["observation"]["decision"] = json!({"kind": "play"});
    assert_eq!(
        refused(&opening, &deciding),
        "The Home manager may watch the Visitor opener without seeing their choice"
    );
}

#[test]
fn a_reading_python_indexed_fails_when_the_seat_leaves_it_out() {
    let (opening, observer) = opener();
    let refused = |opening: &Value, observer: &Value| {
        stadium::check_opening(opening, observer)
            .unwrap_err()
            .to_string()
    };
    // Missing, `decision` and `hand_inspection` would read as None, and pass.
    let mut undecided = observer.clone();
    undecided["observation"]
        .as_object_mut()
        .unwrap()
        .remove("decision");
    assert_eq!(
        refused(&opening, &undecided),
        "The seat reported no /observation/decision"
    );
    let mut uninspected = observer.clone();
    uninspected["table"]
        .as_object_mut()
        .unwrap()
        .remove("hand_inspection");
    assert_eq!(
        refused(&opening, &uninspected),
        "The seat reported no /table/hand_inspection"
    );
    let mut unnamed = observer.clone();
    unnamed["table"]["controls"][0]
        .as_object_mut()
        .unwrap()
        .remove("component");
    assert_eq!(
        refused(&opening, &unnamed),
        "The seat reported no /component"
    );
    let mut scoreless = opening.clone();
    scoreless["observation"]["field"]["diamonds"][1] = json!({});
    assert_eq!(
        refused(&scoreless, &observer),
        "The seat reported no /score"
    );
}

/// The seats after SF's legal opener, as the route requires them.
fn played() -> (Value, Value, Value) {
    let viewport = json!([39.0, 155.0, 1034.0, 603.0]);
    let opening = json!({"table": {"stadium": {"viewport": viewport}}});
    let field = json!({"diamonds": [{"score": 0}, {"score": 0}]});
    let response = json!({
        "observation": {"field": field},
        "table": {"stadium": {
            "viewport": viewport,
            "prompt": "Choose a response to the threat",
            "threat": "San Francisco's Veteran Natural threatens a single.",
        }},
    });
    let waiting = json!({
        "observation": {
            "field": field,
            "rosters": [{"in_play": [{"card": {"identity": "ST-013", "instance": 98}}]}, {}],
        },
        "table": {
            "stadium": {
                "viewport": viewport,
                "prompt": "Waiting for New York to respond",
                "recent_plays": ["San Francisco played Veteran Natural, threatening a single."],
            },
            "controls": [{
                "component": "inspect-field-opener",
                "label": "Veteran Natural, SF In Play",
                "position": [300.0, 800.0],
                "on_screen": true,
            }],
        },
    });
    (opening, response, waiting)
}

#[test]
fn the_public_threat_leaves_the_opener_in_sfs_slot_below_the_park() {
    let (opening, response, waiting) = played();
    stadium::check_public_threat(&opening, &response, &waiting).unwrap();
    let refused = |waiting: &Value| {
        stadium::check_public_threat(&opening, &response, waiting)
            .unwrap_err()
            .to_string()
    };
    // Python's slot test: x inside the park's left half, y below the park.
    for position in [[39.0, 800.0], [556.0, 800.0], [300.0, 758.0]] {
        let mut moved = waiting.clone();
        moved["table"]["controls"][0]["position"] = json!(position);
        assert_eq!(
            refused(&moved),
            "The first played card belongs in the SF slot below the park"
        );
    }
    let mut other = waiting.clone();
    other["observation"]["rosters"][0]["in_play"][0]["card"]["instance"] = json!(99);
    assert_eq!(
        refused(&other),
        "Play must use the selected physical Veteran Natural"
    );
}

#[test]
fn a_viewport_unpacks_into_exactly_four_numbers() {
    let (mut opening, mut response, mut waiting) = played();
    for reply in [&mut opening, &mut response, &mut waiting] {
        reply["table"]["stadium"]["viewport"] = json!([39.0, 155.0, 1034.0]);
    }
    assert_eq!(
        stadium::check_public_threat(&opening, &response, &waiting)
            .unwrap_err()
            .to_string(),
        "The stadium viewport must be x, y, width and height, not [Number(39.0), Number(155.0), Number(1034.0)]"
    );
    // Missing on both seats, the fields must fail rather than compare equal.
    let (opening, mut response, mut waiting) = played();
    for reply in [&mut response, &mut waiting] {
        reply["observation"]
            .as_object_mut()
            .unwrap()
            .remove("field");
    }
    assert_eq!(
        stadium::check_public_threat(&opening, &response, &waiting)
            .unwrap_err()
            .to_string(),
        "The seat reported no /observation/field"
    );
}

const READY: &str = r#"printf '%s\n' '{"ok":true,"status":"ready"}'"#;

/// A seat that answers one activation with `reply`, then says goodbye.
fn answering(reply: &str, scratch: &Path) -> ManagerSeat {
    let mut command = Command::new("sh");
    command.args([
        "-c",
        &format!(
            "{READY}\nread line; printf '%s\\n' '{reply}'\n\
             read line; printf '%s\\n' '{{\"ok\":true,\"status\":\"bye\"}}'"
        ),
    ]);
    let transcript = Transcript::create(&scratch.join("manager-transcript.jsonl")).unwrap();
    ManagerSeat::open(command, "sf", &scratch.join("sf-agent.log"), &transcript).unwrap()
}

#[test]
fn a_refusal_must_come_and_must_name_its_reason() {
    let scratch = tempfile::tempdir().unwrap();
    let refusal = r#"{"ok":false,"status":"refused","error":"Outdated revision 3."}"#;

    let mut seat = answering(refusal, scratch.path());
    stadium::refuse(&mut seat, 3, "play-ST-013", "Outdated").unwrap();
    seat.quit().unwrap();

    let mut seat = answering(refusal, scratch.path());
    let error = stadium::refuse(&mut seat, 3, "play-FA-065", "named control is unavailable")
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with(
            "play-FA-065 failed for the wrong reason: sf manager seat expected activated, \
             received refused. Outdated revision 3. See "
        ),
        "{error}"
    );

    let mut seat = answering(r#"{"ok":true,"status":"activated"}"#, scratch.path());
    assert_eq!(
        stadium::refuse(&mut seat, 3, "play-ST-013", "Outdated")
            .unwrap_err()
            .to_string(),
        "play-ST-013 took effect when it should have been refused"
    );
}
