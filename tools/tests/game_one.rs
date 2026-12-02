//! `scripts/native-buy-round --game-one --opening`'s independent desk reading and frame
//! checks. Expected points are what `scripts/native_game_one.py`'s `OpeningDesk`
//! returns at each client size, and the maximized desk is the accepted review's
//! (`art/manager-review/wide-layout/REVIEW.md`, D): a 1691 × 980 park and 501 × 697
//! faces.
//! That Python file is readable at commit `ca9a65f`.
mod common;

use common::verdict;

use baseball_tools::{
    buy_round::Team,
    checks::Part,
    game_one::{
        CHOSEN_OUTLINE, HOVER_DISABLED, ON_DECK_PRIVATE, OpeningDesk, SELECTION_KEPT,
        buy_help_rows, check_buy_help_fits, check_home_marker, check_price_badges, check_reading,
    },
};
use image::{Rgb, RgbImage};
use serde_json::json;

type Point = (i64, i64);

/// Python's `OpeningDesk(size)` at one client size, point by point.
struct Expected {
    size: (u32, u32),
    footer: [Point; 5],
    symbol_help: Point,
    hand: [Point; 4],
    readings: [Point; 5],
    buy_row: [Point; 3],
    buy_rail: [Point; 2],
    buy_help_rail: (u32, u32, u32, u32),
    runs_row: (i64, i64, i64, i64),
    pinch_rail: [Point; 4],
}

const EXPECTED: [Expected; 5] = [
    Expected {
        size: (1080, 720),
        footer: [(713, 669), (440, 659), (967, 681), (779, 681), (888, 669)],
        symbol_help: (305, 305),
        hand: [(815, 230), (441, 222), (908, 228), (470, 260)],
        readings: [(42, 537), (94, 543), (232, 543), (233, 580), (94, 580)],
        buy_row: [(767, 386), (155, 230), (671, 501)],
        buy_rail: [(829, 95), (1052, 342)],
        buy_help_rail: (818, 132, 1062, 477),
        runs_row: (288, 19, 628, 47),
        pinch_rail: [(400, 200), (700, 450), (340, 520), (1100, 100)],
    },
    Expected {
        size: (1280, 800),
        footer: [(872, 743), (489, 732), (1154, 757), (946, 757), (1067, 743)],
        symbol_help: (339, 373),
        hand: [(986, 256), (570, 247), (1089, 253), (602, 289)],
        readings: [(51, 597), (124, 603), (318, 603), (319, 644), (124, 644)],
        buy_row: [(892, 429), (212, 256), (786, 557)],
        buy_rail: [(1002, 106), (1250, 380)],
        buy_help_rail: (990, 147, 1261, 530),
        runs_row: (341, 21, 719, 52),
        pinch_rail: [(524, 222), (858, 500), (458, 578), (1302, 111)],
    },
    Expected {
        size: (3840, 2160),
        footer: [
            (2739, 2007),
            (1320, 1977),
            (3501, 2043),
            (2937, 2043),
            (3264, 2007),
        ],
        symbol_help: (915, 1411),
        hand: [(3264, 678), (2179, 655), (3534, 672), (2263, 765)],
        readings: [
            (1039, 1600),
            (1186, 1618),
            (1580, 1618),
            (1582, 1729),
            (1186, 1729),
        ],
        buy_row: [(2601, 1158), (765, 690), (2313, 1503)],
        buy_rail: [(3090, 285), (3759, 1026)],
        buy_help_rail: (3057, 396, 3789, 1431),
        runs_row: (1024, 57, 2044, 141),
        pinch_rail: [(2029, 595), (2842, 1326), (1884, 1560), (3946, 300)],
    },
    Expected {
        size: (3756, 2074),
        footer: [
            (2699, 1927),
            (1267, 1898),
            (3430, 1962),
            (2889, 1962),
            (3203, 1927),
        ],
        symbol_help: (879, 1360),
        hand: [(3186, 663), (2108, 639), (3454, 657), (2192, 749)],
        readings: [
            (1006, 1541),
            (1148, 1558),
            (1525, 1558),
            (1528, 1665),
            (1148, 1665),
        ],
        buy_row: [(2532, 1112), (769, 663), (2255, 1443)],
        buy_rail: [(3036, 274), (3678, 985)],
        buy_help_rail: (3004, 380, 3707, 1374),
        runs_row: (1002, 55, 1981, 135),
        pinch_rail: [(1961, 576), (2768, 1296), (1817, 1498), (3863, 288)],
    },
    Expected {
        size: (3440, 1440),
        footer: [
            (2706, 1338),
            (880, 1318),
            (3214, 1362),
            (2838, 1362),
            (3056, 1338),
        ],
        symbol_help: (610, 974),
        hand: [(3044, 460), (2296, 444), (3230, 456), (2354, 520)],
        readings: [
            (1531, 1100),
            (1629, 1112),
            (1891, 1112),
            (1893, 1186),
            (1629, 1186),
        ],
        buy_row: [(2174, 772), (950, 460), (1982, 1002)],
        buy_rail: [(2940, 190), (3386, 684)],
        buy_help_rail: (2918, 264, 3406, 954),
        runs_row: (917, 38, 1597, 94),
        pinch_rail: [(2194, 400), (2754, 900), (2094, 1040), (3514, 200)],
    },
];

