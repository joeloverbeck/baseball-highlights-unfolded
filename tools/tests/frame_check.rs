//! `baseball-tools frame-check` reports verdicts on retained captures and traces
//! them through `source.txt`.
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
        "--require-all",
        "--accept",
        &format!("{base}/order.png"),
        "--reject",
        &format!("{base}/observer.png"),
    ]);

    assert_eq!(
        stdout,
        format!(
            "ok 1 / WRONG 0  accept {base}/order.png\n\
             ok 1 / WRONG 0  reject {base}/observer.png\n\
             Frame check holds for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 0);

    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "--verbose",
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
    order_page().save(built.join("order.png")).unwrap();
    observer_page().save(built.join("observer.png")).unwrap();
    let mut blank = order_page();
    for y in 184..205 {
        for x in 329..351 {
            blank.put_pixel(x, y, Rgb([12, 32, 36]));
        }
    }
    blank.save(built.join("blank.png")).unwrap();
    let base = built.display();

    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "--accept",
        &format!("{base}/*.png"),
        "--accept",
        &format!("{base}/absent.png"),
    ]);

    assert_eq!(
        stdout,
        format!(
            "WRONG    reject {base}/blank.png (failed: rendered offer)\n\
             WRONG    reject {base}/observer.png (failed: chooser buttons)\n\
             ok 1 / WRONG 2  accept {base}/*.png\n\
             ok 0 / WRONG 0  accept {base}/absent.png\n\
             2 wrong verdicts for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 1);
}

#[test]
fn requiring_all_captures_fails_for_a_missing_or_skipped_case() {
    let scratch = tempfile::tempdir().unwrap();
    let built = traced(
        Some(&format!("commit {COMMIT}")),
        &scratch.path().join("built"),
    );
    observer_page().save(built.join("observer.png")).unwrap();
    observer_page().save(built.join("stale.png")).unwrap();
    fs::write(built.join("stale.png.stale"), "outdated layout\n").unwrap();
    let base = built.display();

    let (status, stdout, stderr) = grade(&[
        "order.chooser_ready",
        "--require-all",
        "--reject",
        &format!("{base}/observer.png"),
        "--reject",
        &format!("{base}/missing.png"),
        "--reject",
        &format!("{base}/stale.png"),
    ]);

    assert_eq!(status, 1, "{stderr}");
    assert_eq!(
        stdout,
        format!(
            "WRONG    missing capture to reject: {base}/missing.png\n\
             WRONG    {base}/stale.png (marked stale: outdated layout)\n\
             ok 1 / WRONG 0  reject {base}/observer.png\n\
             ok 0 / WRONG 1  reject {base}/missing.png\n\
             ok 0 / WRONG 1  reject {base}/stale.png\n\
             2 wrong verdicts for order.chooser_ready.\n"
        )
    );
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
             ok 0 / WRONG 0  accept {root}/*/*/order.png\n\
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
            "ok 1 / WRONG 0  accept {root}/retained/*/order.png\n\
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
            "ok 1 / WRONG 0  accept {accept}\n\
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
             ok 0 / WRONG 0  accept {accept}\n\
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
            "ok 1 / WRONG 0  accept {accept}\n\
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
            "skip     {base}/stale.png (marked stale: the observer's page, saved as the chooser's)\n\
             ok 1 / WRONG 0  accept {accept}\n\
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

/// The chooser's and the observer's pages in a fresh evidence directory, and the glob
/// that matches both.
fn both_pages(scratch: &tempfile::TempDir) -> (std::path::PathBuf, String) {
    let built = traced(
        Some(&format!("commit {COMMIT}")),
        &scratch.path().join("built"),
    );
    order_page().save(built.join("order.png")).unwrap();
    observer_page().save(built.join("observer.png")).unwrap();
    let captures = format!("{}/*.png", built.display());
    (built, captures)
}

/// Write `script` as an executable standing in for an older build of the harness, run
/// `frame-check` against it as `--baseline-harness`, and return what `grade` returns.
fn against_baseline(
    scratch: &tempfile::TempDir,
    captures: &str,
    script: &str,
) -> (i32, String, String) {
    let harness = scratch.path().join("baseline-harness");
    let _scripts = common::scripts();
    fs::write(&harness, script).unwrap();
    let mut permissions = fs::metadata(&harness).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&harness, permissions).unwrap();
    grade(&[
        "order.chooser_ready",
        "--captures",
        captures,
        "--baseline-harness",
        &harness.display().to_string(),
    ])
}

/// A changed shared check must keep every other route's verdicts (#162 retro). Graded
/// against the same build, nothing changes and the comparison holds.
#[test]
fn a_baseline_with_the_same_checks_changes_no_verdict() {
    let scratch = tempfile::tempdir().unwrap();
    let (_, captures) = both_pages(&scratch);
    let harness = env!("CARGO_BIN_EXE_baseball-tools");

    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "--captures",
        &captures,
        "--baseline-harness",
        harness,
    ]);

    assert_eq!(
        stdout,
        format!("No verdict changed for order.chooser_ready since {harness}: 2 graded.\n")
    );
    assert_eq!(status, 0);
}

