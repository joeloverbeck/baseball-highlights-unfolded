//! `scripts/native-buy-round --pinch-hit`'s point tables and frame checks, ported from
//! `scripts/native_pinch_hit.py`'s `desktop_choice`. Every expected point below is
//! what Python's own tables print at that size: SF's from `native_game_one`'s
//! `OpeningDesk`, NY's from `native_glove.design_point` on the 1920 × 1080 study.
//! That Python file is readable at commit `ca9a65f`.
mod common;

use baseball_tools::{
    buy_round::Team,
    pinch_hit::{self, KEYBOARD_FOCUS, ON_DECK_HELP, RAIL, RAIL_IDLE, Rail},
};
use common::painted;
use image::{Rgb, RgbImage};
use std::time::Duration;

type Point = (i64, i64);

/// Python's table for one seat at one size, in window pixels: the hand point and its
/// colour sample, the ready point, Options, the outgoing and On Deck outlines, the
/// face hovered for help, the help paper, Back to hand and its fill, and both actions.
struct Expected {
    team: Team,
    size: (u32, u32),
    hand: Point,
    sample: (Point, Point),
    ready: Point,
    options: Point,
    outgoing: (Point, Point),
    on_deck: (Point, Point),
    face: Point,
    help: Point,
    back: Point,
    back_fill: Point,
    normal: Point,
    pinch_hit: Point,
}

const EXPECTED: [Expected; 6] = [
    Expected {
        team: Team::Sf,
        size: (1080, 720),
        hand: (442, 230),
        sample: ((427, 215), (457, 245)),
        ready: (349, 230),
        options: (970, 682),
        outgoing: ((360, 225), (367, 255)),
        on_deck: ((601, 225), (609, 255)),
        face: (696, 240),
        help: (780, 533),
        back: (939, 682),
        back_fill: (843, 681),
        normal: (454, 432),
        pinch_hit: (696, 432),
    },
    Expected {
        team: Team::Sf,
        size: (1280, 800),
        hand: (571, 256),
        sample: ((556, 241), (586, 271)),
        ready: (468, 256),
        options: (1158, 758),
        outgoing: ((480, 250), (488, 283)),
        on_deck: ((748, 250), (757, 283)),
        face: (853, 267),
        help: (947, 592),
        back: (1123, 758),
        back_fill: (1017, 757),
        normal: (584, 480),
        pinch_hit: (853, 480),
    },
    Expected {
        team: Team::Sf,
        size: (3840, 2160),
        hand: (2181, 678),
        sample: ((2166, 663), (2196, 693)),
        ready: (1912, 678),
        options: (3510, 2046),
        outgoing: ((1912, 668), (1933, 755)),
        on_deck: ((2554, 668), (2578, 755)),
        face: (2831, 711),
        help: (3204, 1599),
        back: (3681, 2046),
        back_fill: (3393, 2043),
        normal: (2186, 1272),
        pinch_hit: (2831, 1272),
    },
    Expected {
        team: Team::Ny,
        size: (1080, 720),
        hand: (832, 287),
        sample: ((824, 278), (841, 295)),
        ready: (866, 392),
        options: (880, 394),
        outgoing: ((637, 340), (641, 357)),
        on_deck: ((778, 340), (782, 357)),
        face: (844, 355),
        help: (956, 530),
        back: (986, 620),
        back_fill: (930, 620),
        normal: (986, 475),
        pinch_hit: (986, 475),
    },
    Expected {
        team: Team::Ny,
        size: (1280, 800),
        hand: (987, 313),
        sample: ((977, 303), (997, 323)),
        ready: (1026, 437),
        options: (1043, 441),
        outgoing: ((755, 377), (760, 397)),
        on_deck: ((922, 377), (927, 397)),
        face: (1000, 394),
        help: (1133, 602),
        back: (1169, 709),
        back_fill: (1103, 708),
        normal: (1169, 536),
        pinch_hit: (1169, 536),
    },
    Expected {
        team: Team::Ny,
        size: (3840, 2160),
        hand: (2960, 820),
        sample: ((2930, 790), (2990, 850)),
        ready: (3078, 1192),
        options: (3130, 1202),
        outgoing: ((2264, 1010), (2280, 1070)),
        on_deck: ((2766, 1010), (2782, 1070)),
        face: (3000, 1062),
        help: (3400, 1686),
        back: (3506, 2006),
        back_fill: (3308, 2004),
        normal: (3506, 1488),
        pinch_hit: (3506, 1488),
    },
];