#[test]
fn the_desk_returns_pythons_points_at_every_size() {
    for expected in EXPECTED {
        let desk = OpeningDesk::new(expected.size);
        let size = expected.size;
        let footer = [(713, 669), (440, 659), (967, 681), (779, 681), (888, 669)]
            .map(|(x, y)| desk.footer(x, y));
        assert_eq!(footer, expected.footer, "footer at {size:?}");
        assert_eq!(desk.symbol_help(305, 10), expected.symbol_help);
        let hand = [(815, 230), (441, 222), (908, 228), (470, 260)].map(|(x, y)| desk.hand(x, y));
        assert_eq!(hand, expected.hand, "hand at {size:?}");
        let readings = [(42, 537), (94, 543), (232, 543), (233, 580), (94, 580)]
            .map(|(x, y)| desk.readings(x, y));
        assert_eq!(readings, expected.readings, "readings at {size:?}");
        let buy_row = [(767, 386), (155, 230), (671, 501)].map(|(x, y)| desk.buy_row(x, y));
        assert_eq!(buy_row, expected.buy_row, "Buy Row at {size:?}");
        let buy_rail = [(829, 95), (1052, 342)].map(|(x, y)| desk.buy_rail(x, y));
        assert_eq!(buy_rail, expected.buy_rail, "Buy Row rail at {size:?}");
        assert_eq!(desk.buy_help_rail(), expected.buy_help_rail, "{size:?}");
        assert_eq!(desk.runs_row(), expected.runs_row, "runs row at {size:?}");
        let pinch =
            [(400, 200), (700, 450), (340, 520), (1100, 100)].map(|(x, y)| desk.pinch_rail(x, y));
        assert_eq!(pinch, expected.pinch_rail, "pinch-hit rail at {size:?}");
    }
}

/// At 3756 × 2074 the selected board measures a 1691 × 980 park and 501 × 697 faces.
#[test]
fn the_maximized_desk_matches_the_selected_board() {
    let desk = OpeningDesk::new((3756, 2074));
    let (left, top) = desk.hand(355, 109);
    let (right, bottom) = desk.hand(355 + 174, 109 + 242);
    assert_eq!((right - left, bottom - top), (501, 697));
    // The park runs from y 108 to 14 units above the symbol help, in window pixels.
    let park = desk.symbol_help(0, -14).1 - desk.buy_row(0, 108).1;
    assert_eq!(((desk.column * desk.scale).round(), park), (1691.0, 980));
}