/// Each capture whose verdict differs from the baseline's is named with both verdicts
/// and the part that failed, and the comparison fails.
#[test]
fn a_changed_verdict_is_named_and_fails_the_comparison() {
    let scratch = tempfile::tempdir().unwrap();
    let (built, captures) = both_pages(&scratch);
    let base = built.display();
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$2\" = --help ]; then exit 0; fi\n\
         for arg do\n\
         if [ \"$arg\" = --verbose ]; then exit 2; fi\n\
         done\n\
         printf '%s\\n' 'WRONG    reject {base}/order.png (failed: ledger)' \
         'ok       accept {base}/observer.png' \
         'WRONG    reject {base}/elsewhere.png (failed: ledger)' \
         '2 wrong verdicts for order.chooser_ready.'\n\
         exit 1\n"
    );

    let (status, stdout, _) = against_baseline(&scratch, &captures, &script);

    let harness = scratch.path().join("baseline-harness");
    let harness = harness.display();
    assert_eq!(
        stdout,
        format!(
            "changed  accept -> reject {base}/observer.png (failed: chooser buttons)\n\
             changed  reject -> accept {base}/order.png (failed: ledger)\n\
             note     1 capture graded by only one build\n\
             2 of 2 verdicts changed for order.chooser_ready since {harness}.\n"
        )
    );
    assert_eq!(status, 1);
}

/// A baseline that cannot grade the check, such as one from before the check existed,
/// is an error rather than an empty comparison.
#[test]
fn a_baseline_without_the_check_is_an_error() {
    let scratch = tempfile::tempdir().unwrap();
    let (_, captures) = both_pages(&scratch);
    let script = "#!/bin/sh\necho 'Unknown frame check order.chooser_ready' >&2\nexit 1\n";

    let (status, stdout, stderr) = against_baseline(&scratch, &captures, script);

    assert_eq!(status, 1);
    assert_eq!(stdout, "");
    assert!(
        stderr.contains("cannot grade order.chooser_ready"),
        "{stderr}"
    );
}

#[test]
fn captures_without_a_baseline_are_refused() {
    let (status, stdout, stderr) = grade(&["order.chooser_ready", "--captures", "*.png"]);

    assert_eq!(status, 2);
    assert_eq!(stdout, "");
    assert!(
        stderr.starts_with("error: --captures needs --baseline"),
        "{stderr}"
    );
}

#[test]
fn with_before_ignores_before_matches_in_accept_and_rejects_each_sibling() {
    let scratch = tempfile::tempdir().unwrap();
    let built = traced(
        Some(&format!("commit {COMMIT}")),
        &scratch.path().join("built"),
    );
    order_page().save(built.join("order-sf.png")).unwrap();
    observer_page()
        .save(built.join("order-sf-before.png"))
        .unwrap();
    let base = built.display();

    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "--with-before",
        "--accept",
        &format!("{base}/order-*.png"),
    ]);
    assert_eq!(
        stdout,
        format!(
            "ok 1 / WRONG 0  accept {base}/order-*.png\n\
             Frame check holds for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 0);

    // Both an accepted sibling and a missing sibling fail, outside the explicit glob's counts.
    order_page().save(built.join("order-ny.png")).unwrap();
    order_page()
        .save(built.join("order-sf-before.png"))
        .unwrap();
    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "--with-before",
        "--accept",
        &format!("{base}/order-*.png"),
    ]);
    assert_eq!(
        stdout,
        format!(
            "WRONG    missing before frame {base}/order-ny-before.png\n\
             WRONG    accept {base}/order-sf-before.png\n\
             ok 2 / WRONG 0  accept {base}/order-*.png\n\
             2 wrong verdicts for order.chooser_ready.\n"
        )
    );
    assert_eq!(status, 1);
}

#[test]
fn baseline_compares_several_checks_in_one_pass_and_plain_grading_refuses_them() {
    let scratch = tempfile::tempdir().unwrap();
    let (_, captures) = both_pages(&scratch);
    let harness = env!("CARGO_BIN_EXE_baseball-tools");

    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "order.observer_ready",
        "--captures",
        &captures,
        "--baseline-harness",
        harness,
    ]);
    assert_eq!(
        stdout,
        format!(
            "No verdict changed for order.chooser_ready since {harness}: 2 graded.\n\
             No verdict changed for order.observer_ready since {harness}: 2 graded.\n"
        )
    );
    assert_eq!(status, 0);

    // A mixed pass + changed-verdict run reports every check and fails overall.
    let base = scratch.path().join("built");
    let base = base.display();
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$2\" = --help ]; then exit 0; fi\n\
         if [ \"$2\" = order.chooser_ready ]; then\n\
           printf '%s\\n' 'ok       accept {base}/order.png' \
           'WRONG    reject {base}/observer.png (failed: chooser buttons)' \
           '1 wrong verdicts for order.chooser_ready.'\n\
           exit 1\n\
         fi\n\
         printf '%s\\n' 'ok       accept {base}/order.png' \
         'ok       accept {base}/observer.png' \
         'Frame check holds for order.observer_ready.'\n\
         exit 0\n"
    );
    let stub = scratch.path().join("mixed-baseline");
    let _scripts = common::scripts();
    fs::write(&stub, script).unwrap();
    let mut permissions = fs::metadata(&stub).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
    fs::set_permissions(&stub, permissions).unwrap();
    let stub_display = stub.display();
    let (status, stdout, _) = grade(&[
        "order.chooser_ready",
        "order.observer_ready",
        "--captures",
        &captures,
        "--baseline-harness",
        &stub_display.to_string(),
    ]);
    assert_eq!(
        stdout,
        format!(
            "No verdict changed for order.chooser_ready since {stub_display}: 2 graded.\n\
             changed  accept -> reject {base}/order.png (failed: observer buttons)\n\
             1 of 2 verdicts changed for order.observer_ready since {stub_display}.\n"
        )
    );
    assert_eq!(status, 1);

    let (status, stdout, stderr) = grade(&[
        "order.chooser_ready",
        "order.observer_ready",
        "--accept",
        &captures,
    ]);
    assert_eq!(status, 2);
    assert_eq!(stdout, "");
    assert!(
        stderr.starts_with("error: multiple checks need --baseline"),
        "{stderr}"
    );
}
