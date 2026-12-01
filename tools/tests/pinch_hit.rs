//! `scripts/native-buy-round --pinch-hit`'s point tables and frame checks, ported from
//! `scripts/native_pinch_hit.py`'s `desktop_choice`. Every expected point below is
//! what Python's own tables print at that size: SF's from `native_game_one`'s
//! `OpeningDesk`, NY's from `native_glove.design_point` on the 1920 × 1080 study.
mod common;

use baseball_tools::{
    buy_round::Team,
    pinch_hit::{self, ON_DECK_HELP, RAIL, Rail},
};
use image::{Rgb, RgbImage};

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

/// A 1080 × 720 frame of board colour with `colour` at each of `points`.
fn painted(points: &[(Point, [u8; 3])]) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, Rgb(BOARD));
    for &((x, y), colour) in points {
        image.put_pixel(x as u32, y as u32, Rgb(colour));
    }
    image
}

/// A 1080 × 720 frame with 50 colours besides the board in rows `width` wide from
/// `left_top`, one more than `getcolors(50)` lists. One pixel further right, the
/// last column leaves a sample box that wide.
fn many_colours((left, top): Point, width: i64) -> RgbImage {
    let mut image = painted(&[]);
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
        let rail = |gold: Point, fill| painted(&[(gold, GOLD), (seat.back_fill, fill)]);
        let help = |hover: Point, focus: Option<Point>, paper| {
            let mut points = vec![(hover, seat.hover), (seat.help, paper)];
            points.extend(focus.map(|point| (point, FOCUS)));
            painted(&points)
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
                "selected",
                painted(&[seat.ready]),
                painted(&[(seat.ready.0, PANEL)]),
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
                "keyboard_focus",
                painted(&[((last - 1, seat.row), FOCUS)]),
                painted(&[((first, seat.bottom), FOCUS)]),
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
            let accept = common::save(scratch.path(), "accept.png", &accept);
            let reject = common::save(scratch.path(), "reject.png", &reject);
            let (status, stdout) = common::verdicts(&check, &accept, &reject);
            assert_eq!(
                stdout,
                format!(
                    "ok       accept {accept}\nok       reject {reject} (failed: {failed})\n\
                     Frame check holds for {check}.\n"
                ),
                "{check}"
            );
            assert_eq!(status, 0, "{check}");
        }
    }
}

/// A 3840 × 2160 frame with every pixel of the box `from`–`to` a different colour,
/// `first` at its corner and each of `points` painted: Pillow's `getcolors()` gives up
/// past 256 colours, and Python's `outline_has` then raised a `TypeError` (#155).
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

/// The route's own reading of the keyboard frame fails where Python's raised, and the
/// frame check, which has no error to give, rejects such a frame.
#[test]
fn an_outline_of_more_than_256_colours_fails_as_pythons_getcolors_did() {
    // SF's On Deck outline and help paper at 3840 × 2160, from Python's table.
    let image = crowded(
        ((2554, 668), (2578, 755)),
        POINTED,
        &[((3204, 1599), PAPER)],
    );
    let error = ON_DECK_HELP.first_failure(Team::Sf, &image).unwrap_err();
    assert_eq!(
        error.to_string(),
        "'NoneType' object is not iterable: the outline (2554, 668, 2578, 755) has more \
         than 256 colours, which Pillow's getcolors() does not list (#155)"
    );

    let scratch = common::built();
    let reject = common::save(scratch.path(), "reject.png", &image);
    let (status, stdout, _) = common::grade(&["pinch_hit.on_deck_help_sf", "--reject", &reject]);
    assert_eq!(
        stdout,
        format!(
            "ok       reject {reject} (failed: On Deck outline)\n\
             Frame check holds for pinch_hit.on_deck_help_sf.\n"
        )
    );
    assert_eq!(status, 0);
}

/// Python's `rail_ready` raised on NY's 3840 × 2160 frame whose outgoing outline still
/// showed more than 256 colours of hand art, and the uncaught `TypeError` ended its
/// wait at once (#155). The route's wait ends the same way and keeps that frame.
#[test]
fn a_rail_wait_on_an_outline_of_more_than_256_colours_ends_with_pythons_error() {
    // NY's outgoing outline and Back to hand fill at 3840 × 2160, from Python's table.
    let image = crowded(((2264, 1010), (2280, 1070)), GOLD, &[((3308, 2004), PANEL)]);
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("rail.png");
    let mut grabs = 0;
    let error = pinch_hit::capture(&path, &RAIL, Team::Ny, || {
        grabs += 1;
        Ok(image.clone())
    })
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "'NoneType' object is not iterable: the outline (2264, 1010, 2280, 1070) has more \
         than 256 colours, which Pillow's getcolors() does not list (#155) (last frame \
         failed: None)"
    );
    assert_eq!(grabs, 1);
    assert_eq!(image::open(&path).unwrap().to_rgb8(), image);
}
