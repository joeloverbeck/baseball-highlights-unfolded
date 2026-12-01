//! Pillow's image arithmetic, reproduced exactly so a Rust check reads the same
//! values from a capture as the Python check it replaces: `crop`, `resize` with the
//! bilinear and bicubic filters (`Resample.c`), and Python's own float `sum`, which
//! `ImageStat` readings go through.
use image::RgbImage;
use std::collections::HashSet;

/// Pillow's `getpixel`: a negative coordinate counts from the far edge, and a point
/// off the frame fails, as its `IndexError` did.
pub fn getpixel(image: &RgbImage, (x, y): (i64, i64)) -> anyhow::Result<[u8; 3]> {
    let (width, height) = image.dimensions();
    let wrap = |value: i64, extent: u32| value + if value < 0 { i64::from(extent) } else { 0 };
    crate::checks::pixel(image, (wrap(x, width), wrap(y, height)))
        .ok_or_else(|| anyhow::anyhow!("image index out of range"))
}

/// Whether the pixel at `point` is `colour`, failing off the frame as [`getpixel`]
/// does. A frame predicate, which has no error to give, never matches there.
pub fn shows(image: &RgbImage, point: (i64, i64), colour: [u8; 3]) -> anyhow::Result<bool> {
    Ok(getpixel(image, point)? == colour)
}

/// Pillow's `image.crop(box).getcolors(most)`: the colours in `box`, black where it
/// leaves the frame, or nothing when there are more than `most` of them.
pub fn getcolors(
    image: &RgbImage,
    (left, top, right, bottom): (i64, i64, i64, i64),
    most: usize,
) -> Option<HashSet<[u8; 3]>> {
    let mut colours = HashSet::new();
    for y in top..bottom {
        for x in left..right {
            colours.insert(crate::checks::pixel(image, (x, y)).unwrap_or([0, 0, 0]));
            if colours.len() > most {
                return None;
            }
        }
    }
    Some(colours)
}

/// Pillow's `image.crop(box)`, black outside the frame.
pub fn crop(image: &RgbImage, (left, top, right, bottom): (i64, i64, i64, i64)) -> RgbImage {
    let width = u32::try_from(right - left).unwrap_or(0);
    let height = u32::try_from(bottom - top).unwrap_or(0);
    RgbImage::from_fn(width, height, |x, y| {
        image::Rgb(
            crate::checks::pixel(image, (left + i64::from(x), top + i64::from(y)))
                .unwrap_or([0, 0, 0]),
        )
    })
}

/// Pillow's `image.crop(box).resize(size)` with its default bicubic filter. The
/// box must lie within the image.
pub fn crop_resize(image: &RgbImage, region: (u32, u32, u32, u32), size: (u32, u32)) -> RgbImage {
    resample(image, region, size, Filter::Bicubic)
}

/// Pillow's `image.crop(box).resize(size, Image.Resampling.BILINEAR)`, the box
/// padded with black where it leaves the frame.
pub fn resize_bilinear(
    image: &RgbImage,
    region: (i64, i64, i64, i64),
    size: (u32, u32),
) -> RgbImage {
    let cropped = crop(image, region);
    let whole = (0, 0, cropped.width(), cropped.height());
    resample(&cropped, whole, size, Filter::Bilinear)
}

/// `sum(ImageStat.Stat(ImageChops.difference(a, b)).mean) / 3`: the mean absolute
/// difference of two images of one size, averaged over the three bands.
pub fn mean_difference(a: &RgbImage, b: &RgbImage) -> f64 {
    let mut sums = [0u64; 3];
    for (a, b) in a.pixels().zip(b.pixels()) {
        for band in 0..3 {
            sums[band] += u64::from(a.0[band].abs_diff(b.0[band]));
        }
    }
    let count = f64::from(a.width() * a.height());
    python_sum(&sums.map(|sum| sum as f64 / count)) / 3.0
}

/// Python's `sum` of floats, which compensates its rounding (Neumaier) since 3.12.
pub fn python_sum(values: &[f64]) -> f64 {
    let (mut total, mut compensation) = (0.0_f64, 0.0_f64);
    for &value in values {
        let next = total + value;
        compensation += if total.abs() >= value.abs() {
            (total - next) + value
        } else {
            (value - next) + total
        };
        total = next;
    }
    if compensation != 0.0 && compensation.is_finite() {
        total += compensation;
    }
    total
}

#[derive(Clone, Copy)]
enum Filter {
    Bilinear,
    Bicubic,
}

impl Filter {
    fn support(self) -> f64 {
        match self {
            Self::Bilinear => 1.0,
            Self::Bicubic => 2.0,
        }
    }

    fn weight(self, x: f64) -> f64 {
        let x = x.abs();
        match self {
            Self::Bilinear if x < 1.0 => 1.0 - x,
            Self::Bilinear => 0.0,
            Self::Bicubic => {
                let a = -0.5;
                if x < 1.0 {
                    ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
                } else if x < 2.0 {
                    (((x - 5.0) * x + 8.0) * x - 4.0) * a
                } else {
                    0.0
                }
            }
        }
    }
}

/// Pillow's `ImagingResample` of the box within `image` to `size`, in its own
/// arithmetic: weights normalised in `f64`, rounded to 22-bit fixed point, a
/// horizontal pass and then a vertical pass, each clipped to eight bits.
fn resample(
    image: &RgbImage,
    (left, top, right, bottom): (u32, u32, u32, u32),
    (width, height): (u32, u32),
    filter: Filter,
) -> RgbImage {
    let (columns, horizontal) = coefficients(right - left, width, filter);
    let (rows, vertical) = coefficients(bottom - top, height, filter);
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
/// `normalize_coeffs_8bpc`.
fn coefficients(source: u32, output: u32, filter: Filter) -> (Vec<(u32, u32)>, Vec<Vec<i64>>) {
    let scale = f64::from(source) / f64::from(output);
    let filterscale = scale.max(1.0);
    let support = filter.support() * filterscale;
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
            .map(|x| filter.weight((x as f64 - center + 0.5) * reciprocal))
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

/// One output pixel: Pillow's rounding offset, the weighted samples, then `clip8`.
fn convolve(samples: impl Iterator<Item = [u8; 3]>, weights: &[i64]) -> [u8; 3] {
    let mut sums = [1i64 << (PRECISION_BITS - 1); 3];
    for (sample, weight) in samples.zip(weights) {
        for (sum, channel) in sums.iter_mut().zip(sample) {
            *sum += i64::from(channel) * weight;
        }
    }
    sums.map(|sum| (sum >> PRECISION_BITS).clamp(0, 255) as u8)
}
