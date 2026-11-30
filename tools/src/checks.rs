//! Named frame checks: predicates over a captured window that a smoke waits on and
//! `scripts/frame-check` grades by name. A check is a list of named parts that must
//! all hold, in order, so a timeout or a rejection names the first part that failed.
//!
//! Each entry records the Python check it replaces. The helpers reproduce Pillow's
//! and Python's arithmetic exactly, including `round`'s ties to even.
use image::RgbImage;
use std::collections::HashSet;

pub type Part = (&'static str, fn(&RgbImage) -> bool);

/// The gold of the game's actions and of a hovered face's outline, as the Python
/// routes read it.
pub const GOLD: [u8; 3] = [245, 199, 122];

pub struct FrameCheck {
    pub name: &'static str,
    /// The Python check this one replaces, for the migration record.
    pub python: &'static str,
    pub parts: &'static [Part],
}

pub const REGISTRY: &[FrameCheck] = &[
    FrameCheck {
        name: "order.chooser_ready",
        python: "native_purchase_order.order_ready(image, chooser=True)",
        parts: crate::order::CHOOSER_READY,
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
];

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

/// `(round(width × x), round(height × y))`: a point at fractions of a frame.
pub fn point((width, height): (u32, u32), x: f64, y: f64) -> (i64, i64) {
    (round(f64::from(width) * x), round(f64::from(height) * y))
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
    let mut colours = HashSet::new();
    for y in top..bottom {
        for x in left..right {
            colours.insert(pixel(image, (x, y)).unwrap_or([0, 0, 0]));
            if colours.len() > most {
                return true;
            }
        }
    }
    false
}
