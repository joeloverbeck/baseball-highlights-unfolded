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

pub const REGISTRY: &[FrameCheck] = {
    use crate::{glove, stadium};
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

/// Pillow's `image.crop(box).resize(size)` with its default bicubic filter, in
/// Pillow's own arithmetic (`Resample.c`): weights normalised in `f64`, rounded to
/// 22-bit fixed point, a horizontal pass and then a vertical pass, each clipped to
/// eight bits. The box must lie within the image.
pub fn crop_resize(
    image: &RgbImage,
    (left, top, right, bottom): (u32, u32, u32, u32),
    (width, height): (u32, u32),
) -> RgbImage {
    let (columns, horizontal) = coefficients(right - left, width);
    let (rows, vertical) = coefficients(bottom - top, height);
    // Only the source rows the vertical pass reads are resampled horizontally.
    let first = rows[0].0;
    let last = rows.last().map_or(first, |&(start, count)| start + count);
    let mut wide = vec![[0u8; 3]; (width * (last - first)) as usize];
    for y in first..last {
        for (x, (&(start, count), weights)) in columns.iter().zip(&horizontal).enumerate() {
            let samples = (0..count).map(|i| image.get_pixel(left + start + i, top + y).0);
            wide[((y - first) * width) as usize + x] = convolve(samples, weights);
        }
    }
    RgbImage::from_fn(width, height, |x, y| {
        let (start, count) = rows[y as usize];
        let samples =
            (start - first..start - first + count).map(|row| wide[(row * width + x) as usize]);
        image::Rgb(convolve(samples, &vertical[y as usize]))
    })
}

const PRECISION_BITS: u32 = 32 - 8 - 2;

/// For each output pixel along one axis, the first source pixel, how many it reads
/// and their fixed-point weights: Pillow's `precompute_coeffs` and
/// `normalize_coeffs_8bpc` for the bicubic filter (`a = -0.5`, support 2).
fn coefficients(source: u32, output: u32) -> (Vec<(u32, u32)>, Vec<Vec<i64>>) {
    fn bicubic(x: f64) -> f64 {
        let (a, x) = (-0.5, x.abs());
        if x < 1.0 {
            ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
        } else if x < 2.0 {
            (((x - 5.0) * x + 8.0) * x - 4.0) * a
        } else {
            0.0
        }
    }
    let scale = f64::from(source) / f64::from(output);
    let filterscale = scale.max(1.0);
    let support = 2.0 * filterscale;
    // Pillow multiplies by the reciprocal, which can round differently from dividing.
    let reciprocal = 1.0 / filterscale;
    let mut bounds = Vec::new();
    let mut weights = Vec::new();
    for out in 0..output {
        let center = (f64::from(out) + 0.5) * scale;
        // C's `(int)` truncates toward zero.
        let start = ((center - support + 0.5) as i64).max(0);
        let end = ((center + support + 0.5) as i64).min(i64::from(source));
        let raw: Vec<f64> = (start..end)
            .map(|x| bicubic((x as f64 - center + 0.5) * reciprocal))
            .collect();
        let total: f64 = raw.iter().sum();
        let fixed = raw
            .iter()
            .map(|&w| {
                let w = if total == 0.0 { w } else { w / total };
                let scaled = w * f64::from(1u32 << PRECISION_BITS);
                (if w < 0.0 { scaled - 0.5 } else { scaled + 0.5 }) as i64
            })
            .collect();
        bounds.push((start as u32, (end - start).max(0) as u32));
        weights.push(fixed);
    }
    (bounds, weights)
}

fn convolve(samples: impl Iterator<Item = [u8; 3]>, weights: &[i64]) -> [u8; 3] {
    let mut sums = [1i64 << (PRECISION_BITS - 1); 3];
    for (sample, weight) in samples.zip(weights) {
        for (sum, channel) in sums.iter_mut().zip(sample) {
            *sum += i64::from(channel) * weight;
        }
    }
    sums.map(|sum| (sum >> PRECISION_BITS).clamp(0, 255) as u8)
}
