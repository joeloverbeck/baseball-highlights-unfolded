//! `scripts/native-world-series`'s frame checks on synthetic frames painted at the
//! review's points (`art/manager-review/world-series/REVIEW.md`): at 1080 × 720 the
//! result page's **Back to the final play** paper at (340, 494) and **Leave the
//! ballpark** at (560, 494), and the between-games ticket's paper at (225, 620) and
//! (855, 620); at 1280 × 800 and 3756 × 2074 the same design points scaled by the
//! Press Box UI scale (1.1111 and 2.8806) and centred. Each screen's check must hold
//! on its own frame and fail on the others', so a reopen that lands on the desk, or a
//! press that leaves the page, cannot pass. Every screen with the Press Box also
//! requires its closed strip to hold its chips (#313, #322).
use baseball_tools::checks::Part;
use baseball_tools::world_series::{
    BETWEEN_NY, BETWEEN_SF, DECIDING_DESK, EMPTY_SLOT, RESULT_PAGE, SIZES,
};
use image::{Rgb, RgbImage};

const PAGE: [u8; 3] = [21, 40, 47];
const TICKET: [u8; 3] = [235, 214, 176];
const BUTTON_PAPER: [u8; 3] = [247, 232, 204];
const LEAVE: [u8; 3] = [255, 194, 122];
const OPEN: [u8; 3] = [255, 197, 125];
const START: [u8; 3] = [245, 199, 122];
const SF_WON: [u8; 3] = [230, 186, 123];
const NY_WON: [u8; 3] = [161, 187, 184];
const FACE: [u8; 3] = [180, 162, 150];
/// The closed Press Box strip, its top border, and the Play chip's "Your turn" amber.
const STRIP: [u8; 3] = [24, 42, 48];
const STRIP_BORDER: [u8; 3] = [168, 134, 78];
const PLAY_CHIP: [u8; 3] = [198, 152, 74];

type Points = [((u32, u32), [u8; 3])];

fn frame(size: (u32, u32), background: [u8; 3], points: &Points) -> RgbImage {
    let mut image = RgbImage::from_pixel(size.0, size.1, Rgb(background));
    for &((x, y), colour) in points {
        image.put_pixel(x, y, Rgb(colour));
    }
    image
}

/// The Press Box UI scale at `size`.
fn scale((width, height): (u32, u32)) -> f64 {
    (f64::from(width) / 1080.)
        .min(f64::from(height) / 720.)
        .max(1.)
}

/// Fill `rows` of `image`, between columns `x0` and `x1`, with `colour`.
fn fill(image: &mut RgbImage, x0: u32, x1: u32, rows: std::ops::Range<u32>, colour: [u8; 3]) {
    for y in rows {
        for x in x0..x1 {
            image.put_pixel(x, y, Rgb(colour));
        }
    }
}

/// Paint the closed Press Box strip across the bottom 38 design pixels of `image`,
/// under its 2-pixel top border.
fn with_strip(mut image: RgbImage) -> RgbImage {
    let (width, height) = image.dimensions();
    let s = scale((width, height));
    let top = (f64::from(height) - 38. * s).round() as u32;
    let border_end = (f64::from(height) - 36. * s).round() as u32;
    fill(&mut image, 0, width, top..border_end, STRIP_BORDER);
    fill(&mut image, 0, width, border_end..height, STRIP);
    image
}

fn holds(parts: &[Part], image: &RgbImage) -> bool {
    parts.iter().all(|(_, part)| part(image))
}

