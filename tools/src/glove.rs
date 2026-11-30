//! The readings of `scripts/native_glove.py` that the game-two route
//! (`native_game_two.py`) imports: the two Glove outcome cards, their selection, the
//! Use Glove action and the runner on first. Its points are the selected
//! 1920 × 1080 match study's, as `design_point` scales them.
//!
//! Each item is the same text as on the `scripts/native-glove` port's branch (#123),
//! made public, so the two ports share one copy once both land.
use crate::checks::{GOLD, design_point, pixel};
use image::RgbImage;

const PAPER: [u8; 3] = [235, 214, 176];
const PANEL: [u8; 3] = [32, 56, 62];
/// Base centres at Home in the match study, as `native_stadium.BASE_POINTS`.
const BASE_POINTS: [(f64, f64); 4] = [
    (651.0, 550.0),
    (556.0, 482.0),
    (461.0, 550.0),
    (556.0, 629.0),
];

/// The pixel at match-study point `(x, y)`.
fn at(image: &RgbImage, x: f64, y: f64) -> Option<[u8; 3]> {
    pixel(image, design_point(image.dimensions(), x, y))
}

/// Any of the five pixels from two above to two below match-study `(x, y)` is one
/// of `colours`.
fn border_at(image: &RgbImage, x: f64, y: f64, colours: &[[u8; 3]]) -> bool {
    let (x, y) = design_point(image.dimensions(), x, y);
    (-2..=2).any(|offset| pixel(image, (x, y + offset)).is_some_and(|p| colours.contains(&p)))
}

pub fn no_choices(image: &RgbImage) -> bool {
    [1140.0, 1532.0]
        .into_iter()
        .all(|x| at(image, x, 366.0) != Some(PAPER))
}

/// Both outcome cards on paper, box `selected` (or neither, 0) stroked and its
/// action gold, the other's action the panel's.
pub fn selection_is(image: &RgbImage, selected: u8) -> bool {
    [(1, 0.0), (2, 392.0)].into_iter().all(|(card, delta)| {
        let chosen = selected == card;
        at(image, 1140.0 + delta, 357.0) == Some(PAPER)
            && border_at(
                image,
                1310.0 + delta,
                348.0,
                &[if chosen { GOLD } else { PAPER }],
            )
            && at(image, 1140.0 + delta, 648.0) == Some(if chosen { GOLD } else { PANEL })
    })
}

/// A blue pawn on `base`: at least 20 of the 11 × 11 pixels around the base,
/// raised 2.2 study pixels, are clearly blue.
pub fn pawn_at(image: &RgbImage, base: usize) -> bool {
    let (x, y) = BASE_POINTS[base - 1];
    let (x, y) = design_point(image.dimensions(), x, y - 2.2);
    let blue = (y - 5..y + 6)
        .flat_map(|row| (x - 5..x + 6).map(move |column| (column, row)))
        .filter(|&point| {
            let [red, green, blue] = pixel(image, point).unwrap_or([0, 0, 0]).map(i32::from);
            blue > green + 35 && green > red + 35
        })
        .count();
    blue >= 20
}

/// Box `target`'s outcome card, or its Use Glove action with `commit`.
pub fn choice_point(size: (u32, u32), target: u8, commit: bool) -> (i64, i64) {
    let x = 1310.0 + f64::from(target - 1) * 392.0;
    design_point(size, x, if commit { 632.0 } else { 470.0 })
}
