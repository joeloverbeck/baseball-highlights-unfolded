//! Named frame checks: predicates over a captured window that a smoke waits on and
//! `scripts/frame-check` grades by name. A check is a list of named parts that must
//! all hold, in order, so a timeout or a rejection names the first part that failed.
//!
//! Each entry records the Python check it replaces. The helpers reproduce Pillow's
//! and Python's arithmetic exactly, including `round`'s ties to even.
use image::RgbImage;

pub type Part = (&'static str, fn(&RgbImage) -> bool);

/// The gold of the game's actions and of a hovered face's outline, as the Python
/// routes read it.
pub const GOLD: [u8; 3] = [245, 199, 122];
/// The paper of a control that [`GOLD`] marks when chosen: the Glove outcome cards,
/// the Finish buying buttons and the runner rows (Python's `native_glove.PAPER`).
pub const CONTROL_PAPER: [u8; 3] = [235, 214, 176];

pub struct FrameCheck {
    pub name: &'static str,
    /// The Python check this one replaces, for the migration record.
    pub python: &'static str,
    pub parts: &'static [Part],
}

pub const REGISTRY: &[FrameCheck] = {
    use crate::{game_one, game_one::earned, glove, pinch_hit, runner_targets, stadium};
    &[
        FrameCheck {
            name: "order.chooser_ready",
            python: "native_purchase_order.order_ready(image, chooser=True)",
            parts: crate::order::CHOOSER_READY,
        },
        FrameCheck {
            name: "start_game.matchup_sf",
            python: "native_game_start.exercise_native's matchup closure for team sf",
            parts: crate::start_game::MATCHUP_SF,
        },
        FrameCheck {
            name: "start_game.matchup_ny",
            python: "native_game_start.exercise_native's matchup closure for team ny",
            parts: crate::start_game::MATCHUP_NY,
        },
        FrameCheck {
            name: "start_game.dugout_faces",
            python: "native_game_start.exercise_native's closure dugout_faces",
            parts: crate::start_game::DUGOUT_FACES,
        },
        FrameCheck {
            name: "start_game.club_panel",
            python: "native_game_start.exercise_native's closure club_panel",
            parts: crate::start_game::CLUB_PANEL,
        },
        FrameCheck {
            name: "start_game.started",
            python: "native_game_start.exercise_native's started closure (not club_panel)",
            parts: crate::start_game::STARTED,
        },
        FrameCheck {
            name: "market.card_boxes",
            python: "native_market.card_boxes",
            parts: crate::market::CARD_BOXES,
        },
        FrameCheck {
            name: "market.rendered",
            python: "native_market.review_window's closure rendered",
            parts: crate::market::RENDERED,
        },
        FrameCheck {
            name: "glove.no_choices",
            python: "native_glove.no_choices",
            parts: glove::NO_CHOICES,
        },
        FrameCheck {
            name: "glove.faces_visible",
            python: "native_glove.faces_visible",
            parts: glove::FACES_VISIBLE,
        },
        FrameCheck {
            name: "glove.stadium_rendered",
            python: "native_glove.stadium_rendered",
            parts: glove::STADIUM_RENDERED,
        },
        FrameCheck {
            name: "glove.ny_pending",
            python: "native_glove.capture_review(…, no_choices)",
            parts: glove::NY_PENDING,
        },
        FrameCheck {
            name: "glove.pending",
            python: "native_glove.capture_review(…, selection_is(image, None))",
            parts: glove::PENDING,
        },
        FrameCheck {
            name: "glove.selected_1",
            python: "native_glove.capture_review(…, selection_is(image, 1))",
            parts: glove::SELECTED[0],
        },
        FrameCheck {
            name: "glove.selected_2",
            python: "native_glove.capture_review(…, selection_is(image, 2))",
            parts: glove::SELECTED[1],
        },
        FrameCheck {
            name: "glove.batter_help",
            python: "native_glove.capture_review(…, border_at(image, 974, 800, (FOCUS,)) and HELP at (1055, 265))",
            parts: glove::BATTER_HELP,
        },
        FrameCheck {
            name: "glove.batter_dismissed",
            python: "native_glove.capture_review(…, no HELP at (1055, 265))",
            parts: glove::BATTER_DISMISSED,
        },
        FrameCheck {
            name: "glove.defender_help",
            python: "native_glove.capture_review(…, HELP at (506, 266))",
            parts: glove::DEFENDER_HELP,
        },
        FrameCheck {
            name: "glove.keyboard_box_1",
            python: "native_glove.capture_review(…, border_at(image, 1310, 342, (FOCUS,)))",
            parts: glove::KEYBOARD[0],
        },
        FrameCheck {
            name: "glove.keyboard_box_2",
            python: "native_glove.capture_review(…, border_at(image, 1702, 342, (FOCUS,)))",
            parts: glove::KEYBOARD[1],
        },
        FrameCheck {
            name: "glove.focus_moved_1",
            python: "native_glove.capture_review(…, selection_is(image, 1) and border_at(image, 1702, 342, (FOCUS,)))",
            parts: glove::FOCUS_MOVED[0],
        },
        FrameCheck {
            name: "glove.focus_moved_2",
            python: "native_glove.capture_review(…, selection_is(image, 2) and border_at(image, 1702, 603, (FOCUS,)))",
            parts: glove::FOCUS_MOVED[1],
        },
        FrameCheck {
            name: "glove.resolved_1",
            python: "native_glove.capture_review(…, resolved, box 1)",
            parts: glove::RESOLVED[0],
        },
        FrameCheck {
            name: "glove.resolved_2",
            python: "native_glove.capture_review(…, resolved, box 2)",
            parts: glove::RESOLVED[1],
        },
        FrameCheck {
            name: "capture.rendered",
            python: "native_capture.rendered",
            parts: crate::capture::RENDERED,
        },
        FrameCheck {
            name: "signing.secondary_offers",
            python: "native_signing.secondary_offers (and secondary_offer_faces)",
            parts: crate::signing::SECONDARY_OFFERS,
        },
        FrameCheck {
            name: "signing.pending_demotion",
            python: "native_signing.review_window's closure pending_faces \
                     (and review_recovery_and_pass's ready lambda)",
            parts: crate::signing::PENDING_DEMOTION,
        },
        FrameCheck {
            name: "signing.finish_buttons",
            python: "native_signing.review_window's len(finish_buttons(frame(), scale)) == 2",
            parts: crate::signing::FINISH_BUTTONS,
        },
        FrameCheck {
            name: "glove.selection_none",
            python: "native_glove.selection_is(image, None)",
            parts: glove::SELECTION_NONE,
        },
        FrameCheck {
            name: "glove.selection_1",
            python: "native_glove.selection_is(image, 1)",
            parts: glove::SELECTION_OF[0],
        },
        FrameCheck {
            name: "glove.selection_2",
            python: "native_glove.selection_is(image, 2)",
            parts: glove::SELECTION_OF[1],
        },
        FrameCheck {
            name: "order.observer_ready",
            python: "native_purchase_order.order_ready(image, chooser=False)",
            parts: crate::order::OBSERVER_READY,
        },
        FrameCheck {
            name: "game_two.committed",
            python: "native_game_two.replay_desktop's committed lambda \
                     (field_frame_ready, native_glove.no_choices and pawn_at(image, 1))",
            parts: crate::game_two::COMMITTED,
        },
        FrameCheck {
            name: "names.opening",
            python: "native_names.choose_starter's opening.png lambda ((10, 20) == (26, 41, 33))",
            parts: crate::names::OPENING,
        },
        FrameCheck {
            name: "buy_round.opening",
            python: "native_buy_round.smoke's opening.png lambda (red of (966, 628) > 230)",
            parts: crate::default_round::OPENING,
        },
        FrameCheck {
            name: "buy_round.finished",
            python: "native_buy_round.smoke's closure completed_matchup",
            parts: crate::default_round::FINISHED,
        },
        FrameCheck {
            name: "buy_round.history",
            python: "native_buy_round.smoke's history.png lambda (not completed_matchup)",
            parts: crate::default_round::HISTORY,
        },
        FrameCheck {
            name: "stadium.rendered",
            python: "native_stadium.review_window's closure rendered",
            parts: stadium::RENDERED,
        },
        FrameCheck {
            name: "stadium.waiting",
            python: "native_stadium.review_window's closure waiting_frame",
            parts: stadium::WAITING,
        },
        FrameCheck {
            name: "stadium.park",
            python: "native_stadium.check_park",
            parts: stadium::PARK,
        },
        FrameCheck {
            name: "stadium.first_focused",
            python: "native_stadium.review_window: outline(frame(), first, s, FOCUS)",
            parts: stadium::FIRST_FOCUSED,
        },
        FrameCheck {
            name: "stadium.first_disclosed",
            python: "native_stadium.review_window: outline(frame(), first, s, GOLD)",
            parts: stadium::FIRST_DISCLOSED,
        },
        FrameCheck {
            name: "stadium.first_play_focused",
            python: "native_stadium.review_window: action_span(frame(), first, s, FOCUS)",
            parts: stadium::FIRST_PLAY_FOCUSED,
        },
        FrameCheck {
            name: "stadium.dismissed",
            python: "native_stadium.review_window: Escape keeps the face focused without Play",
            parts: stadium::DISMISSED,
        },
        FrameCheck {
            name: "stadium.second_opened",
            python: "native_stadium.review_window: Tab reopening on a different face",
            parts: stadium::SECOND_OPENED,
        },
        FrameCheck {
            name: "stadium.hovered_1",
            python: "native_stadium.review_window: Play, 32 and 14 units under face 1",
            parts: stadium::HOVERED[0],
        },
        FrameCheck {
            name: "stadium.hovered_2",
            python: "native_stadium.review_window: Play, 32 and 14 units under face 2",
            parts: stadium::HOVERED[1],
        },
        FrameCheck {
            name: "stadium.hovered_3",
            python: "native_stadium.review_window: Play, 32 and 14 units under face 3",
            parts: stadium::HOVERED[2],
        },
        FrameCheck {
            name: "stadium.hovered_4",
            python: "native_stadium.review_window: Play, 32 and 14 units under face 4",
            parts: stadium::HOVERED[3],
        },
        FrameCheck {
            name: "stadium.hovered_5",
            python: "native_stadium.review_window: Play, 32 and 14 units under face 5",
            parts: stadium::HOVERED[4],
        },
        FrameCheck {
            name: "stadium.hovered_6",
            python: "native_stadium.review_window: Play, 32 and 14 units under face 6",
            parts: stadium::HOVERED[5],
        },
        FrameCheck {
            name: "game_one.on_deck_disabled",
            python: "native_game_one.replay_desktop: capture(…, set_on_deck, DISABLED)",
            parts: game_one::ON_DECK_DISABLED,
        },
        FrameCheck {
            name: "game_one.on_deck_lit",
            python: "native_game_one.replay_desktop: capture(…, set_on_deck, GOLD)",
            parts: game_one::ON_DECK_LIT,
        },
        FrameCheck {
            name: "game_one.hand_help",
            python: "native_game_one.replay_desktop: capture(…, help_paper, PAPER)",
            parts: game_one::HAND_HELP,
        },
        FrameCheck {
            name: "game_one.hand_help_closed",
            python: "native_game_one.replay_desktop: capture(…, help_paper, BACKGROUND)",
            parts: game_one::HAND_HELP_CLOSED,
        },
        FrameCheck {
            name: "game_one.buy_row",
            python: "native_game_one.replay_desktop: capture(…, desk.buy_rail(829, 95), PANEL)",
            parts: game_one::BUY_ROW,
        },
        FrameCheck {
            name: "game_one.lower_row_help",
            python: "native_game_one.replay_desktop's lower-row-buy-help lambda",
            parts: game_one::LOWER_ROW_HELP,
        },
        FrameCheck {
            name: "game_one.inspection",
            python: "native_game_one.replay_desktop: capture(…, desk.footer(888, 669), PANEL)",
            parts: game_one::INSPECTION,
        },
        FrameCheck {
            name: "game_one.readings",
            python: "native_game_one.replay_desktop: capture(…, desk.readings(42, 537), PANEL)",
            parts: game_one::READINGS,
        },
        FrameCheck {
            name: "game_one.buy_help_cleared",
            python: "native_game_one.replay_desktop's clear_buy_help (lambda rows: not rows)",
            parts: game_one::BUY_HELP_CLEARED,
        },
        FrameCheck {
            name: "game_one.buy_help_one_row",
            python: "native_game_one.replay_desktop: settled_buy_help(…, len(rows) == 1)",
            parts: game_one::BUY_HELP_ONE_ROW,
        },
        FrameCheck {
            name: "game_one.buy_help_two_rows",
            python: "native_game_one.replay_desktop: settled_buy_help(…, len(rows) == 2)",
            parts: game_one::BUY_HELP_TWO_ROWS,
        },
        FrameCheck {
            name: "game_one.buy_help_shown",
            python: "native_game_one.replay_desktop: settled_buy_help(…, bool)",
            parts: game_one::BUY_HELP_SHOWN,
        },
        FrameCheck {
            name: "game_one.fresh_opening",
            python: "native_game_one.check_fresh_desktop's closure opening_rendered",
            parts: game_one::FRESH_OPENING,
        },
        FrameCheck {
            name: "game_one.save_pending",
            python: "native_game_one.regulation_desktop: capture_review(…, no_choices and pawn_at(image, 1))",
            parts: game_one::SAVE_PENDING,
        },
        FrameCheck {
            name: "game_one.save_sources",
            python: "native_game_one.visitor_save_desktop: capture(\"sources\", …getcolors(50) is None)",
            parts: game_one::SAVE_SOURCES,
        },
        FrameCheck {
            name: "game_one.save_on_deck_help",
            python: "native_game_one.visitor_save_desktop: capture(\"on-deck-help\", …)",
            parts: game_one::SAVE_ON_DECK_HELP,
        },
        FrameCheck {
            name: "game_one.save_glove_pending",
            python: "native_game_one.visitor_save_desktop: selection_is(image, None, action_y=736)",
            parts: game_one::SAVE_GLOVE_PENDING,
        },
        FrameCheck {
            name: "game_one.save_glove_selected",
            python: "native_game_one.visitor_save_desktop: selection_is(image, 2, action_y=736)",
            parts: game_one::SAVE_GLOVE_SELECTED,
        },
        FrameCheck {
            name: "game_one.save_final",
            python: "native_game_one.visitor_save_desktop's capture_result: capture(f\"{label}-final\", …)",
            parts: game_one::SAVE_FINAL,
        },
        FrameCheck {
            name: "game_one.extra_commitment_opened",
            python: "native_game_one.EXTRA_COMMITMENT_OPENED",
            parts: game_one::EXTRA_COMMITMENT_OPENED,
        },
        FrameCheck {
            name: "game_one.extra_reveal",
            python: "native_game_one.extra_inning_desktop: take(\"visitor-observes-joint-reveal\", no_choices)",
            parts: game_one::EXTRA_REVEAL,
        },
        FrameCheck {
            name: "game_one.extra_glove_pending",
            python: "native_game_one.extra_inning_desktop: take(\"home-glove\", selection_is(image, None, action_y=803))",
            parts: game_one::EXTRA_GLOVE_PENDING,
        },
        FrameCheck {
            name: "game_one.extra_glove_selected",
            python: "native_game_one.extra_inning_desktop: take(\"home-glove-selected\", selection_is(image, 1, action_y=803))",
            parts: game_one::EXTRA_GLOVE_SELECTED,
        },
        FrameCheck {
            name: "game_one.extra_settled",
            python: "native_game_one.extra_inning_desktop: take(\"settled-scorebook\", …)",
            parts: game_one::EXTRA_SETTLED,
        },
        FrameCheck {
            name: "game_one.extra_ticket_ready",
            python: "native_game_one.extra_ticket_ready",
            parts: game_one::EXTRA_TICKET_READY,
        },
        FrameCheck {
            name: "game_one.blind_pinch_hit",
            python: "native_game_one.late_extra_desktop: capture(\"blind-pinch-hit\", …)",
            parts: game_one::BLIND_PINCH_HIT,
        },
        FrameCheck {
            name: "game_one.recycle_in_progress",
            python: "native_game_one.late_extra_desktop: capture(\"in-progress\", …)",
            parts: game_one::RECYCLE_IN_PROGRESS,
        },
        FrameCheck {
            name: "game_one.recycle_settled",
            python: "native_game_one.late_extra_desktop: capture(\"settled\", …) for recycle",
            parts: game_one::RECYCLE_SETTLED,
        },
        FrameCheck {
            name: "game_one.pinch_hit_settled",
            python: "native_game_one.late_extra_desktop: capture(\"settled\", …) for pinch-hit",
            parts: game_one::PINCH_HIT_SETTLED,
        },
        FrameCheck {
            name: "game_one.dugout_header",
            python: "native_game_one.check_reading_header: capture_when(…sf-dugout-10-10.png, …)",
            parts: game_one::DUGOUT_HEADER,
        },
        FrameCheck {
            name: "game_one.final_tickets",
            python: "native_game_one.late_extra_desktop: capture_when(…{seat}-final.png, …)",
            parts: game_one::FINAL_TICKETS,
        },
        FrameCheck {
            name: "game_one.help_cleared",
            python: "native_game_one.check_previous_pair_help's clear",
            parts: game_one::HELP_CLEARED,
        },
        FrameCheck {
            name: "game_one.private_help",
            python: "native_game_one.check_previous_pair_help: capture(\"private-help\", …)",
            parts: game_one::PRIVATE_HELP,
        },
        FrameCheck {
            name: "game_one.average_help",
            python: "native_game_one.check_previous_pair_help: capture(\"average-help\", …)",
            parts: game_one::AVERAGE_HELP,
        },
        FrameCheck {
            name: "game_one.sf_thumbnail_help",
            python: "native_game_one.check_previous_pair_help's showing_target, SF",
            parts: game_one::THUMBNAIL_HELP[0],
        },
        FrameCheck {
            name: "game_one.ny_thumbnail_help",
            python: "native_game_one.check_previous_pair_help's showing_target, NY",
            parts: game_one::THUMBNAIL_HELP[1],
        },
        FrameCheck {
            name: "game_one.earned_final_scorebook",
            python: "native_game_one.earned_buy_desktop: capture(\"final-scorebook\", …)",
            parts: earned::FINAL_SCOREBOOK,
        },
        FrameCheck {
            name: "game_one.earned_order_buttons",
            python: "native_game_one.earned_buy_desktop's order_buttons (buy-first-sf)",
            parts: earned::ORDER_BUTTONS,
        },
        FrameCheck {
            name: "game_one.eligible_and_six_offers_5",
            python: "native_game_one.earned_demotion: capture(\"5-eligible-and-six-offers\", …)",
            parts: earned::ELIGIBLE_AND_OFFERS[0],
        },
        FrameCheck {
            name: "game_one.eligible_and_six_offers_6",
            python: "native_game_one.earned_demotion: capture(\"6-eligible-and-six-offers\", …)",
            parts: earned::ELIGIBLE_AND_OFFERS[1],
        },
        FrameCheck {
            name: "game_one.eligible_and_six_offers_11",
            python: "native_game_one.earned_demotion: capture(\"11-eligible-and-six-offers\", …)",
            parts: earned::ELIGIBLE_AND_OFFERS[2],
        },
        FrameCheck {
            name: "game_one.eligible_and_six_offers_14",
            python: "native_game_one.earned_demotion: capture(\"14-eligible-and-six-offers\", …)",
            parts: earned::ELIGIBLE_AND_OFFERS[3],
        },
        FrameCheck {
            name: "game_one.completed_buy_round",
            python: "native_game_one.earned_buy_desktop: capture(\"completed-buy-round\", …)",
            parts: earned::COMPLETED_BUY_ROUND,
        },
        FrameCheck {
            name: "game_one.completed_page",
            python: "native_game_one.earned_buy_desktop's completed_page",
            parts: earned::COMPLETED_PAGE,
        },
        FrameCheck {
            name: "game_one.sf_dugout_page",
            python: "native_game_one.earned_buy_desktop's dugout_page, count=14",
            parts: earned::DUGOUT_PAGES[0],
        },
        FrameCheck {
            name: "game_one.ny_dugout_page",
            python: "native_game_one.earned_buy_desktop's dugout_page, count=11",
            parts: earned::DUGOUT_PAGES[1],
        },
        FrameCheck {
            name: "pinch_hit.hand_sf",
            python: "native_pinch_hit.desktop_choice's hand_ready, SF",
            parts: pinch_hit::HAND.parts[0],
        },
        FrameCheck {
            name: "pinch_hit.hand_ny",
            python: "native_pinch_hit.desktop_choice's hand_ready, NY",
            parts: pinch_hit::HAND.parts[1],
        },
        FrameCheck {
            name: "pinch_hit.selected_sf",
            python: "native_pinch_hit.desktop_choice's selected/returned lambda, SF",
            parts: pinch_hit::SELECTED.parts[0],
        },
        FrameCheck {
            name: "pinch_hit.selected_ny",
            python: "native_pinch_hit.desktop_choice's selected/returned lambda, NY",
            parts: pinch_hit::SELECTED.parts[1],
        },
        FrameCheck {
            name: "pinch_hit.rail_sf",
            python: "native_pinch_hit.desktop_choice's rail_ready, SF",
            parts: pinch_hit::RAIL.parts[0],
        },
        FrameCheck {
            name: "pinch_hit.rail_ny",
            python: "native_pinch_hit.desktop_choice's rail_ready, NY",
            parts: pinch_hit::RAIL.parts[1],
        },
        FrameCheck {
            name: "pinch_hit.keyboard_focus_sf",
            python: "native_pinch_hit.desktop_choice's keyboard-focus lambda, SF",
            parts: pinch_hit::KEYBOARD_FOCUS.parts[0],
        },
        FrameCheck {
            name: "pinch_hit.keyboard_focus_ny",
            python: "native_pinch_hit.desktop_choice's keyboard-focus lambda, NY",
            parts: pinch_hit::KEYBOARD_FOCUS.parts[1],
        },
        FrameCheck {
            name: "pinch_hit.on_deck_help_sf",
            python: "native_pinch_hit.desktop_choice's on_deck_help, SF",
            parts: pinch_hit::ON_DECK_HELP.parts[0],
        },
        FrameCheck {
            name: "pinch_hit.on_deck_help_ny",
            python: "native_pinch_hit.desktop_choice's on_deck_help, NY",
            parts: pinch_hit::ON_DECK_HELP.parts[1],
        },
        FrameCheck {
            name: "runner_targets.one_clear",
            python: "native_runner_targets.desktop_result's visible: one base, none selected",
            parts: runner_targets::ONE_CLEAR,
        },
        FrameCheck {
            name: "runner_targets.one_first",
            python: "native_runner_targets.desktop_result's visible: one base, first selected",
            parts: runner_targets::ONE_FIRST,
        },
        FrameCheck {
            name: "runner_targets.two_clear",
            python: "native_runner_targets.desktop_result's visible: two bases, none selected",
            parts: runner_targets::TWO_CLEAR,
        },
        FrameCheck {
            name: "runner_targets.two_first",
            python: "native_runner_targets.desktop_result's visible: two bases, first selected",
            parts: runner_targets::TWO_FIRST,
        },
        FrameCheck {
            name: "runner_targets.two_second",
            python: "native_runner_targets.desktop_result's visible: two bases, second selected",
            parts: runner_targets::TWO_SECOND,
        },
        FrameCheck {
            name: "runner_targets.two_both",
            python: "native_runner_targets.desktop_result's visible: two bases, both selected",
            parts: runner_targets::TWO_BOTH,
        },
    ]
};

pub fn find(name: &str) -> Option<&'static FrameCheck> {
    REGISTRY.iter().find(|check| check.name == name)
}