#[test]
fn each_seats_rail_points_are_pythons_at_every_size() {
    for e in EXPECTED {
        let rail = Rail::new(e.team, e.size);
        let at = format!("{:?} at {:?}", e.team, e.size);
        assert_eq!((rail.hand, rail.sample), (e.hand, e.sample), "hand {at}");
        assert_eq!((rail.ready, rail.options), (e.ready, e.options), "{at}");
        assert_eq!(
            (rail.outgoing, rail.on_deck),
            (e.outgoing, e.on_deck),
            "{at}"
        );
        assert_eq!((rail.face, rail.help), (e.face, e.help), "{at}");
        assert_eq!((rail.back, rail.back_fill), (e.back, e.back_fill), "{at}");
        assert_eq!(
            (rail.normal, rail.pinch_hit),
            (e.normal, e.pinch_hit),
            "{at}"
        );
    }
}

const BOARD: [u8; 3] = [1, 2, 3];
/// `native_game_one.GOLD`, SF's ready colour and both seats' outgoing outline.
const GOLD: [u8; 3] = [255, 197, 125];
/// `native_glove.GOLD`, NY's ready colour and On Deck hover.
const CONTROL_GOLD: [u8; 3] = [245, 199, 122];
const POINTED: [u8; 3] = [167, 214, 201];
const FOCUS: [u8; 3] = [255, 242, 205];
const PANEL: [u8; 3] = [23, 50, 56];
const PAPER: [u8; 3] = [248, 238, 217];

/// A 1080 × 720 frame with 50 colours besides the board in rows `width` wide from
/// `left_top`, one more than `getcolors(50)` lists. One pixel further right, the
/// last column leaves a sample box that wide.
fn many_colours((left, top): Point, width: i64) -> RgbImage {
    let mut image = painted::<i64>((1080, 720), &[]);
    for i in 0..50 {
        image.put_pixel(
            (left + i % width) as u32,
            (top + i / width) as u32,
            Rgb([i as u8, 9, 9]),
        );
    }
    image
}

/// One seat's 1080 × 720 points, from Python's table: the hand sample's corner and
/// width, the ready point and colour, the outgoing and On Deck outlines' first and last
/// columns and a row inside both, Back to hand's fill, the help paper and the
/// On Deck hover colour.
struct Seat {
    check: &'static str,
    sample: (Point, i64),
    ready: (Point, [u8; 3]),
    outgoing: (i64, i64),
    on_deck: (i64, i64),
    row: i64,
    bottom: i64,
    back_fill: Point,
    help: Point,
    hover: [u8; 3],
}

const SEATS: [Seat; 2] = [
    Seat {
        check: "sf",
        sample: ((427, 215), 30),
        ready: ((349, 230), GOLD),
        outgoing: (360, 367),
        on_deck: (601, 609),
        row: 240,
        bottom: 255,
        back_fill: (843, 681),
        help: (780, 533),
        hover: POINTED,
    },
    Seat {
        check: "ny",
        sample: ((824, 278), 17),
        ready: ((866, 392), CONTROL_GOLD),
        outgoing: (637, 641),
        on_deck: (778, 782),
        row: 350,
        bottom: 357,
        back_fill: (930, 620),
        help: (956, 530),
        hover: CONTROL_GOLD,
    },
];

