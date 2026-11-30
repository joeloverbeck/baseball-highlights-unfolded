//! The readings of `scripts/native_signing.py` that the default Buy Round route
//! (`native_buy_round.py`) imports: the replenished market, Send to Minors beneath a
//! demotion face and the Finish buying row. The colours and bands are that route's;
//! nothing comes from the game's layout.
//!
//! Each item is the same text as on the `--signing` port's branch (#121), so the two
//! ports share one copy once both land.
use crate::{
    checks::{Part, round},
    market::{FRAME, FaceBox, card_boxes, row_runs},
};
use image::RgbImage;

/// The paper of the Finish buying and Round history buttons.
pub const FINISH: [u8; 3] = [235, 214, 176];

/// `min(width / 1080, height / 720)`: the route's scale for a client size.
fn scale_of((width, height): (u32, u32)) -> f64 {
    f64::min(f64::from(width) / 1080.0, f64::from(height) / 720.0)
}

/// Python's `secondary_offer_faces`: the six replenished faces of the market below
/// the demotion row, from the first and last rows between 53 % and 83 % of the
/// height with exactly six frame runs of at least a nineteenth of the width, which
/// must stand more than an eighth of the height apart.
pub fn secondary_offer_faces(image: &RgbImage) -> Option<Vec<FaceBox>> {
    let (width, height) = image.dimensions();
    let rows = round(f64::from(height) * 0.53)..round(f64::from(height) * 0.83);
    let borders: Vec<_> = rows
        .map(|y| (y, row_runs(image, y, FRAME, i64::from(width) / 19, None)))
        .filter(|(_, runs)| runs.len() == 6)
        .collect();
    if borders.len() < 2 {
        return None;
    }
    let ((top, runs), (bottom, _)) = (borders.first()?, borders.last()?);
    if ((bottom - top) as f64) <= f64::from(height) / 8.0 {
        return None;
    }
    Some(
        runs.iter()
            .map(|&(left, right)| FaceBox {
                left,
                top: *top,
                right,
                bottom: *bottom,
            })
            .collect(),
    )
}

/// Python's `secondary_offers`: the replenished market is visible.
pub fn secondary_offers(image: &RgbImage) -> bool {
    secondary_offer_faces(image).is_some()
}

/// Python's `demotion_action`: where to press the first run of `colour`, at least
/// half the face wide and within its columns, 12 to 51 pixels below it at 1080 × 720.
pub fn demotion_action(
    image: &RgbImage,
    face: FaceBox,
    scale: f64,
    colour: [u8; 3],
) -> Option<(i64, i64)> {
    let minimum = (face.right - face.left) / 2;
    (face.bottom + round(12.0 * scale)..face.bottom + round(51.0 * scale)).find_map(|y| {
        let &(start, end) =
            row_runs(image, y, colour, minimum, Some((face.left, face.right))).first()?;
        Some(((start + end) / 2, y + round(8.0 * scale)))
    })
}

/// Python's `finish_buttons`: where to press each button on the Finish buying row,
/// Finish buying first and Round history second.
pub fn finish_buttons(image: &RgbImage, scale: f64) -> Vec<(i64, i64)> {
    row_runs(
        image,
        round(76.0 * scale),
        FINISH,
        round(40.0 * scale),
        None,
    )
    .into_iter()
    .map(|(left, right)| ((left + right) / 2, round(88.0 * scale)))
    .collect()
}

/// `review_window`'s `pending_faces` and `review_recovery_and_pass`'s ready check:
/// the replenished market and the six demotion faces above it.
pub const PENDING_DEMOTION: &[Part] = &[
    ("secondary offers", secondary_offers),
    ("six framed faces", |image| card_boxes(image).is_some()),
];

/// The demotion board's two buttons, Finish buying and Round history.
pub const FINISH_BUTTONS: &[Part] = &[("two finish buttons", |image| {
    finish_buttons(image, scale_of(image.dimensions())).len() == 2
})];