/// The five screens at `SIZES[index]`: between games from SF and from NY, the result
/// page, the deciding desk and the emptied Buy Row. All but the last show the strip.
fn screens(index: usize) -> [(&'static str, RgbImage); 5] {
    let size = SIZES[index];
    let pick = |points: [(u32, u32); 3]| points[index];
    let ticket = [
        (pick([(225, 620), (290, 689), (972, 1786)]), TICKET),
        (pick([(855, 620), (990, 689), (2786, 1786)]), TICKET),
        (pick([(282, 602), (354, 669), (1136, 1734)]), SF_WON),
        (pick([(328, 640), (405, 711), (1268, 1844)]), NY_WON),
    ];
    let start = (pick([(440, 463), (529, 514), (1502, 1334)]), START);
    let between_sf = with_strip(frame(size, [36, 60, 64], &[&ticket[..], &[start]].concat()));
    let between_ny = with_strip(frame(size, [36, 60, 64], &ticket));
    let result = with_strip(frame(
        size,
        PAGE,
        &[
            (pick([(60, 240), (107, 267), (495, 691)]), TICKET),
            (pick([(340, 494), (418, 549), (1302, 1423)]), BUTTON_PAPER),
            (pick([(560, 494), (662, 549), (1936, 1423)]), LEAVE),
        ],
    ));
    let desk = with_strip(frame(
        size,
        [32, 56, 62],
        &[(pick([(650, 557), (800, 635), (2216, 1680)]), OPEN)],
    ));
    let empty_slot = frame(
        size,
        PAGE,
        &[(pick([(663, 200), (782, 230), (2283, 656)]), FACE)],
    );
    [
        ("between from SF", between_sf),
        ("between from NY", between_ny),
        ("result page", result),
        ("deciding desk", desk),
        ("empty slot", empty_slot),
    ]
}

const CHECKS: [(&str, &[Part]); 5] = [
    ("between from SF", BETWEEN_SF),
    ("between from NY", BETWEEN_NY),
    ("result page", RESULT_PAGE),
    ("deciding desk", DECIDING_DESK),
    ("empty slot", EMPTY_SLOT),
];

#[test]
fn each_world_series_check_holds_only_on_its_own_screen_at_every_size() {
    for index in 0..SIZES.len() {
        for (screen, image) in screens(index) {
            for (check, parts) in CHECKS {
                assert_eq!(
                    holds(parts, &image),
                    check == screen,
                    "{check} on the {screen} frame at {:?}",
                    SIZES[index]
                );
            }
        }
    }
}

#[test]
fn the_press_box_screens_refuse_a_chip_that_grows_out_of_the_strip() {
    for (index, size) in SIZES.into_iter().enumerate() {
        let s = scale(size);
        let border_end = (f64::from(size.1) - 36. * s).round() as u32;
        // A chip as #313 drew it at 1280 × 800: from the border's lower edge off the
        // bottom of the window. And one that has grown only downwards, off the bottom.
        let overflowing = [border_end..size.1, border_end + (12. * s) as u32..size.1];
        // A one-line chip, about 22 design pixels tall and centred in the strip.
        let fitting = border_end + (7. * s) as u32..size.1 - (7. * s) as u32;
        let with_press_box = screens(index)
            .into_iter()
            .filter(|(screen, _)| *screen != "empty slot");
        for (screen, image) in with_press_box {
            let (_, parts) = CHECKS.iter().find(|(check, _)| *check == screen).unwrap();
            let mut fits = image.clone();
            fill(
                &mut fits,
                (400. * s) as u32,
                (540. * s) as u32,
                fitting.clone(),
                PLAY_CHIP,
            );
            assert!(
                holds(parts, &fits),
                "{screen} with a chip inside the strip at {size:?}"
            );
            for rows in overflowing.clone() {
                let mut grown = image.clone();
                fill(
                    &mut grown,
                    (400. * s) as u32,
                    (540. * s) as u32,
                    rows.clone(),
                    PLAY_CHIP,
                );
                assert!(
                    !holds(parts, &grown),
                    "{screen} with a chip over rows {rows:?} at {size:?}"
                );
            }
        }
    }
}

#[test]
fn the_empty_slot_check_refuses_a_slot_with_a_price() {
    for (size, face, slot, price) in [
        ((1080, 720), (663, 200), (820, 220), (820, 330)),
        ((1280, 800), (782, 230), (971, 253), (971, 385)),
        ((3756, 2074), (2283, 656), (2843, 685), (2843, 1064)),
    ] {
        let refilled = frame(size, PAGE, &[(face, FACE), (slot, FACE)]);
        assert!(
            !holds(EMPTY_SLOT, &refilled),
            "a face in slot 5 at {size:?}"
        );
        let priced = frame(size, PAGE, &[(face, FACE), (price, [245, 232, 204])]);
        assert!(
            !holds(EMPTY_SLOT, &priced),
            "a price under slot 5 at {size:?}"
        );
    }
}