/// A 1280 × 800 frame with `colour` at each of `points`, Python's points for that
/// client: Set On Deck (872, 743), hand help (339, 373), the Buy Row deck panel
/// (1002, 106), lower-row help (1250, 380), an inspection (1067, 743), the readings
/// (51, 597) and the hovered outline from (892, 429) to the price at x 900.
fn painted(points: &[((u32, u32), [u8; 3])]) -> RgbImage {
    common::painted((1280, 800), points)
}

/// A 1280 × 800 Buy Row with `count` help rows on the probe column x 996.
fn help_rows(count: u32) -> RgbImage {
    let mut image = RgbImage::from_pixel(1280, 800, Rgb([1, 2, 3]));
    for row in 0..count {
        for y in 160 + 70 * row..220 + 70 * row {
            image.put_pixel(996, y, Rgb(PAPERS[row as usize % 2]));
        }
    }
    image
}

/// Each `game_one.*` check accepts the frame Python's closure accepts and rejects
/// its neighbour, naming the part that failed.
#[test]
fn each_opening_check_accepts_its_frame_and_names_the_failed_part() {
    const SET_ON_DECK: (u32, u32) = (872, 743);
    const HELP: (u32, u32) = (339, 373);
    const FIRST_OUTLINE: (u32, u32) = (468, 256);
    const POINTED: [u8; 3] = [167, 214, 201];
    const OPENING_HEADER: [u8; 3] = [12, 32, 36];
    let lower = |outline: bool| {
        let mut points = vec![((1250, 380), PAPERS[0])];
        if outline {
            points.push(((899, 429), [167, 214, 201]));
        } else {
            points.push(((900, 429), [167, 214, 201]));
        }
        painted(&points)
    };
    let cases = [
        (
            "game_one.on_deck_disabled",
            painted(&[(SET_ON_DECK, [38, 58, 61])]),
            painted(&[(SET_ON_DECK, [255, 197, 125])]),
            "Set On Deck disabled",
        ),
        (
            "game_one.on_deck_lit",
            painted(&[(SET_ON_DECK, [255, 197, 125])]),
            painted(&[(SET_ON_DECK, [38, 58, 61])]),
            "Set On Deck lit",
        ),
        (
            "game_one.hand_help",
            painted(&[(HELP, PAPERS[0]), (FIRST_OUTLINE, POINTED)]),
            painted(&[(HELP, [16, 38, 43]), (FIRST_OUTLINE, POINTED)]),
            "hand help",
        ),
        (
            "game_one.hand_help",
            painted(&[(HELP, PAPERS[0]), (FIRST_OUTLINE, POINTED)]),
            painted(&[(HELP, PAPERS[0])]),
            "hovered face outline",
        ),
        (
            "game_one.hand_help_closed",
            painted(&[(HELP, [16, 38, 43])]),
            painted(&[(HELP, PAPERS[0])]),
            "hand help closed",
        ),
        (
            "game_one.buy_row",
            painted(&[((1002, 106), [23, 50, 56])]),
            painted(&[((1002, 105), [23, 50, 56])]),
            "Buy Row",
        ),
        (
            "game_one.lower_row_help",
            lower(true),
            lower(false),
            "hovered outline",
        ),
        (
            "game_one.lower_row_help",
            lower(true),
            painted(&[((899, 429), [167, 214, 201])]),
            "help paper",
        ),
        (
            "game_one.inspection",
            painted(&[((1067, 743), [23, 50, 56]), (SET_ON_DECK, OPENING_HEADER)]),
            painted(&[(SET_ON_DECK, OPENING_HEADER)]),
            "inspection",
        ),
        (
            "game_one.inspection",
            painted(&[((1067, 743), [23, 50, 56]), (SET_ON_DECK, OPENING_HEADER)]),
            painted(&[((1067, 743), [23, 50, 56]), (SET_ON_DECK, [255, 197, 125])]),
            "no opening action",
        ),
        (
            "game_one.readings",
            painted(&[((51, 597), [23, 50, 56])]),
            painted(&[((1067, 743), [23, 50, 56])]),
            "readings",
        ),
        (
            "game_one.buy_help_cleared",
            help_rows(0),
            help_rows(1),
            "no help",
        ),
        (
            "game_one.buy_help_one_row",
            help_rows(1),
            help_rows(2),
            "one row",
        ),
        (
            "game_one.buy_help_two_rows",
            help_rows(2),
            help_rows(1),
            "two rows",
        ),
        (
            "game_one.buy_help_shown",
            help_rows(1),
            help_rows(0),
            "help",
        ),
    ];
    for (check, accept, reject, failed) in cases {
        let scratch = common::built();
        common::save(scratch.path(), "accept.png", &accept);
        common::save(scratch.path(), "reject.png", &reject);
        common::holds(scratch.path(), check, "accept.png", "reject.png", failed);
    }
}