/// Each `pinch_hit.*` check accepts the frame Python's closure accepts and rejects
/// a neighbour, naming the part that failed. Outline boxes end before their right
/// and bottom edges, as Pillow's `crop` does, so a colour on that edge is outside.
#[test]
fn each_pinch_hit_check_accepts_its_frame_and_names_the_failed_part() {
    for seat in SEATS {
        let (first, last) = seat.outgoing;
        let (deck_first, deck_last) = seat.on_deck;
        let ((x, y), width) = seat.sample;
        let rail =
            |gold: Point, fill| painted((1080, 720), &[(gold, GOLD), (seat.back_fill, fill)]);
        let help = |hover: Point, focus: Option<Point>, paper| {
            let mut points = vec![(hover, seat.hover), (seat.help, paper)];
            points.extend(focus.map(|point| (point, FOCUS)));
            painted((1080, 720), &points)
        };
        let inside = (deck_first, seat.row);
        let cases = [
            (
                "hand",
                many_colours((x, y), width),
                many_colours((x + 1, y), width),
                "hand",
            ),
            (
                "hand",
                many_colours((x, y), width),
                {
                    let mut rail_open = many_colours((x, y), width);
                    rail_open.put_pixel(
                        seat.back_fill.0 as u32,
                        seat.back_fill.1 as u32,
                        Rgb(PANEL),
                    );
                    rail_open
                },
                "rail closed",
            ),
            (
                "hand",
                many_colours((x, y), width),
                {
                    let mut chosen = many_colours((x, y), width);
                    chosen.put_pixel(
                        seat.ready.0.0 as u32,
                        seat.ready.0.1 as u32,
                        Rgb(seat.ready.1),
                    );
                    chosen
                },
                "unselected",
            ),
            (
                "selected",
                painted((1080, 720), &[seat.ready]),
                painted((1080, 720), &[(seat.ready.0, PANEL)]),
                "selected",
            ),
            (
                "rail",
                rail((first, seat.row), PANEL),
                rail((last, seat.row), PANEL),
                "outgoing outline gold",
            ),
            (
                "rail",
                rail((last - 1, seat.bottom - 1), PANEL),
                rail((last - 1, seat.bottom - 1), BOARD),
                "Back to hand panel",
            ),
            (
                "rail_idle",
                rail((first, seat.row), PANEL),
                painted(
                    (1080, 720),
                    &[
                        ((first, seat.row), GOLD),
                        (seat.back_fill, PANEL),
                        (inside, seat.hover),
                    ],
                ),
                "On Deck unhovered",
            ),
            (
                "keyboard_focus",
                painted((1080, 720), &[((last - 1, seat.row), FOCUS)]),
                painted((1080, 720), &[((first, seat.bottom), FOCUS)]),
                "outgoing focus",
            ),
            (
                "on_deck_help",
                help((deck_last - 1, seat.row), None, PAPER),
                help((deck_last, seat.row), None, PAPER),
                "On Deck outline",
            ),
            (
                "on_deck_help",
                help(inside, Some((last, seat.row)), PAPER),
                help(inside, Some((first, seat.row)), PAPER),
                "outgoing unfocused",
            ),
            (
                "on_deck_help",
                help(inside, None, PAPER),
                help(inside, None, PANEL),
                "help paper",
            ),
        ];
        for (name, accept, reject, failed) in cases {
            let check = format!("pinch_hit.{name}_{}", seat.check);
            let scratch = common::built();
            common::save(scratch.path(), "accept.png", &accept);
            common::save(scratch.path(), "reject.png", &reject);
            common::holds(scratch.path(), &check, "accept.png", "reject.png", failed);
        }
    }
}

