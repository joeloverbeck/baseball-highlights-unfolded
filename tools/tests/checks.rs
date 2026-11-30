//! The pixel arithmetic the frame checks share reproduces Pillow's. The expected
//! pixels below are Pillow 12.1.1's own output for the same synthetic images,
//! `image.crop(box).resize(size)` with its default bicubic filter.
use baseball_tools::{checks::same_within, pillow::crop_resize};
use image::{Rgb, RgbImage};

fn pixels(image: &RgbImage) -> Vec<[u8; 3]> {
    image.pixels().map(|pixel| pixel.0).collect()
}

#[test]
fn a_cropped_downscale_matches_pillows_bicubic_resize() {
    let image = RgbImage::from_fn(70, 37, |x, y| {
        Rgb([
            ((x * 37 + y * 11) % 256) as u8,
            ((x * x + 3 * y) % 256) as u8,
            (((x ^ y) * 5) % 256) as u8,
        ])
    });
    let expected = [
        [135, 62, 31],
        [128, 144, 61],
        [126, 132, 106],
        [127, 131, 132],
        [127, 116, 177],
        [129, 143, 210],
        [125, 120, 135],
        [127, 123, 105],
        [128, 84, 51],
        [120, 83, 42],
        [127, 146, 44],
        [127, 120, 128],
        [128, 132, 107],
        [129, 134, 201],
        [127, 106, 188],
        [128, 123, 83],
        [126, 140, 93],
        [135, 103, 127],
        [126, 105, 102],
        [126, 144, 103],
        [129, 128, 38],
        [128, 122, 70],
        [128, 136, 142],
        [128, 116, 69],
        [125, 129, 120],
        [129, 131, 176],
        [125, 124, 201],
        [133, 126, 121],
        [129, 138, 95],
        [127, 124, 39],
        [128, 127, 27],
        [128, 118, 60],
        [125, 141, 115],
        [128, 126, 158],
        [129, 132, 208],
        [122, 144, 190],
        [128, 144, 152],
        [127, 130, 148],
        [129, 127, 76],
        [126, 126, 23],
        [125, 127, 25],
        [128, 145, 69],
        [131, 135, 170],
        [128, 128, 163],
        [131, 159, 182],
    ];
    let resized = crop_resize(&image, (3, 2, 67, 35), (9, 5));
    assert_eq!(resized.dimensions(), (9, 5));
    assert_eq!(pixels(&resized), expected);
}

#[test]
fn hard_edges_round_as_pillow_rounds_them() {
    let image = RgbImage::from_fn(50, 30, |x, y| {
        let value = if (x / 3 + y / 4) % 2 == 1 { 255 } else { 0 };
        Rgb([value, 255 - value, ((x * 9) % 256) as u8])
    });
    let row_a = [
        [127, 128, 37],
        [127, 128, 96],
        [128, 127, 161],
        [128, 127, 211],
        [128, 127, 60],
        [127, 128, 85],
        [128, 127, 148],
    ];
    let row_b = [
        [128, 127, 37],
        [128, 127, 96],
        [127, 128, 161],
        [127, 128, 211],
        [127, 128, 60],
        [128, 127, 85],
        [127, 128, 148],
    ];
    let mut last = row_a;
    last[6] = [129, 126, 148];
    let expected: Vec<[u8; 3]> = [row_a, row_a, row_b, last].concat();
    assert_eq!(
        pixels(&crop_resize(&image, (1, 1, 49, 29), (7, 4))),
        expected
    );
}

/// Python's `not ImageChops.difference(a.crop(box), b.crop(box)).getbbox()`: any
/// difference in any channel inside the box, however small, is a difference, and
/// the box's right and bottom edges are outside it, as in Pillow's `crop`.
#[test]
fn same_within_holds_only_for_exactly_equal_pixels_inside_the_box() {
    let opening = RgbImage::from_fn(40, 30, |x, y| Rgb([x as u8 * 6, y as u8 * 8, 90]));
    let bounds = (5, 4, 25, 20);
    assert!(same_within(&opening, &opening.clone(), bounds));

    for channel in 0..3 {
        let mut nudged = opening.clone();
        nudged.get_pixel_mut(24, 19).0[channel] += 1;
        assert!(
            !same_within(&opening, &nudged, bounds),
            "a one-step change in channel {channel} at the box's last pixel"
        );
    }

    let mut outside = opening.clone();
    for (x, y) in [(25, 10), (10, 20), (4, 10), (10, 3)] {
        outside.put_pixel(x, y, Rgb([255, 255, 255]));
    }
    assert!(same_within(&opening, &outside, bounds));
}