const HEADER: [u8; 3] = [12, 32, 36];
const PALE: [u8; 3] = [230, 230, 230];
const MARKER: [u8; 3] = [255, 197, 125];
const SCORES: [(u32, u32, [u8; 3]); 2] = [(300, 310, PALE), (318, 325, PALE)];
const NY: [(u32, u32, [u8; 3]); 2] = [(400, 410, PALE), (420, 425, PALE)];

/// A 1080 × 720 header whose runs row holds ink over the columns `left..=right`.
fn header(runs: &[(u32, u32, [u8; 3])]) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, Rgb(HEADER));
    for &(left, right, colour) in runs {
        for x in left..=right {
            for y in 23..43 {
                image.put_pixel(x, y, Rgb(colour));
            }
        }
    }
    image
}

fn marker_message(runs: &[(u32, u32, [u8; 3])], home: Team, name: &str) -> String {
    match check_home_marker(&header(runs), home, name) {
        Ok(()) => "ok".to_owned(),
        Err(error) => error.to_string(),
    }
}

/// Python's messages for the same frames, from `check_home_marker`.
#[test]
fn the_home_marker_follows_its_clubs_runs_clear_of_both_scores() {
    let marker = [(340, 345, MARKER), (352, 370, MARKER)];
    let runs = [&SCORES[..], &marker, &NY].concat();
    assert_eq!(marker_message(&runs, Team::Sf, "Home SF"), "ok");
    let ink = |runs: &str| format!("runs row ink [{runs}] (units from the row's left edge)");
    let six = "(12, 22, 'pale'), (30, 37, 'pale'), (52, 57, 'gold'), (64, 82, 'gold'), \
               (112, 122, 'pale'), (132, 137, 'pale')";
    assert_eq!(
        marker_message(&runs, Team::Ny, "Home NY"),
        format!(
            "The Home marker must follow NY's runs. Home NY: {}",
            ink(six)
        )
    );
    let overlap = [&SCORES[..], &[(326, 345, MARKER), (352, 370, MARKER)], &NY].concat();
    assert_eq!(
        marker_message(&overlap, Team::Sf, "Overlap"),
        format!(
            "A score overlaps the Home marker. Overlap: {}",
            ink(
                "(12, 22, 'pale'), (30, 57, 'gold'), (64, 82, 'gold'), (112, 122, 'pale'), \
                 (132, 137, 'pale')"
            )
        )
    );
    let close = [&SCORES[..], &[(330, 345, MARKER), (352, 370, MARKER)], &NY].concat();
    assert_eq!(
        marker_message(&close, Team::Sf, "Close"),
        format!(
            "The pennant must clear its club's runs. Close: {}",
            ink(
                "(12, 22, 'pale'), (30, 37, 'pale'), (42, 57, 'gold'), (64, 82, 'gold'), \
                 (112, 122, 'pale'), (132, 137, 'pale')"
            )
        )
    );
    let crowded = [&SCORES[..], &[(340, 345, MARKER), (352, 390, MARKER)], &NY].concat();
    assert_eq!(
        marker_message(&crowded, Team::Sf, "Crowded"),
        format!(
            "A visible gap must separate Home from the next score. Crowded: {}",
            ink(
                "(12, 22, 'pale'), (30, 37, 'pale'), (52, 57, 'gold'), (64, 102, 'gold'), \
                 (112, 122, 'pale'), (132, 137, 'pale')"
            )
        )
    );
    assert_eq!(
        marker_message(&[&SCORES[..], &marker].concat(), Team::Sf, "Missing"),
        format!(
            "Expected both scores and one pennant and Home label. Missing: {}",
            ink("(12, 22, 'pale'), (30, 37, 'pale'), (52, 57, 'gold'), (64, 82, 'gold')")
        )
    );
    let last = [&SCORES[..], &NY, &[(440, 445, MARKER), (452, 470, MARKER)]].concat();
    assert_eq!(marker_message(&last, Team::Ny, "Last"), "ok");
}

