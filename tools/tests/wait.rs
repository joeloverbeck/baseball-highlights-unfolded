//! Waiting for an expected frame, with frames supplied by the test instead of X11.
use baseball_tools::{
    checks::{GOLD, Part},
    wait::{
        before_path, capture_settled_within, capture_until, capture_when, found_after, wait_checked,
    },
};
use image::{Rgb, RgbImage};
use std::{cell::Cell, time::Duration};

const PARTS: &[Part] = &[
    ("painted", |image| image.get_pixel(0, 0).0 != [0, 0, 0]),
    ("gold", |image| image.get_pixel(1, 0).0 == GOLD),
];

fn frame(first: [u8; 3], second: [u8; 3]) -> RgbImage {
    let mut image = RgbImage::new(2, 1);
    image.put_pixel(0, 0, Rgb(first));
    image.put_pixel(1, 0, Rgb(second));
    image
}

#[test]
fn a_frame_whose_checks_held_before_the_input_is_refused_at_once() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("after-click.png");
    let grabs = Cell::new(0);

    let error = capture_when(
        &path,
        PARTS,
        Some(&frame([9, 9, 9], GOLD)),
        false,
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
fn a_frame_that_shows_the_input_passes_when_the_frame_before_it_failed() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("sf-dugout.png");
    // Still the frame before the input, then the input's result.
    let frames = [frame([9, 9, 9], [26, 41, 33]), frame([9, 9, 9], GOLD)];
    let grabs = Cell::new(0);

    let found = capture_when(
        &path,
        PARTS,
        Some(&frames[0]),
        false,
        Duration::from_secs(5),
        || {
            grabs.set(grabs.get() + 1);
            Ok(frames[(grabs.get() - 1).min(1)].clone())
        },
    )
    .unwrap();

    assert_eq!(found, frames[1]);
    assert_eq!(grabs.get(), 2);
}

/// A local pixel wait: the point of gold it looks for, as an action's position.
fn gold_at(image: &RgbImage) -> Option<(u32, u32)> {
    (image.get_pixel(1, 0).0 == GOLD).then_some((1, 0))
}

#[test]
fn a_probe_that_finds_its_reading_before_the_input_is_refused_at_once() {
    let grabs = Cell::new(0);

    let error = found_after(
        "sf autograph Sign action",
        &frame([9, 9, 9], GOLD),
        Duration::from_secs(5),
        || {
            grabs.set(grabs.get() + 1);
            Ok(frame([9, 9, 9], GOLD))
        },
        gold_at,
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "Found sf autograph Sign action before the input, so it cannot show it"
    );
    assert_eq!(grabs.get(), 0);
}

#[test]
fn a_probe_returns_its_reading_once_the_input_shows_it() {
    let frames = [frame([9, 9, 9], [26, 41, 33]), frame([9, 9, 9], GOLD)];
    let grabs = Cell::new(0);

    let found = found_after(
        "sf autograph Sign action",
        &frames[0],
        Duration::from_secs(5),
        || {
            grabs.set(grabs.get() + 1);
            Ok(frames[(grabs.get() - 1).min(1)].clone())
        },
        gold_at,
    )
    .unwrap();

    assert_eq!(found, (1, 0));
    assert_eq!(grabs.get(), 2);
}

#[test]
fn the_frame_before_an_input_is_kept_beside_its_capture() {
    assert_eq!(
        before_path(std::path::Path::new("/evidence/1080x720-sf-sf-dugout.png")),
        std::path::Path::new("/evidence/1080x720-sf-sf-dugout-before.png")
    );
}

#[test]
fn a_timeout_names_the_first_check_the_last_frame_failed_and_keeps_it() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("order.png");

    let error = capture_when(
        &path,
        PARTS,
        Some(&frame([0, 0, 0], GOLD)),
        false,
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

    let found = capture_when(&path, PARTS, None, false, Duration::from_secs(5), || {
        grabs.set(grabs.get() + 1);
        Ok(frames[(grabs.get() - 1).min(1)].clone())
    })
    .unwrap();

    assert_eq!(found, frames[1]);
    assert_eq!(grabs.get(), 2);
    assert_eq!(image::open(&path).unwrap().to_rgb8(), frames[1]);
}

#[test]
fn a_checked_wait_keeps_its_description_and_names_the_part_that_last_failed() {
    let probes = Cell::new(0);

    let error = wait_checked(
        "the help beside offer 1",
        Duration::from_millis(400),
        || {
            probes.set(probes.get() + 1);
            Ok(Err::<(), _>(if probes.get() == 1 {
                "hover outline"
            } else {
                "help"
            }))
        },
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "Timed out waiting for the help beside offer 1 (last frame failed: help)"
    );
    assert!(probes.get() > 1);
}

