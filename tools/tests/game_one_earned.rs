//! `scripts/native-buy-round --game-one --earned-buy-round(-after-extras)`'s desktop
//! checks that read only the frame, ported from `scripts/native_game_one.py`'s
//! `earned_buy_desktop` and `earned_demotion`. Each is one Python lambda, so its only
//! part is `ready`. The frames are synthetic 1080 × 720 clients painted at the pixels
//! Python's `design_point`, `point`, `row_runs`, `demotion_faces` and
//! `secondary_offer_faces` read, and the verdicts are what Python's lambdas give.
//! That Python file is readable at commit `ca9a65f`. `game_one.earned_buy_row` has no
//! Python lambda: it adds to `card_boxes`'s faces a part that both layouts of the
//! first-buyer buttons fail (#163).
mod common;

use common::{DUGOUT_PAPER, FRAME, PAPER, expect, fill};
use image::{Rgb, RgbImage};

const SIZE: (u32, u32) = (1080, 720);
const BOARD: Rgb<u8> = Rgb([1, 2, 3]);
const GOLD: Rgb<u8> = Rgb([245, 199, 122]);
const PANEL: Rgb<u8> = Rgb([36, 60, 64]);

fn board() -> RgbImage {
    RgbImage::from_pixel(SIZE.0, SIZE.1, BOARD)
}

/// `count` runs of `colour`, `width` wide every `pitch` from x 20, on row `y`.
fn runs(image: &mut RgbImage, y: u32, count: u32, (width, pitch): (u32, u32), colour: Rgb<u8>) {
    for index in 0..count {
        let left = 20 + pitch * index;
        fill(image, (left, y), (left + width, y + 1), colour);
    }
}

#[test]
fn the_final_scorebook_shows_its_paper() {
    let check = "game_one.earned_final_scorebook";
    // design_point((1080, 720), 1142, 835) is (642, 526).
    let mut image = board();
    image.put_pixel(642, 526, PAPER);
    expect(check, &image, "accept", None);
    image.put_pixel(642, 526, BOARD);
    image.put_pixel(642, 527, PAPER);
    expect(check, &image, "reject", Some("ready"));
}

/// SF's two gold order buttons at the foot: runs of 100 from x 600 and 800 on row 657,
/// which `order_buttons` reads on rows from 655 below 709, every second.
fn foot_buttons(image: &mut RgbImage) {
    fill(image, (600, 657), (700, 658), GOLD);
    fill(image, (800, 657), (900, 658), GOLD);
}

#[test]
fn sf_reads_two_order_buttons_in_the_right_half() {
    let check = "game_one.earned_order_buttons";
    // Rows from 655 below 709, every second; runs of at least 81 from x 540.
    let mut image = board();
    foot_buttons(&mut image);
    expect(check, &image, "accept", None);
    let mut odd = board();
    fill(&mut odd, (600, 656), (700, 657), GOLD);
    fill(&mut odd, (800, 656), (900, 657), GOLD);
    expect(check, &odd, "reject", Some("ready"));
    let mut left = board();
    fill(&mut left, (400, 657), (500, 658), GOLD);
    fill(&mut left, (800, 657), (900, 658), GOLD);
    expect(check, &left, "reject", Some("ready"));
}

#[test]
fn the_buy_row_waits_for_the_first_buyer_buttons_to_go() {
    let check = "game_one.earned_buy_row";
    // Six faces of at least 90 in the top 52 %, rows 200 apart: the Buy Row's offers.
    let mut market = board();
    for y in [100, 300] {
        runs(&mut market, y, 6, (100, 170), FRAME);
    }
    expect(check, &market, "accept", None);
    // The chooser's two buttons still drawn below the offers (#163). After the extras
    // they stand at the foot, where `order_buttons` scans rows from 655.
    let gone = Some("first-buyer buttons gone");
    let mut mixed = market.clone();
    foot_buttons(&mut mixed);
    expect(check, &mixed, "reject", gone);
    // In regulation they stand on the row at 78 %, 562, as runs of at least 120.
    let mut regulation = market.clone();
    fill(&mut regulation, (720, 562), (880, 563), GOLD);
    fill(&mut regulation, (896, 562), (1050, 563), GOLD);
    expect(check, &regulation, "reject", gone);
    // The chooser alone: its buttons, no offers.
    let mut chooser = board();
    foot_buttons(&mut chooser);
    expect(check, &chooser, "reject", Some("six framed faces"));
}

/// `count` eligible faces, wrapped past six and in two rows past eight, above the six
/// replenished offers.
fn eligible(count: u32) -> RgbImage {
    let mut image = board();
    let wrapped = count > 6;
    let (first, second) = (count.min(8), count.saturating_sub(8));
    if wrapped {
        // Faces of at least 55, rows more than 85 apart; offers from row 432.
        for y in [80, 200] {
            runs(&mut image, y, first, (60, 120), FRAME);
        }
        for y in [270, 380] {
            runs(&mut image, y, second, (60, 120), GOLD);
        }
    } else {
        // Faces of at least 90, rows more than 144 apart; offers from row 382.
        for y in [100, 300] {
            runs(&mut image, y, first, (100, 170), FRAME);
        }
    }
    let top = if wrapped { 440 } else { 400 };
    for y in [top, 560] {
        runs(&mut image, y, 6, (60, 170), FRAME);
    }
    image
}

#[test]
fn each_demotion_waits_for_its_eligible_faces_and_six_offers() {
    for count in [5, 6, 11, 14] {
        let check = format!("game_one.eligible_and_six_offers_{count}");
        expect(&check, &eligible(count), "accept", None);
        expect(&check, &eligible(count + 1), "reject", Some("ready"));
    }
    // Unwrapped offers start at 53 %, too high for a wrapped demotion.
    let mut high = eligible(14);
    fill(&mut high, (0, 440), (1080, 441), BOARD);
    runs(&mut high, 400, 6, (60, 170), FRAME);
    expect(
        "game_one.eligible_and_six_offers_14",
        &high,
        "reject",
        Some("ready"),
    );
}

#[test]
fn the_completed_buy_round_shows_its_panel() {
    // point((1080, 720), 0.04, 0.26) is (43, 187) and 0.96 is x 1037.
    let mut image = board();
    image.put_pixel(43, 187, PANEL);
    expect("game_one.completed_buy_round", &image, "accept", None);
    expect("game_one.completed_page", &image, "reject", Some("ready"));
    image.put_pixel(1037, 187, PANEL);
    expect("game_one.completed_page", &image, "accept", None);
    image.put_pixel(43, 187, BOARD);
    expect(
        "game_one.completed_buy_round",
        &image,
        "reject",
        Some("ready"),
    );
}

#[test]
fn each_reopened_dugout_shows_its_tiles_on_paper() {
    for (count, club) in [(14, "sf"), (11, "ny")] {
        let check = format!("game_one.{club}_dugout_page");
        // Tiles of at least 30 on row 245; the paper at (432, 612).
        let mut image = board();
        runs(&mut image, 245, count, (35, 70), PANEL);
        expect(&check, &image, "reject", Some("ready"));
        image.put_pixel(432, 612, DUGOUT_PAPER);
        expect(&check, &image, "accept", None);
        runs(&mut image, 245, count + 1, (35, 70), PANEL);
        expect(&check, &image, "reject", Some("ready"));
    }
}