const PAPERS: [[u8; 3]; 2] = [[248, 238, 217], [237, 220, 186]];

/// A 1080 × 720 Buy Row whose help rail holds paper rows `(paper, top, bottom)`
/// across its width, with one dark pixel at `ink`.
fn helps(rows: &[([u8; 3], u32, u32)], ink: Option<(u32, u32)>) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, Rgb([16, 38, 43]));
    for &(paper, top, bottom) in rows {
        for y in top..bottom {
            for x in 818..1062 {
                image.put_pixel(x, y, Rgb(paper));
            }
        }
    }
    if let Some((x, y)) = ink {
        image.put_pixel(x, y, Rgb([0, 0, 0]));
    }
    image
}

fn fits(image: &RgbImage, slot: i64, pinch_hitter: bool) -> String {
    let name = if pinch_hitter {
        "Derek Belanger"
    } else {
        "Average Joe"
    };
    let player = json!({"name": name, "pinch_hitter": pinch_hitter});
    let desk = OpeningDesk::new((1080, 720));
    match check_buy_help_fits(image, &desk, slot, &player) {
        Ok(()) => "ok".to_owned(),
        Err(error) => error.to_string(),
    }
}

/// Python's rows and messages for the same frames, from `buy_help_rows` and
/// `check_buy_help_fits`.
#[test]
fn buy_row_help_fits_its_rows_between_the_deck_and_the_readings() {
    let desk = OpeningDesk::new((1080, 720));
    let upper = [(PAPERS[0], 151, 219)];
    let lower = [(PAPERS[0], 333, 401), (PAPERS[1], 401, 469)];
    assert_eq!(
        buy_help_rows(&helps(&lower, None), &desk).unwrap(),
        [(PAPERS[0], 333, 401), (PAPERS[1], 401, 469)]
    );
    assert_eq!(fits(&helps(&upper, None), 2, false), "ok");
    assert_eq!(fits(&helps(&lower, None), 6, true), "ok");
    assert_eq!(
        fits(&helps(&upper, None), 2, true),
        "Derek Belanger's help needs 2 alternating symbol rows, found [((248, 238, 217), 151, 219)]"
    );
    assert_eq!(
        fits(&helps(&[(PAPERS[0], 156, 224)], None), 2, false),
        "Average Joe's help must open at the upper offer row"
    );
    let high = [(PAPERS[0], 320, 388), (PAPERS[1], 388, 456)];
    assert_eq!(
        fits(&helps(&high, None), 6, true),
        "Derek Belanger's help must end above the readings"
    );
    assert_eq!(
        fits(&helps(&[(PAPERS[0], 132, 200)], None), 1, false),
        "Average Joe's help must stay between the Free Agent Deck and the readings"
    );
    assert_eq!(
        fits(&helps(&lower, Some((900, 468))), 6, true),
        "Derek Belanger's symbol text must clear its row edges; window row 468 of rows \
         401..469 has ink at x [900]..[900]"
    );
    assert_eq!(
        fits(&helps(&upper, Some((1058, 151))), 2, false),
        "Average Joe's symbol text must clear its row edges; window row 151 of rows \
         151..219 has ink at x [1058]..[1058]"
    );
}