#[test]
fn a_checked_wait_returns_what_its_probe_found() {
    let probes = Cell::new(0);

    let found = wait_checked("the help beside offer 2", Duration::from_secs(5), || {
        probes.set(probes.get() + 1);
        Ok(if probes.get() < 3 {
            Err("help")
        } else {
            Ok((480, 338))
        })
    })
    .unwrap();

    assert_eq!(found, (480, 338));
    assert_eq!(probes.get(), 3);
}

#[test]
fn a_settled_capture_needs_two_identical_grabs_that_pass_and_keeps_the_last() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("step-0.png");
    // Drawn but still changing, then unpainted twice, then drawn twice.
    let frames = [
        frame([9, 9, 9], GOLD),
        frame([0, 0, 0], GOLD),
        frame([0, 0, 0], GOLD),
        frame([7, 7, 7], GOLD),
        frame([7, 7, 7], GOLD),
    ];
    let grabs = Cell::new(0);

    let found = capture_when(&path, PARTS, None, true, Duration::from_secs(5), || {
        grabs.set(grabs.get() + 1);
        Ok(frames[grabs.get() - 1].clone())
    })
    .unwrap();

    assert_eq!(found, frames[4]);
    assert_eq!(grabs.get(), 5);
    assert_eq!(image::open(&path).unwrap().to_rgb8(), frames[4]);
}

#[test]
fn a_frame_that_keeps_changing_times_out_as_not_settled() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("step-1.png");
    let grabs = Cell::new(0u8);

    let error = capture_when(&path, PARTS, None, true, Duration::from_millis(400), || {
        grabs.set(grabs.get().wrapping_add(1));
        Ok(frame([grabs.get(), 1, 1], GOLD))
    })
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "Timed out waiting for the expected frame. See {} (last frame failed: settled)",
            path.display()
        )
    );
    assert_eq!(
        image::open(&path).unwrap().to_rgb8(),
        frame([grabs.get(), 1, 1], GOLD)
    );
}

#[test]
fn a_check_measured_from_an_earlier_frame_names_its_failure_and_keeps_the_last_frame() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("sf-recovered-scorecard.png");
    // The colour to find stands for a point measured on an earlier frame.
    let wanted = GOLD;
    let check = |image: &RgbImage| (image.get_pixel(1, 0).0 != wanted).then_some("action");

    let error = capture_until(
        &path,
        None,
        false,
        Duration::from_millis(400),
        || Ok(frame([9, 9, 9], [26, 41, 33])),
        check,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "Timed out waiting for the expected frame. See {} (last frame failed: action)",
            path.display()
        )
    );
    assert_eq!(
        image::open(&path).unwrap().to_rgb8(),
        frame([9, 9, 9], [26, 41, 33])
    );

    let found = capture_until(
        &path,
        None,
        false,
        Duration::from_secs(5),
        || Ok(frame([9, 9, 9], GOLD)),
        check,
    )
    .unwrap();
    assert_eq!(found, frame([9, 9, 9], GOLD));
}

#[test]
fn a_settled_region_capture_refuses_before_when_parts_already_hold() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("buy-help-hovered.png");
    let grabs = Cell::new(0);

    let error = capture_settled_within(
        &path,
        (1, 0, 2, 1),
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
fn a_settled_region_capture_waits_for_two_matching_region_grabs_and_ignores_outside_pixels() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("buy-help-slot-1.png");
    // Before fails `gold`. First grab changes region to GOLD (not yet settled);
    // second keeps region GOLD even though pixel 0 outside the region changed.
    let before = frame([9, 9, 9], [26, 41, 33]);
    let frames = [frame([1, 1, 1], GOLD), frame([2, 2, 2], GOLD)];
    let grabs = Cell::new(0);

    let found = capture_settled_within(
        &path,
        (1, 0, 2, 1),
        PARTS,
        Some(&before),
        Duration::from_secs(5),
        || {
            grabs.set(grabs.get() + 1);
            Ok(frames[(grabs.get() - 1).min(1)].clone())
        },
    )
    .unwrap();

    assert_eq!(found, frames[1]);
    assert_eq!(grabs.get(), 2);
    assert_eq!(image::open(&path).unwrap().to_rgb8(), frames[1]);
}

#[test]
fn a_settled_region_capture_times_out_as_not_settled_when_region_keeps_changing() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("buy-help-changing.png");
    let grabs = Cell::new(0u8);

    let error = capture_settled_within(
        &path,
        (0, 0, 1, 1),
        PARTS,
        None,
        Duration::from_millis(400),
        || {
            grabs.set(grabs.get().wrapping_add(1));
            Ok(frame([grabs.get(), 1, 1], GOLD))
        },
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "Timed out waiting for the expected frame. See {} (last frame failed: settled)",
            path.display()
        )
    );
    assert_eq!(
        image::open(&path).unwrap().to_rgb8(),
        frame([grabs.get(), 1, 1], GOLD)
    );
}
