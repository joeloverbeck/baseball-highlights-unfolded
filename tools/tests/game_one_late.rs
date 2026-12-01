//! `scripts/native-buy-round --game-one --long-extra-inning`'s desktop checks, ported
//! from `scripts/native_game_one.py`'s `late_extra_desktop`, `check_reading_header`
//! and `check_previous_pair_help`. Each is one Python lambda, so its only part is
//! `ready`. The frames are synthetic 1080 × 720 desks painted at the client pixels
//! Python's `extra_desk`, `design_point` and `OpeningDesk` give, and the expected
//! verdicts are what Python's lambdas give for the same frames.
mod common;

use common::{BOARD, GOLD, PAPER, expect};
use image::{Rgb, RgbImage};

const DISABLED: Rgb<u8> = Rgb([38, 58, 61]);
const DESK_GOLD: Rgb<u8> = Rgb([255, 197, 125]);
const HELP_PAPER: Rgb<u8> = Rgb([248, 238, 217]);
const SECOND_ROW: Rgb<u8> = Rgb([237, 220, 186]);
/// `extra_commit_color`'s pixel, `extra_skip_color`'s and the help rows'.
const COMMIT: (u32, u32) = (855, 666);
const SKIP: (u32, u32) = (267, 77);
const FIRST: (u32, u32) = (388, 533);
const SECOND: (u32, u32) = (388, 563);
const OUTLINES: [(u32, u32); 2] = [(26, 390), (26, 445)];

fn painted(points: &[((u32, u32), Rgb<u8>)]) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BOARD);
    for &((x, y), colour) in points {
        image.put_pixel(x, y, colour);
    }
    image
}

#[test]
fn each_ticket_waits_for_commit_from_hand_disabled() {
    let check = "game_one.extra_ticket_ready";
    expect(check, &painted(&[(COMMIT, DISABLED)]), "accept", None);
    expect(
        check,
        &painted(&[(COMMIT, DESK_GOLD)]),
        "reject",
        Some("ready"),
    );
}

#[test]
fn the_blind_pinch_hit_shows_the_scorebook_border() {
    let check = "game_one.blind_pinch_hit";
    // design_point((1080, 720), 1142, 345) is (642, 250); two rows either side count.
    expect(check, &painted(&[((642, 252), GOLD)]), "accept", None);
    expect(
        check,
        &painted(&[((642, 253), GOLD)]),
        "reject",
        Some("ready"),
    );
}

#[test]
fn the_recycle_runs_and_settles() {
    let ready = (COMMIT, DISABLED);
    let check = "game_one.recycle_in_progress";
    expect(check, &painted(&[ready, (SKIP, GOLD)]), "accept", None);
    expect(check, &painted(&[ready]), "reject", Some("ready"));
    expect(check, &painted(&[(SKIP, GOLD)]), "reject", Some("ready"));
    let selected = (COMMIT, DESK_GOLD);
    expect(
        "game_one.recycle_settled",
        &painted(&[selected]),
        "accept",
        None,
    );
    let skipping = [selected, (SKIP, GOLD)];
    expect(
        "game_one.recycle_settled",
        &painted(&skipping),
        "reject",
        Some("ready"),
    );
    expect(
        "game_one.recycle_settled",
        &painted(&[ready]),
        "reject",
        Some("ready"),
    );
    expect(
        "game_one.pinch_hit_settled",
        &painted(&[ready]),
        "accept",
        None,
    );
    expect(
        "game_one.pinch_hit_settled",
        &painted(&[selected]),
        "reject",
        Some("ready"),
    );
}

#[test]
fn the_dugout_reading_draws_the_opening_header() {
    let check = "game_one.dugout_header";
    let header = Rgb([12, 32, 36]);
    expect(check, &painted(&[((10, 30), header)]), "accept", None);
    expect(
        check,
        &painted(&[((10, 31), header)]),
        "reject",
        Some("ready"),
    );
}

#[test]
fn the_final_scorebook_shows_two_tickets_and_no_third() {
    let check = "game_one.final_tickets";
    let tickets = [((642, 260), PAPER), ((642, 314), PAPER)];
    expect(check, &painted(&tickets), "accept", None);
    let third = [tickets[0], tickets[1], ((642, 380), PAPER)];
    expect(check, &painted(&third), "reject", Some("ready"));
    expect(check, &painted(&tickets[..1]), "reject", Some("ready"));
}

#[test]
fn the_previous_pair_help_reads_rows_and_outlines() {
    let ready = (COMMIT, DISABLED);
    expect("game_one.help_cleared", &painted(&[ready]), "accept", None);
    let help = (FIRST, HELP_PAPER);
    let shown = [ready, help];
    expect(
        "game_one.help_cleared",
        &painted(&shown),
        "reject",
        Some("ready"),
    );
    let private = [help, (SECOND, SECOND_ROW)];
    expect("game_one.private_help", &painted(&private), "accept", None);
    expect(
        "game_one.average_help",
        &painted(&private),
        "reject",
        Some("ready"),
    );
    expect("game_one.average_help", &painted(&[help]), "accept", None);
    expect(
        "game_one.private_help",
        &painted(&[help]),
        "reject",
        Some("ready"),
    );
    for (index, check) in ["game_one.sf_thumbnail_help", "game_one.ny_thumbnail_help"]
        .into_iter()
        .enumerate()
    {
        let outlined = [help, (OUTLINES[index], GOLD)];
        expect(check, &painted(&outlined), "accept", None);
        expect(check, &painted(&[help]), "reject", Some("ready"));
        let both = [help, (OUTLINES[0], GOLD), (OUTLINES[1], GOLD)];
        expect(check, &painted(&both), "reject", Some("ready"));
        // A private hover's second row fails the thumbnail check.
        let private = [outlined[0], outlined[1], (SECOND, SECOND_ROW)];
        expect(check, &painted(&private), "reject", Some("ready"));
    }
}