/// A 3840 × 2160 frame with every pixel of the box `from`–`to` a different colour,
/// none of them a colour a check reads, then `first` at its corner and each of
/// `points` painted: more than the 256 colours Pillow's `getcolors()` lists (#155).
fn crowded((from, to): (Point, Point), first: [u8; 3], points: &[(Point, [u8; 3])]) -> RgbImage {
    let mut image = RgbImage::from_pixel(3840, 2160, Rgb(BOARD));
    let width = to.0 - from.0;
    for y in from.1..to.1 {
        for x in from.0..to.0 {
            let i = (y - from.1) * width + (x - from.0);
            image.put_pixel(
                x as u32,
                y as u32,
                Rgb([(i % 256) as u8, (i / 256) as u8, 77]),
            );
        }
    }
    image.put_pixel(from.0 as u32, from.1 as u32, Rgb(first));
    for &((x, y), colour) in points {
        image.put_pixel(x as u32, y as u32, Rgb(colour));
    }
    image
}

/// SF's outgoing and On Deck outlines and help paper at 3840 × 2160, from Python's
/// table.
const SF_4K_OUTGOING: (Point, Point) = ((1912, 668), (1933, 755));
const SF_4K_ON_DECK: (Point, Point) = ((2554, 668), (2578, 755));
const SF_4K_HELP: Point = (3204, 1599);

/// An outline box of more than 256 colours is not drawn yet, so each part that reads
/// one fails, the negated `outgoing unfocused` included: a crowded outgoing box without
/// the focus colour must not pass as an unfocused outline. The route's reading and the
/// frame check name the same part (#155).
#[test]
fn each_part_reading_an_outline_of_more_than_256_colours_fails() {
    let cases = [
        (
            &KEYBOARD_FOCUS,
            "keyboard_focus_sf",
            crowded(SF_4K_OUTGOING, FOCUS, &[]),
            "outgoing focus",
        ),
        (
            &ON_DECK_HELP,
            "on_deck_help_sf",
            crowded(SF_4K_ON_DECK, POINTED, &[(SF_4K_HELP, PAPER)]),
            "On Deck outline",
        ),
        (
            &ON_DECK_HELP,
            "on_deck_help_sf",
            crowded(
                SF_4K_OUTGOING,
                BOARD,
                &[(SF_4K_ON_DECK.0, POINTED), (SF_4K_HELP, PAPER)],
            ),
            "outgoing unfocused",
        ),
        (
            &RAIL_IDLE,
            "rail_idle_sf",
            crowded(
                SF_4K_ON_DECK,
                BOARD,
                &[(SF_4K_OUTGOING.0, GOLD), ((3393, 2043), PANEL)],
            ),
            "On Deck unhovered",
        ),
    ];
    for (check, name, image, failed) in cases {
        assert_eq!(check.first_failure(Team::Sf, &image).unwrap(), Some(failed));
        let scratch = common::built();
        let reject = common::save(scratch.path(), "reject.png", &image);
        common::grades(
            &format!("pinch_hit.{name}"),
            &reject,
            "reject",
            Some(failed),
        );
    }
}

/// NY's outgoing outline and Back to hand fill at 3840 × 2160, from Python's table.
const NY_4K_OUTGOING: (Point, Point) = ((2264, 1010), (2280, 1070));
const NY_4K_BACK_FILL: Point = (3308, 2004);

/// The first frame grabbed after Options can still show more than 256 colours of hand
/// art inside NY's 3840 × 2160 outgoing outline. That outline is not drawn yet, so the
/// wait keeps grabbing and passes on the drawn rail (#155).
#[test]
fn a_rail_wait_keeps_grabbing_past_an_outline_of_more_than_256_colours() {
    let crowded = crowded(NY_4K_OUTGOING, GOLD, &[(NY_4K_BACK_FILL, PANEL)]);
    let drawn = painted(
        (3840, 2160),
        &[(NY_4K_OUTGOING.0, GOLD), (NY_4K_BACK_FILL, PANEL)],
    );
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("rail.png");
    let mut grabs = 0;
    let found = pinch_hit::capture(&path, &RAIL, Team::Ny, || {
        grabs += 1;
        Ok(if grabs == 1 {
            crowded.clone()
        } else {
            drawn.clone()
        })
    })
    .unwrap();
    assert_eq!(grabs, 2);
    assert_eq!(found, drawn);
    assert_eq!(image::open(&path).unwrap().to_rgb8(), drawn);
}

