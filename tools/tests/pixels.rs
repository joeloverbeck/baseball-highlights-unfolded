//! `baseball-tools pixels` counts the colours each retained capture name shows at
//! match-study points, to choose the points of a frame check before writing it.
//! The pictures are synthetic 1080 × 720 frames, where match-study (1142, 363) is
//! client (642, 260).
mod common;

use common::{BOARD, COMMIT, PAPER, traced};
use image::RgbImage;
use std::{
    fs,
    process::{Command, Output},
};

fn pixels(args: &[&str]) -> (i32, String) {
    let (status, stdout, _) = usage(args);
    (status, stdout)
}

/// The exit status, standard output and standard error of `pixels ARGS`.
fn usage(args: &[&str]) -> (i32, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("pixels")
        .args(args)
        .output()
        .unwrap();
    (
        status.code().unwrap(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

fn frame(paper: bool) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BOARD);
    if paper {
        image.put_pixel(642, 260, PAPER);
    }
    image
}

/// Captures are skipped as `frame-check` skips them: marked stale, from evidence with
/// no traceable commit, or built before `--since`. An older layout would mislead.
#[test]
fn colours_are_counted_per_capture_name_and_point() {
    let scratch = tempfile::tempdir().unwrap();
    let commit = format!("commit {COMMIT}");
    let runs = [
        ("a", true, Some(commit.as_str())),
        ("b", true, Some(commit.as_str())),
        ("c", false, Some(commit.as_str())),
        ("d", false, Some(commit.as_str())),
        ("old", false, None),
    ];
    for (run, paper, source) in runs {
        let directory = traced(source, &scratch.path().join(run));
        frame(paper).save(directory.join("final.png")).unwrap();
        frame(false).save(directory.join("glove.png")).unwrap();
    }
    fs::write(scratch.path().join("d/final.png.stale"), "a black frame\n").unwrap();
    let root = scratch.path().display();
    let captures = format!("{root}/*/*.png");

    let (status, stdout) = pixels(&["--at", "1142,363", "--at", "5000,363", &captures]);
    assert_eq!(
        stdout,
        "final.png (1142, 363): 235,214,176 ×2; 21,40,47 ×1\n\
         final.png (5000, 363): outside ×3\n\
         glove.png (1142, 363): 21,40,47 ×4\n\
         glove.png (5000, 363): outside ×4\n\
         skip     2 captures built from an unknown source\n\
         skip     1 capture marked stale\n"
    );
    assert_eq!(status, 0);

    let since = "fedcba9876543210fedcba9876543210fedcba98";
    let (status, stdout) = pixels(&["--at", "1142,363", "--since", since, &captures]);
    assert_eq!(
        stdout,
        format!(
            "skip     2 captures built from an unknown source\n\
             skip     7 captures built before {since}\n\
             skip     1 capture marked stale\n"
        )
    );
    assert_eq!(status, 0);
}

#[test]
fn reading_needs_a_point_and_a_capture() {
    let scratch = tempfile::tempdir().unwrap();
    let missing = format!("{}/*.png", scratch.path().display());
    let (status, stdout) = pixels(&["--at", "1142,363", &missing]);
    assert_eq!(stdout, format!("no capture matched {missing}\n"));
    assert_eq!(status, 1);
    let (status, _) = pixels(&[&missing]);
    assert_eq!(status, 2);
}

#[test]
fn raw_space_reads_literal_client_pixels() {
    let scratch = tempfile::tempdir().unwrap();
    let commit = format!("commit {COMMIT}");
    let directory = traced(Some(&commit), &scratch.path().join("run"));
    frame(true).save(directory.join("final.png")).unwrap();
    let capture = directory.join("final.png").display().to_string();

    let (status, stdout) = pixels(&[
        "--space", "raw", "--at", "642,260", "--at", "1142,363", &capture,
    ]);
    assert_eq!(
        stdout,
        "final.png (642, 260): 235,214,176 ×1\n\
         final.png (1142, 363): outside ×1\n"
    );
    assert_eq!(status, 0);
}

#[test]
fn fraction_space_and_verbose_list_each_capture_path() {
    let scratch = tempfile::tempdir().unwrap();
    let commit = format!("commit {COMMIT}");
    let first = traced(Some(&commit), &scratch.path().join("a"));
    let second = traced(Some(&commit), &scratch.path().join("b"));
    let mut painted = frame(false);
    // (0.50, 0.95) on 1080 × 720 is client (540, 684).
    painted.put_pixel(540, 684, PAPER);
    painted.save(first.join("matchup.png")).unwrap();
    frame(false).save(second.join("matchup.png")).unwrap();
    let root = scratch.path().display();
    let captures = format!("{root}/*/matchup.png");

    let (status, stdout) = pixels(&[
        "--space",
        "fraction",
        "--verbose",
        "--at",
        "0.5,0.95",
        &captures,
    ]);
    assert_eq!(
        stdout,
        format!(
            "{root}/a/matchup.png (0.5, 0.95): 235,214,176\n\
             {root}/b/matchup.png (0.5, 0.95): 21,40,47\n\
             matchup.png (0.5, 0.95): 21,40,47 ×1; 235,214,176 ×1\n"
        )
    );
    assert_eq!(status, 0);
}

/// A 1280 × 800 capture, letterboxed against the match study: scale 2/3, no
/// horizontal margin and a 40-pixel band above and below. Row 260 is board with one
/// paper pixel at x 100; column 320 is paper from y 200 to 203 and board below.
fn strip() -> RgbImage {
    let mut image = RgbImage::from_pixel(1280, 800, BOARD);
    image.put_pixel(100, 260, PAPER);
    for y in 200..=203 {
        image.put_pixel(320, y, PAPER);
    }
    image
}

/// Each capture prints its own runs, not counts merged by name: a border one pixel
/// wide must not vanish into a neighbour's tally.
#[test]
fn a_line_prints_each_colour_run_in_window_pixels() {
    let scratch = tempfile::tempdir().unwrap();
    let commit = format!("commit {COMMIT}");
    let painted = traced(Some(&commit), &scratch.path().join("a"));
    let plain = traced(Some(&commit), &scratch.path().join("b"));
    strip().save(painted.join("strip.png")).unwrap();
    RgbImage::from_pixel(1280, 800, BOARD)
        .save(plain.join("strip.png"))
        .unwrap();
    let root = scratch.path().display();
    let captures = format!("{root}/*/strip.png");

    let (status, stdout) = pixels(&[
        "--space",
        "raw",
        "--line",
        "90,260:105,260",
        "--line",
        "320,206:320,198",
        "--line",
        "5,798:5,801",
        &captures,
    ]);
    assert_eq!(
        stdout,
        format!(
            "{root}/a/strip.png (90, 260)–(105, 260):\n  \
             window (90, 260)–(99, 260): 21,40,47\n  \
             window (100, 260)–(100, 260): 235,214,176\n  \
             window (101, 260)–(105, 260): 21,40,47\n\
             {root}/a/strip.png (320, 206)–(320, 198):\n  \
             window (320, 206)–(320, 204): 21,40,47\n  \
             window (320, 203)–(320, 200): 235,214,176\n  \
             window (320, 199)–(320, 198): 21,40,47\n\
             {root}/a/strip.png (5, 798)–(5, 801):\n  \
             window (5, 798)–(5, 799): 21,40,47\n  \
             window (5, 800)–(5, 801): outside\n\
             {root}/b/strip.png (90, 260)–(105, 260):\n  \
             window (90, 260)–(105, 260): 21,40,47\n\
             {root}/b/strip.png (320, 206)–(320, 198):\n  \
             window (320, 206)–(320, 198): 21,40,47\n\
             {root}/b/strip.png (5, 798)–(5, 801):\n  \
             window (5, 798)–(5, 799): 21,40,47\n  \
             window (5, 800)–(5, 801): outside\n"
        )
    );
    assert_eq!(status, 0);

    // The same column read downward gives the same runs, in reverse order.
    let painted = format!("{root}/a/strip.png");
    let (status, stdout) = pixels(&["--space", "raw", "--line", "320,198:320,206", &painted]);
    assert_eq!(
        stdout,
        format!(
            "{painted} (320, 198)–(320, 206):\n  \
             window (320, 198)–(320, 199): 21,40,47\n  \
             window (320, 200)–(320, 203): 235,214,176\n  \
             window (320, 204)–(320, 206): 21,40,47\n"
        )
    );
    assert_eq!(status, 0);
}

/// On the letterboxed strip, match-study (x, y) is client (x × 2/3, 40 + y × 2/3), so
/// study row 330 is client row 260; fraction (0.25, y) is client (320, y × 800). The
/// window pixels must match the raw reading: none skipped or read twice.
#[test]
fn study_and_fraction_lines_name_both_spaces() {
    let scratch = tempfile::tempdir().unwrap();
    let commit = format!("commit {COMMIT}");
    let directory = traced(Some(&commit), &scratch.path().join("run"));
    strip().save(directory.join("strip.png")).unwrap();
    let capture = directory.join("strip.png").display().to_string();

    let (status, stdout) = pixels(&["--line", "135,330:157.5,330", &capture]);
    assert_eq!(
        stdout,
        format!(
            "{capture} (135, 330)–(157.5, 330):\n  \
             study (135, 330)–(148.5, 330), window (90, 260)–(99, 260): 21,40,47\n  \
             study (150, 330)–(150, 330), window (100, 260)–(100, 260): 235,214,176\n  \
             study (151.5, 330)–(157.5, 330), window (101, 260)–(105, 260): 21,40,47\n"
        )
    );
    assert_eq!(status, 0);

    // Study column 480 is client column 320; study rows 249 and 237 are client rows
    // 206 and 198, below and above the top band.
    let (status, stdout) = pixels(&["--line", "480,249:480,237", &capture]);
    assert_eq!(
        stdout,
        format!(
            "{capture} (480, 249)–(480, 237):\n  \
             study (480, 249)–(480, 246), window (320, 206)–(320, 204): 21,40,47\n  \
             study (480, 244.5)–(480, 240), window (320, 203)–(320, 200): 235,214,176\n  \
             study (480, 238.5)–(480, 237), window (320, 199)–(320, 198): 21,40,47\n"
        )
    );
    assert_eq!(status, 0);

    let (status, stdout) = pixels(&[
        "--space",
        "fraction",
        "--line",
        "0.25,0.2575:0.25,0.2475",
        &capture,
    ]);
    assert_eq!(
        stdout,
        format!(
            "{capture} (0.25, 0.2575)–(0.25, 0.2475):\n  \
             fraction (0.25, 0.2575)–(0.25, 0.255), window (320, 206)–(320, 204): 21,40,47\n  \
             fraction (0.25, 0.25375)–(0.25, 0.25), window (320, 203)–(320, 200): 235,214,176\n  \
             fraction (0.25, 0.24875)–(0.25, 0.2475), window (320, 199)–(320, 198): 21,40,47\n"
        )
    );
    assert_eq!(status, 0);
}

/// A diagonal line, or points and lines together, is refused before any capture is
/// read: the capture here does not exist.
#[test]
fn a_line_is_horizontal_or_vertical_and_replaces_points() {
    let (status, _, stderr) = usage(&["--line", "0,0:10,10", "missing.png"]);
    assert_eq!(status, 2);
    assert!(
        stderr.contains("0,0:10,10 is neither horizontal nor vertical"),
        "{stderr}"
    );

    let (status, _, stderr) = usage(&["--at", "1,1", "--line", "0,0:10,0", "missing.png"]);
    assert_eq!(status, 2);
    assert!(stderr.contains("cannot be used with"), "{stderr}");
}

/// The coordinate space comes before the option list, where a reader passing window
/// pixels sees it.
#[test]
fn help_names_the_default_space_up_front() {
    let (status, stdout, _) = usage(&["--help"]);
    assert_eq!(status, 0);
    let (summary, _) = stdout.split_once("Usage:").unwrap();
    assert!(summary.contains("1920 × 1080 match study"), "{summary}");
    assert!(summary.contains("--space raw"), "{summary}");
    assert!(summary.contains("--line"), "{summary}");
}

#[test]
fn an_unmatched_later_glob_fails_before_reading_earlier_captures() {
    let scratch = tempfile::tempdir().unwrap();
    let commit = format!("commit {COMMIT}");
    let run = traced(Some(&commit), &scratch.path().join("a"));
    // A corrupt PNG would error if opened before the second glob is checked.
    fs::write(run.join("broken.png"), b"not a png").unwrap();
    let root = scratch.path().display();
    let broken = format!("{root}/a/broken.png");
    let missing = format!("{root}/missing/*.png");

    let (status, stdout) = pixels(&["--at", "1142,363", &broken, &missing]);
    assert_eq!(stdout, format!("no capture matched {missing}\n"));
    assert_eq!(status, 1);
}