/// The name of the first part `image` fails, if any.
pub fn first_failure(parts: &[Part], image: &RgbImage) -> Option<&'static str> {
    parts
        .iter()
        .find(|(_, holds)| !holds(image))
        .map(|(name, _)| *name)
}

/// Python's `round(value)`: to the nearest integer, ties to even.
pub fn round(value: f64) -> i64 {
    value.round_ties_even() as i64
}

/// `min(width / 1080, height / 720)`: how far a client of `size` scales the
/// 1080 × 720 window that the buy-round routes measure against.
pub fn scale((width, height): (u32, u32)) -> f64 {
    f64::min(f64::from(width) / 1080.0, f64::from(height) / 720.0)
}

/// `(round(width × x), round(height × y))`: a point at fractions of a frame.
pub fn point((width, height): (u32, u32), x: f64, y: f64) -> (i64, i64) {
    (round(f64::from(width) * x), round(f64::from(height) * y))
}

/// The client pixel at `(x, y)` of the selected 1920 × 1080 match study, scaled to
/// fit `size` and centred: Python's `native_glove.design_point`.
pub fn design_point((width, height): (u32, u32), x: f64, y: f64) -> (i64, i64) {
    let (width, height) = (f64::from(width), f64::from(height));
    let scale = (width / 1920.0).min(height / 1080.0);
    (
        round((width - 1920.0 * scale) / 2.0 + x * scale),
        round((height - 1080.0 * scale) / 2.0 + y * scale),
    )
}