/// A rail that never draws its outline times out naming the part it failed, and keeps
/// the last frame. The route's [`pinch_hit::capture`] waits 12 s; this waits less.
#[test]
fn a_rail_wait_on_outlines_of_more_than_256_colours_times_out_naming_the_part() {
    let crowded = crowded(NY_4K_OUTGOING, GOLD, &[(NY_4K_BACK_FILL, PANEL)]);
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("rail.png");
    let error =
        pinch_hit::capture_within(&path, &RAIL, Team::Ny, Duration::from_millis(400), || {
            Ok(crowded.clone())
        })
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "Timed out waiting for the expected frame. See {} (last frame failed: outgoing \
             outline gold)",
            path.display()
        )
    );
    assert_eq!(image::open(&path).unwrap().to_rgb8(), crowded);
}

#[test]
fn a_pinch_hit_capture_whose_checks_held_before_the_input_is_refused_at_once() {
    let drawn = painted(
        (3840, 2160),
        &[(NY_4K_OUTGOING.0, GOLD), (NY_4K_BACK_FILL, PANEL)],
    );
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("rail.png");
    let mut grabs = 0;
    let error = pinch_hit::capture_from(&path, &RAIL, Team::Ny, &drawn, || {
        grabs += 1;
        Ok(drawn.clone())
    })
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "The checks for {} already held before the input, so they cannot show it",
            path.display()
        )
    );
    assert_eq!(grabs, 0);
    assert!(!path.exists());
    assert_eq!(
        image::open(scratch.path().join("rail-before.png"))
            .unwrap()
            .to_rgb8(),
        drawn
    );
}

#[test]
fn a_pinch_hit_capture_keeps_its_before_frame_and_passes_once_the_input_shows() {
    let before = painted::<i64>((3840, 2160), &[]);
    let drawn = painted(
        (3840, 2160),
        &[(NY_4K_OUTGOING.0, GOLD), (NY_4K_BACK_FILL, PANEL)],
    );
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("rail.png");
    let mut grabs = 0;
    let found = pinch_hit::capture_from(&path, &RAIL, Team::Ny, &before, || {
        grabs += 1;
        Ok(if grabs == 1 {
            before.clone()
        } else {
            drawn.clone()
        })
    })
    .unwrap();
    assert_eq!(grabs, 2);
    assert_eq!(found, drawn);
    assert_eq!(
        image::open(scratch.path().join("rail-before.png"))
            .unwrap()
            .to_rgb8(),
        before
    );
    assert_eq!(image::open(&path).unwrap().to_rgb8(), drawn);
}

#[test]
fn a_settled_pinch_hit_capture_waits_past_a_transient_idle_frame() {
    let before = painted::<i64>((3840, 2160), &[]);
    let idle = painted(
        (3840, 2160),
        &[(NY_4K_OUTGOING.0, GOLD), (NY_4K_BACK_FILL, PANEL)],
    );
    let hovered = painted(
        (3840, 2160),
        &[
            (NY_4K_OUTGOING.0, GOLD),
            (NY_4K_BACK_FILL, PANEL),
            ((2766, 1020), CONTROL_GOLD),
        ],
    );
    let frames = [&idle, &hovered, &idle, &idle];
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("rail-reopened.png");
    let mut grabs = 0;
    let found = pinch_hit::capture_settled_from(&path, &RAIL_IDLE, Team::Ny, &before, || {
        let frame = frames[grabs.min(frames.len() - 1)].clone();
        grabs += 1;
        Ok(frame)
    })
    .unwrap();
    assert_eq!(grabs, 4);
    assert_eq!(found, idle);
    assert_eq!(
        image::open(scratch.path().join("rail-reopened-before.png"))
            .unwrap()
            .to_rgb8(),
        before
    );
    assert_eq!(image::open(&path).unwrap().to_rgb8(), idle);
}