/// A 1080 × 720 frame, where Python's desk points are the approved design's, with
/// `colour` at each of `points`.
fn approved(points: &[((u32, u32), [u8; 3])]) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, Rgb([1, 2, 3]));
    for &((x, y), colour) in points {
        image.put_pixel(x, y, Rgb(colour));
    }
    image
}

/// What `replay_desktop` requires of a frame it already captured, with Python's
/// messages: Set On Deck at (713, 669), the chosen outline at (815, 230) and the
/// opponent's On Deck face at (470, 260).
#[test]
fn each_reading_holds_on_its_frame_and_fails_with_pythons_message() {
    const SET_ON_DECK: (u32, u32) = (713, 669);
    const OUTLINE: (u32, u32) = (815, 230);
    const DISABLED: [u8; 3] = [38, 58, 61];
    const GOLD: [u8; 3] = [255, 197, 125];
    let cases: [(Part, RgbImage, RgbImage, &str); 4] = [
        (
            HOVER_DISABLED,
            approved(&[(SET_ON_DECK, DISABLED)]),
            approved(&[(SET_ON_DECK, GOLD)]),
            "Hover must leave Set On Deck disabled",
        ),
        (
            CHOSEN_OUTLINE,
            approved(&[(OUTLINE, GOLD)]),
            approved(&[(SET_ON_DECK, GOLD)]),
            "The chosen face needs a visible outline",
        ),
        (
            SELECTION_KEPT,
            approved(&[(OUTLINE, GOLD), (SET_ON_DECK, GOLD)]),
            approved(&[(OUTLINE, GOLD), (SET_ON_DECK, DISABLED)]),
            "Reading another card must leave the selection and footer action visible",
        ),
        (
            ON_DECK_PRIVATE,
            approved(&[((470, 260), [16, 38, 43])]),
            approved(&[]),
            "An opponent's On Deck face must stay private",
        ),
    ];
    for (reading, accept, reject, message) in cases {
        assert_eq!(verdict(check_reading(&accept, reading)), "ok", "{message}");
        assert_eq!(verdict(check_reading(&reject, reading)), message);
    }
}

/// The `lower-row-buy-help` frame at 1080 × 720: the price badges' last pixels on rows
/// 111 and 386 must stay 11 pixels left of the rail at x 818, and the hovered face's
/// outline, from x 767, one pixel left of the badge at x 774.
#[test]
fn price_badges_clear_the_deck_panel_the_tooltip_and_the_hovered_outline() {
    const PRICE: [u8; 3] = [40, 67, 71];
    let market = |upper: u32, lower: u32, outline: Option<u32>| {
        let mut points = vec![((upper, 111), PRICE), ((lower, 386), PRICE)];
        points.extend(outline.map(|x| ((x, 386), [167, 214, 201])));
        check_price_badges(&approved(&points))
    };
    let badge = "The price badge must clear the deck panel and the lower-row tooltip";
    assert_eq!(verdict(market(806, 806, Some(772))), "ok");
    assert_eq!(verdict(market(807, 806, Some(772))), badge);
    assert_eq!(verdict(market(806, 807, Some(772))), badge);
    assert_eq!(
        verdict(market(806, 806, Some(773))),
        "The price badge must also clear the hovered face's outline"
    );
    // Python's `max` of no outline pixels raised.
    assert_eq!(
        verdict(market(806, 806, None)),
        "The hovered face shows no outline"
    );
}

/// Python's `getpixel` raised `IndexError` for a point off the frame.
#[test]
fn a_point_off_the_frame_fails_as_pythons_getpixel_did() {
    let small = RgbImage::from_pixel(10, 10, Rgb([248, 238, 217]));
    let error = buy_help_rows(&small, &OpeningDesk::new((1080, 720))).unwrap_err();
    assert_eq!(error.to_string(), "image index out of range");
}
