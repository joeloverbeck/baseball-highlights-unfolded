//! `baseball-tools frame-check` grades retained captures as `scripts/frame_check.py`
//! does: the same lines, the same exit status and the same `source.txt` tracing.
//! The pictures are synthetic 1080 × 720 frames painted at the points Python's
//! `native_purchase_order.order_ready(image, chooser=True)` samples.
use image::{Rgb, RgbImage};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// A purchase-order page as the chooser sees it at 1080 × 720: the ledger at
/// (30, 529), a many-coloured offer face over (329..351, 184..205) and both
/// first-buyer buttons gold at (821, 562) and (994, 562).
fn order_page() -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, Rgb([12, 32, 36]));
    image.put_pixel(30, 529, Rgb([36, 59, 64]));
    for y in 184..205 {
        for x in 329..351 {
            image.put_pixel(x, y, Rgb([(x * 7 % 256) as u8, (y * 11 % 256) as u8, 90]));
        }
    }
    for x in [821, 994] {
        image.put_pixel(x, 562, Rgb([245, 199, 122]));
    }
    image
}

/// The same page as the observer sees it: both buttons dark.
fn observer_page() -> RgbImage {
    let mut image = order_page();
    for x in [821, 994] {
        image.put_pixel(x, 562, Rgb([26, 41, 33]));
    }
    image
}

fn run(source: Option<&str>, root: &Path) -> std::path::PathBuf {
    fs::create_dir_all(root).unwrap();
    if let Some(text) = source {
        fs::write(root.join("source.txt"), format!("{text}\n")).unwrap();
    }
    root.to_owned()
}

fn grade(args: &[&str]) -> (i32, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("frame-check")
        .args(args)
        .output()
        .unwrap();
    (
        status.code().unwrap(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

#[test]
fn a_check_that_accepts_its_frames_and_rejects_its_neighbours_holds() {
    let scratch = tempfile::tempdir().unwrap();
    let built = run(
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
    let built = run(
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
    let first = run(
        Some(&format!("commit {COMMIT}")),
        &scratch.path().join("first"),
    );
    let supplied = run(
        Some(&format!(
            "supplied executable {}",
            first.join("baseball-highlights-unfolded").display()
        )),
        &scratch.path().join("supplied"),
    );
    let retained = run(
        Some(&format!("executable retained in {}", supplied.display())),
        &scratch.path().join("retained"),
    );
    let unknown = run(None, &scratch.path().join("unknown"));
    let looped = run(None, &scratch.path().join("looped"));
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
