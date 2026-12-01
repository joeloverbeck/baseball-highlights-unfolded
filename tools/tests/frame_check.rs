//! `baseball-tools frame-check` grades retained captures as `scripts/frame_check.py`
//! (ported from, deleted in #131) did: the same lines, the same exit status and the
//! same `source.txt` tracing.
//! The pictures are synthetic 1080 × 720 frames painted where `order::CHOOSER_READY`
//! reads the page.
mod common;

use common::{COMMIT, grade, traced};
use image::{Rgb, RgbImage};
use std::fs;

/// Where the two first-buyer buttons cross row 562 of a real 1080 × 720 capture.
const BUTTON_SPANS: [std::ops::Range<u32>; 2] = [720..881, 897..1059];

/// A purchase-order page as the chooser sees it at 1080 × 720: the ledger at
/// (30, 529), a many-coloured offer face over (329..351, 184..205) and both
/// first-buyer buttons gold across row 562.
fn order_page() -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, Rgb([12, 32, 36]));
    image.put_pixel(30, 529, Rgb([36, 59, 64]));
    for y in 184..205 {
        for x in 329..351 {
            image.put_pixel(x, y, Rgb([(x * 7 % 256) as u8, (y * 11 % 256) as u8, 90]));
        }
    }
    paint_buttons(&mut image, [245, 199, 122]);
    image
}

/// The same page as the observer sees it: both buttons dark.
fn observer_page() -> RgbImage {
    let mut image = order_page();
    paint_buttons(&mut image, [26, 41, 33]);
    image
}

/// Paint both first-buyer buttons `colour` across row 562.
fn paint_buttons(image: &mut RgbImage, colour: [u8; 3]) {
    for x in BUTTON_SPANS.into_iter().flatten() {
        image.put_pixel(x, 562, Rgb(colour));
    }
}

