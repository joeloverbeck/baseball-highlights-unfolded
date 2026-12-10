//! `scripts/native-world-series`'s frame checks on synthetic frames painted at the
//! review's points (`art/manager-review/world-series/REVIEW.md`): at 1080 × 720 the
//! result page's **Back to the final play** paper at (340, 494) and **Leave the
//! ballpark** at (560, 494), and the between-games ticket's paper at (225, 620) and
//! (855, 620); at 3756 × 2074 the same design points scaled by 2.8806 and centred.
//! Each screen's check must hold on its own frame and fail on the others', so a
//! reopen that lands on the desk, or a press that leaves the page, cannot pass.
use baseball_tools::checks::Part;
use baseball_tools::world_series::{
    BETWEEN_NY, BETWEEN_SF, DECIDING_DESK, EMPTY_SLOT, RESULT_PAGE,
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

type Points = [((u32, u32), [u8; 3])];

fn frame(size: (u32, u32), background: [u8; 3], points: &Points) -> RgbImage {
    let mut image = RgbImage::from_pixel(size.0, size.1, Rgb(background));
    for &((x, y), colour) in points {
        image.put_pixel(x, y, Rgb(colour));
    }
    image
}

fn holds(parts: &[Part], image: &RgbImage) -> bool {
    parts.iter().all(|(_, part)| part(image))
}

/// The four screens at one size: between games from SF and from NY, the result page,
/// the deciding desk and the emptied Buy Row.
fn screens(size: (u32, u32), large: bool) -> [(&'static str, RgbImage); 5] {
    let pick = |small: (u32, u32), big: (u32, u32)| if large { big } else { small };
    let ticket = [
        (pick((225, 620), (972, 1786)), TICKET),
        (pick((855, 620), (2786, 1786)), TICKET),
        (pick((282, 602), (1136, 1734)), SF_WON),
        (pick((328, 640), (1268, 1844)), NY_WON),
    ];
    let start = (pick((440, 463), (1502, 1334)), START);
    let between_sf = frame(size, [36, 60, 64], &[&ticket[..], &[start]].concat());
    let between_ny = frame(size, [36, 60, 64], &ticket);
    let result = frame(
        size,
        PAGE,
        &[
            (pick((60, 240), (495, 691)), TICKET),
            (pick((340, 494), (1302, 1423)), BUTTON_PAPER),
            (pick((560, 494), (1936, 1423)), LEAVE),
        ],
    );
    let desk = frame(
        size,
        [32, 56, 62],
        &[(pick((650, 557), (2216, 1680)), OPEN)],
    );
    let empty_slot = frame(size, PAGE, &[(pick((663, 200), (2283, 656)), FACE)]);
    [
        ("between from SF", between_sf),
        ("between from NY", between_ny),
        ("result page", result),
        ("deciding desk", desk),
        ("empty slot", empty_slot),
    ]
}

#[test]
fn each_world_series_check_holds_only_on_its_own_screen_at_both_sizes() {
    let checks: [(&str, &[Part]); 5] = [
        ("between from SF", BETWEEN_SF),
        ("between from NY", BETWEEN_NY),
        ("result page", RESULT_PAGE),
        ("deciding desk", DECIDING_DESK),
        ("empty slot", EMPTY_SLOT),
    ];
    for (size, large) in [((1080, 720), false), ((3756, 2074), true)] {
        for (screen, image) in screens(size, large) {
            for (check, parts) in checks {
                assert_eq!(
                    holds(parts, &image),
                    check == screen,
                    "{check} on the {screen} frame at {size:?}"
                );
            }
        }
    }
}

#[test]
fn the_empty_slot_check_refuses_a_slot_with_a_price() {
    for (size, slot, price) in [
        ((1080, 720), (820, 220), (820, 330)),
        ((3756, 2074), (2843, 685), (2843, 1064)),
    ] {
        let face = if size.0 == 1080 {
            (663, 200)
        } else {
            (2283, 656)
        };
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
