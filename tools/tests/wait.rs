//! Waiting for an expected frame, with frames supplied by the test instead of X11.
use baseball_tools::{checks::Part, wait::capture_when};
use image::{Rgb, RgbImage};
use std::{cell::Cell, time::Duration};

const PARTS: &[Part] = &[
    ("painted", |image| image.get_pixel(0, 0).0 != [0, 0, 0]),
    ("gold", |image| image.get_pixel(1, 0).0 == [245, 199, 122]),
];

fn frame(first: [u8; 3], second: [u8; 3]) -> RgbImage {
    let mut image = RgbImage::new(2, 1);
    image.put_pixel(0, 0, Rgb(first));
    image.put_pixel(1, 0, Rgb(second));
    image
}

const GOLD: [u8; 3] = [245, 199, 122];

#[test]
fn a_frame_whose_checks_held_before_the_input_is_refused_at_once() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("after-click.png");
    let grabs = Cell::new(0);

    let error = capture_when(
        &path,
        PARTS,
        Some(&frame([9, 9, 9], GOLD)),
        Duration::from_secs(5),
        || {
            grabs.set(grabs.get() + 1);
            Ok(frame([9, 9, 9], GOLD))
        },
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "The checks for {} already held before the input, so they cannot show it",
            path.display()
        )
    );
    assert_eq!(grabs.get(), 0);
    assert!(!path.exists());
}

#[test]
fn a_timeout_names_the_first_check_the_last_frame_failed_and_keeps_it() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("order.png");

    let error = capture_when(
        &path,
        PARTS,
        Some(&frame([0, 0, 0], GOLD)),
        Duration::from_millis(400),
        || Ok(frame([9, 9, 9], [26, 41, 33])),
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "Timed out waiting for the expected frame. See {} (last frame failed: gold)",
            path.display()
        )
    );
    assert_eq!(
        image::open(&path).unwrap().to_rgb8(),
        frame([9, 9, 9], [26, 41, 33])
    );
}

#[test]
fn the_first_frame_that_passes_every_check_is_kept() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("passive-1.png");
    let frames = [frame([0, 0, 0], GOLD), frame([7, 7, 7], GOLD)];
    let grabs = Cell::new(0);

    let found = capture_when(&path, PARTS, None, Duration::from_secs(5), || {
        grabs.set(grabs.get() + 1);
        Ok(frames[(grabs.get() - 1).min(1)].clone())
    })
    .unwrap();

    assert_eq!(found, frames[1]);
    assert_eq!(grabs.get(), 2);
    assert_eq!(image::open(&path).unwrap().to_rgb8(), frames[1]);
}
