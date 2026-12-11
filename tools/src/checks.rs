//! Named frame checks: predicates over a captured window that a smoke waits on and
//! `scripts/frame-check` grades by name. A check is a list of named parts that must
//! all hold, in order, so a timeout or a rejection names the first part that failed.
//!
//! A registered check's constant can gate several routes: `--game-two` waits on
//! `start_game::DUGOUT_FACES`. Before changing a check, grep its constant across
//! `tools/src`, then grade and rerun every route that uses it.
//!
//! Python's checks defined these (the `scripts/native_*.py` files, readable at
//! commit `ca9a65f`). The helpers reproduce Pillow's and Python's arithmetic
//! exactly, including `round`'s ties to even.
use image::RgbImage;

pub type Part = (&'static str, fn(&RgbImage) -> bool);

/// The gold of the game's actions and of a hovered face's outline, as the Python
/// routes read it.
pub const GOLD: [u8; 3] = [245, 199, 122];
/// The paper of a control that [`GOLD`] marks when chosen: the Glove outcome cards,
/// the Finish buying buttons and the runner rows (Python's `native_glove.PAPER`).
pub const CONTROL_PAPER: [u8; 3] = [235, 214, 176];
/// The panel of the completed Buy Round's matchup and of the reopened Dugouts' club
/// panel and tiles (Python's `club_panel`).
pub const PANEL_COLOUR: [u8; 3] = [36, 60, 64];
/// The paper of the Dugout page's Close Dugout button and of the closed panel's
/// Inspect Dugout buttons.
pub const DUGOUT_PAPER: [u8; 3] = [247, 232, 204];

pub struct FrameCheck {
    pub name: &'static str,
    pub parts: &'static [Part],
}

/// A [`REGISTRY`] entry.
const fn check(name: &'static str, parts: &'static [Part]) -> FrameCheck {
    FrameCheck { name, parts }
}

#[rustfmt::skip]
pub const REGISTRY: &[FrameCheck] = {
    use crate::{game_one, game_one::earned, glove, pinch_hit, runner_targets, stadium};
    &[
        check("order.chooser_ready", crate::order::CHOOSER_READY),
        check("start_game.matchup_sf", crate::start_game::MATCHUP_SF),
        check("start_game.matchup_ny", crate::start_game::MATCHUP_NY),
        check("start_game.dugout_faces", crate::start_game::DUGOUT_FACES),
        check("start_game.club_panel", crate::start_game::CLUB_PANEL),
        check("start_game.started", crate::start_game::STARTED),
        check("market.card_boxes", crate::market::CARD_BOXES),
        check("market.rendered", crate::market::RENDERED),
        check("glove.no_choices", glove::NO_CHOICES),
        check("glove.faces_visible", glove::FACES_VISIBLE),
        check("glove.stadium_rendered", glove::STADIUM_RENDERED),
        check("glove.ny_pending", glove::NY_PENDING),
        check("glove.pending", glove::PENDING),
        check("glove.selected_1", glove::SELECTED[0]),
        check("glove.selected_2", glove::SELECTED[1]),
        check("glove.batter_help", glove::BATTER_HELP),
        check("glove.batter_dismissed", glove::BATTER_DISMISSED),
        check("glove.defender_help", glove::DEFENDER_HELP),
        check("glove.keyboard_box_1", glove::KEYBOARD[0]),
        check("glove.keyboard_box_2", glove::KEYBOARD[1]),
        check("glove.focus_moved_1", glove::FOCUS_MOVED[0]),
        check("glove.focus_moved_2", glove::FOCUS_MOVED[1]),
        check("glove.resolved_1", glove::RESOLVED[0]),
        check("glove.resolved_2", glove::RESOLVED[1]),
        check("capture.rendered", crate::capture::RENDERED),
        check("signing.secondary_offers", crate::signing::SECONDARY_OFFERS),
        check("signing.pending_demotion", crate::signing::PENDING_DEMOTION),
        check("signing.finish_buttons", crate::signing::FINISH_BUTTONS),
        check("glove.selection_none", glove::SELECTION_NONE),
        check("glove.selection_1", glove::SELECTION_OF[0]),
        check("glove.selection_2", glove::SELECTION_OF[1]),
        check("order.observer_ready", crate::order::OBSERVER_READY),
        check("game_two.ny_buy_row", crate::game_two::NY_BUY_ROW),
        check("game_two.committed", crate::game_two::COMMITTED),
        check("names.opening", crate::names::OPENING),
        check("buy_round.opening", crate::default_round::OPENING),
        check("buy_round.finished", crate::default_round::FINISHED),
        check("buy_round.history", crate::default_round::HISTORY),
        check("stadium.rendered", stadium::RENDERED),
        check("stadium.waiting", stadium::WAITING),
        check("stadium.park", stadium::PARK),
        check("stadium.first_focused", stadium::FIRST_FOCUSED),
        check("stadium.first_disclosed", stadium::FIRST_DISCLOSED),
        check("stadium.first_play_focused", stadium::FIRST_PLAY_FOCUSED),
        check("stadium.dismissed", stadium::DISMISSED),
        check("stadium.second_opened", stadium::SECOND_OPENED),
        check("stadium.hovered_1", stadium::HOVERED[0]),
        check("stadium.hovered_2", stadium::HOVERED[1]),
        check("stadium.hovered_3", stadium::HOVERED[2]),
        check("stadium.hovered_4", stadium::HOVERED[3]),
        check("stadium.hovered_5", stadium::HOVERED[4]),
        check("stadium.hovered_6", stadium::HOVERED[5]),
        check("game_one.on_deck_disabled", game_one::ON_DECK_DISABLED),
        check("game_one.on_deck_lit", game_one::ON_DECK_LIT),
        check("game_one.hand_help", game_one::HAND_HELP),
        check("game_one.hand_help_closed", game_one::HAND_HELP_CLOSED),
        check("game_one.buy_row", game_one::BUY_ROW),
        check("game_one.lower_row_help", game_one::LOWER_ROW_HELP),
        check("game_one.inspection", game_one::INSPECTION),
        check("game_one.readings", game_one::READINGS),
        check("game_one.buy_help_cleared", game_one::BUY_HELP_CLEARED),
        check("game_one.buy_help_one_row", game_one::BUY_HELP_ONE_ROW),
        check("game_one.buy_help_two_rows", game_one::BUY_HELP_TWO_ROWS),
        check("game_one.buy_help_shown", game_one::BUY_HELP_SHOWN),
        check("game_one.buy_help_escaped", game_one::BUY_HELP_ESCAPED),
        check("game_one.hand_after_escape", game_one::HAND_AFTER_ESCAPE),
        check("game_one.fresh_opening", game_one::FRESH_OPENING),
        check("game_one.save_pending", game_one::SAVE_PENDING),
        check("game_one.save_sources", game_one::SAVE_SOURCES),
        check("game_one.save_on_deck_help", game_one::SAVE_ON_DECK_HELP),
        check("game_one.save_glove_pending", game_one::SAVE_GLOVE_PENDING),
        check("game_one.save_glove_selected", game_one::SAVE_GLOVE_SELECTED),
        check("game_one.save_final", game_one::SAVE_FINAL),
        check("game_one.extra_commitment_opened", game_one::EXTRA_COMMITMENT_OPENED),
        check("game_one.extra_reveal", game_one::EXTRA_REVEAL),
        check("game_one.extra_glove_pending", game_one::EXTRA_GLOVE_PENDING),
        check("game_one.extra_glove_selected", game_one::EXTRA_GLOVE_SELECTED),
        check("game_one.extra_settled", game_one::EXTRA_SETTLED),
        check("game_one.extra_ticket_ready", game_one::EXTRA_TICKET_READY),
        check("game_one.blind_pinch_hit", game_one::BLIND_PINCH_HIT),
        check("game_one.recycle_in_progress", game_one::RECYCLE_IN_PROGRESS),
        check("game_one.recycle_settled", game_one::RECYCLE_SETTLED),
        check("game_one.pinch_hit_settled", game_one::PINCH_HIT_SETTLED),
        check("game_one.dugout_header", game_one::DUGOUT_HEADER),
        check("game_one.final_tickets", game_one::FINAL_TICKETS),
        check("game_one.help_cleared", game_one::HELP_CLEARED),
        check("game_one.private_help", game_one::PRIVATE_HELP),
        check("game_one.average_help", game_one::AVERAGE_HELP),
        check("game_one.sf_thumbnail_help", game_one::THUMBNAIL_HELP[0]),
        check("game_one.ny_thumbnail_help", game_one::THUMBNAIL_HELP[1]),
        check("game_one.earned_final_scorebook", earned::FINAL_SCOREBOOK),
        check("game_one.earned_order_buttons", earned::ORDER_BUTTONS),
        check("game_one.earned_buy_row", earned::BUY_ROW),
        check("world_series.between_sf", crate::world_series::BETWEEN_SF),
        check("world_series.between_ny", crate::world_series::BETWEEN_NY),
        check("world_series.result_page", crate::world_series::RESULT_PAGE),
        check("world_series.deciding_desk", crate::world_series::DECIDING_DESK),
        check("world_series.empty_slot", crate::world_series::EMPTY_SLOT),
        check("game_one.eligible_and_six_offers_5", earned::ELIGIBLE_AND_OFFERS[0]),
        check("game_one.eligible_and_six_offers_6", earned::ELIGIBLE_AND_OFFERS[1]),
        check("game_one.eligible_and_six_offers_11", earned::ELIGIBLE_AND_OFFERS[2]),
        check("game_one.eligible_and_six_offers_14", earned::ELIGIBLE_AND_OFFERS[3]),
        check("game_one.completed_buy_round", earned::COMPLETED_BUY_ROUND),
        check("game_one.completed_page", earned::COMPLETED_PAGE),
        check("game_one.sf_dugout_page", earned::DUGOUT_PAGES[0]),
        check("game_one.ny_dugout_page", earned::DUGOUT_PAGES[1]),
        check("pinch_hit.hand_sf", pinch_hit::HAND.parts[0]),
        check("pinch_hit.hand_ny", pinch_hit::HAND.parts[1]),
        check("pinch_hit.selected_sf", pinch_hit::SELECTED.parts[0]),
        check("pinch_hit.selected_ny", pinch_hit::SELECTED.parts[1]),
        check("pinch_hit.rail_sf", pinch_hit::RAIL.parts[0]),
        check("pinch_hit.rail_ny", pinch_hit::RAIL.parts[1]),
        check("pinch_hit.rail_idle_sf", pinch_hit::RAIL_IDLE.parts[0]),
        check("pinch_hit.rail_idle_ny", pinch_hit::RAIL_IDLE.parts[1]),
        check("pinch_hit.keyboard_focus_sf", pinch_hit::KEYBOARD_FOCUS.parts[0]),
        check("pinch_hit.keyboard_focus_ny", pinch_hit::KEYBOARD_FOCUS.parts[1]),
        check("pinch_hit.on_deck_help_sf", pinch_hit::ON_DECK_HELP.parts[0]),
        check("pinch_hit.on_deck_help_ny", pinch_hit::ON_DECK_HELP.parts[1]),
        check("runner_targets.one_clear", runner_targets::ONE_CLEAR),
        check("runner_targets.one_first", runner_targets::ONE_FIRST),
        check("runner_targets.two_clear", runner_targets::TWO_CLEAR),
        check("runner_targets.two_first", runner_targets::TWO_FIRST),
        check("runner_targets.two_second", runner_targets::TWO_SECOND),
        check("runner_targets.two_both", runner_targets::TWO_BOTH),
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
pub fn design_point(size: (u32, u32), x: f64, y: f64) -> (i64, i64) {
    let (scale, left, top) = design_fit(size);
    (round(left + x * scale), round(top + y * scale))
}

/// The match-study point that client pixel `(x, y)` shows on a client of `size`: the
/// inverse of [`design_point`], before its rounding.
pub fn design_point_inverse(size: (u32, u32), x: i64, y: i64) -> (f64, f64) {
    let (scale, left, top) = design_fit(size);
    ((x as f64 - left) / scale, (y as f64 - top) / scale)
}

/// How the 1920 × 1080 match study fits a client of `size`: its scale and the client
/// margins left and above it.
fn design_fit((width, height): (u32, u32)) -> (f64, f64, f64) {
    let (width, height) = (f64::from(width), f64::from(height));
    let scale = (width / 1920.0).min(height / 1080.0);
    (
        scale,
        (width - 1920.0 * scale) / 2.0,
        (height - 1080.0 * scale) / 2.0,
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