/// The client box `(left, top, right, bottom)` of a match-study box: Python's
/// `native_glove.design_rect`.
pub fn design_rect(size: (u32, u32), left: f64, top: f64, right: f64, bottom: f64) -> Bounds {
    let ((left, top), (right, bottom)) = (
        design_point(size, left, top),
        design_point(size, right, bottom),
    );
    (left as u32, top as u32, right as u32, bottom as u32)
}

/// A client box, `(left, top, right, bottom)`, as Pillow's `crop` takes it.
pub type Bounds = (u32, u32, u32, u32);

/// Whether two frames hold the same pixels within `bounds`: Python's
/// `not ImageChops.difference(a.crop(bounds), b.crop(bounds)).getbbox()`.
pub fn same_within(a: &RgbImage, b: &RgbImage, (left, top, right, bottom): Bounds) -> bool {
    (top..bottom).all(|y| {
        (left..right).all(|x| {
            pixel(a, (i64::from(x), i64::from(y))) == pixel(b, (i64::from(x), i64::from(y)))
        })
    })
}

/// The pixel at `(x, y)`, or nothing outside the frame.
pub fn pixel(image: &RgbImage, (x, y): (i64, i64)) -> Option<[u8; 3]> {
    let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    (x < image.width() && y < image.height()).then(|| image.get_pixel(x, y).0)
}

/// Whether Pillow's `image.crop((left, top, right, bottom)).getcolors(most)` is
/// `None`: the box holds more than `most` distinct colours. Pillow pads a box that
/// leaves the frame with black.
pub fn more_colours_than(
    image: &RgbImage,
    (left, top): (i64, i64),
    (right, bottom): (i64, i64),
    most: usize,
) -> bool {
    crate::pillow::getcolors(image, (left, top, right, bottom), most).is_none()
}