#[test]
fn a_check_that_accepts_its_frames_and_rejects_its_neighbours_holds() {
    let scratch = tempfile::tempdir().unwrap();
    let built = traced(
        Some(&format!("commit {COMMIT}")),
        &scratch.path().join("built"),
    );
    order_page().save(built.join("order.png")).unwrap();
    observer_page().save(built.join("observer.png")).unwrap();
    let base = built.display();

    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "--accept",
        &format!("{base}/order.png"),
        "--reject",
        &format!("{base}/observer.png"),
    ]);

    assert_eq!(
        stdout,
        format!(
            "ok       accept {base}/order.png\n\
             ok       reject {base}/observer.png (failed: chooser buttons)\n\
             Frame check holds for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 0);
}

#[test]
fn a_wrong_verdict_is_counted_and_fails() {
    let scratch = tempfile::tempdir().unwrap();
    let built = traced(
        Some(&format!("commit {COMMIT} with uncommitted edits")),
        &scratch.path().join("built"),
    );
    observer_page().save(built.join("observer.png")).unwrap();
    let mut blank = order_page();
    for y in 184..205 {
        for x in 329..351 {
            blank.put_pixel(x, y, Rgb([12, 32, 36]));
        }
    }
    blank.save(built.join("blank.png")).unwrap();
    let base = built.display();

    let (status, stdout, _) = grade(&["order.chooser_ready", "--accept", &format!("{base}/*.png")]);

    assert_eq!(
        stdout,
        format!(
            "WRONG    reject {base}/blank.png (failed: rendered offer)\n\
             WRONG    reject {base}/observer.png (failed: chooser buttons)\n\
             2 wrong verdicts for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 1);
}

#[test]
fn captures_are_traced_through_supplied_and_retained_executables() {
    let scratch = tempfile::tempdir().unwrap();
    let first = traced(
        Some(&format!("commit {COMMIT}")),
        &scratch.path().join("first"),
    );
    let supplied = traced(
        Some(&format!(
            "supplied executable {}",
            first.join("baseball-highlights-unfolded").display()
        )),
        &scratch.path().join("supplied"),
    );
    let retained = traced(
        Some(&format!("executable retained in {}", supplied.display())),
        &scratch.path().join("retained"),
    );
    let unknown = traced(None, &scratch.path().join("unknown"));
    let looped = traced(None, &scratch.path().join("looped"));
    fs::write(
        looped.join("source.txt"),
        format!("executable retained in {}\n", looped.display()),
    )
    .unwrap();
    for directory in [&retained, &unknown, &looped] {
        fs::create_dir(directory.join("1080x720")).unwrap();
        order_page()
            .save(directory.join("1080x720/order.png"))
            .unwrap();
    }
    let since = "fedcba9876543210fedcba9876543210fedcba98";

    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "--accept",
        &format!("{}/*/*/order.png", scratch.path().display()),
        "--since",
        since,
        "--list-skipped",
    ]);

    let root = scratch.path().display();
    assert_eq!(
        stdout,
        format!(
            "skip     {root}/looped/1080x720/order.png (built from an unknown source)\n\
             skip     {root}/retained/1080x720/order.png (built from {COMMIT})\n\
             skip     {root}/unknown/1080x720/order.png (built from an unknown source)\n\
             WRONG    no capture to accept matched {root}/*/*/order.png\n\
             1 wrong verdicts for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 1);

    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "--accept",
        &format!("{root}/retained/*/order.png"),
    ]);
    assert_eq!(
        stdout,
        format!(
            "ok       accept {root}/retained/1080x720/order.png\n\
             Frame check holds for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 0);
}

/// Old evidence without a `source.txt` can outnumber the graded captures, so by default
/// the skipped captures are counted by reason, after the verdicts. `--list-skipped`
/// names each one, as the test above does.
#[test]
fn skipped_captures_are_counted_by_reason() {
    let scratch = tempfile::tempdir().unwrap();
    let built = traced(
        Some(&format!("commit {COMMIT}")),
        &scratch.path().join("built"),
    );
    let unknown = traced(None, &scratch.path().join("unknown"));
    let untraced = traced(None, &scratch.path().join("untraced"));
    for directory in [&built, &unknown, &untraced] {
        order_page().save(directory.join("order.png")).unwrap();
    }
    let root = scratch.path().display();
    let accept = format!("{root}/*/order.png");

    let (status, stdout, _) = grade(&["order.chooser_ready", "--accept", &accept]);
    assert_eq!(
        stdout,
        format!(
            "ok       accept {root}/built/order.png\n\
             skip     2 captures built from an unknown source (--list-skipped names them)\n\
             Frame check holds for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 0);

    let since = "fedcba9876543210fedcba9876543210fedcba98";
    let (status, stdout, _) =
        grade(&["order.chooser_ready", "--accept", &accept, "--since", since]);
    assert_eq!(
        stdout,
        format!(
            "WRONG    no capture to accept matched {accept}\n\
             skip     2 captures built from an unknown source (--list-skipped names them)\n\
             skip     1 capture built before {since} (--list-skipped names them)\n\
             1 wrong verdicts for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 1);
}

/// A retained capture saved under a target's name can show the wrong frame: the stale
/// frame an old check let through (#157). Its `<capture>.stale` sidecar holds the
/// reason; such a capture is skipped and counted, and `--list-skipped` gives the
/// reason.
#[test]
fn captures_marked_stale_are_skipped_with_their_reason() {
    let scratch = tempfile::tempdir().unwrap();
    let built = traced(
        Some(&format!("commit {COMMIT}")),
        &scratch.path().join("built"),
    );
    order_page().save(built.join("order.png")).unwrap();
    observer_page().save(built.join("stale.png")).unwrap();
    fs::write(
        built.join("stale.png.stale"),
        "the observer's page, saved as the chooser's\n",
    )
    .unwrap();
    let base = built.display();
    let accept = format!("{base}/*.png");

    let (status, stdout, _) = grade(&["order.chooser_ready", "--accept", &accept]);
    assert_eq!(
        stdout,
        format!(
            "ok       accept {base}/order.png\n\
             skip     1 capture marked stale (--list-skipped names them)\n\
             Frame check holds for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 0);

    let (status, stdout, _) =
        grade(&["order.chooser_ready", "--accept", &accept, "--list-skipped"]);
    assert_eq!(
        stdout,
        format!(
            "ok       accept {base}/order.png\n\
             skip     {base}/stale.png (marked stale: the observer's page, saved as the chooser's)\n\
             Frame check holds for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 0);
}

#[test]
fn grading_needs_a_glob_and_a_known_check() {
    let (status, _, stderr) = grade(&["order.chooser_ready"]);
    assert_eq!(status, 2);
    assert!(
        stderr.contains("give at least one --accept or --reject glob"),
        "{stderr}"
    );

    // Python's grader fails to import an unknown check and exits 1, not argparse's 2.
    let (status, stdout, stderr) = grade(&["native_purchase_order.order_ready", "--accept", "x"]);
    assert_eq!(status, 1);
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.contains("Unknown frame check native_purchase_order.order_ready")
            && stderr.contains("order.chooser_ready"),
        "{stderr}"
    );
}

/// A glob that matches both sets, as `*-dugout*.png` matches `sf-dugout.png` and its
/// `sf-dugout-before.png`, would print a WRONG verdict for a check that holds
/// (#143 retro).
#[test]
fn a_capture_matched_as_both_accept_and_reject_is_refused_before_grading() {
    let scratch = tempfile::tempdir().unwrap();
    let built = traced(
        Some(&format!("commit {COMMIT}")),
        &scratch.path().join("built"),
    );
    order_page().save(built.join("order.png")).unwrap();
    order_page().save(built.join("order-before.png")).unwrap();
    let base = built.display();

    let (status, stdout, stderr) = grade(&[
        "order.chooser_ready",
        "--accept",
        &format!("{base}/order*.png"),
        "--reject",
        &format!("{base}/order-before.png"),
    ]);

    assert_eq!(status, 2);
    assert_eq!(stdout, "");
    assert!(
        stderr.starts_with(&format!(
            "error: {base}/order-before.png matches both an --accept and a --reject glob"
        )),
        "{stderr}"
    );
}
