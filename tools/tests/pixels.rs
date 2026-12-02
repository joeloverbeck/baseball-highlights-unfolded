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
    let Output { status, stdout, .. } = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("pixels")
        .args(args)
        .output()
        .unwrap();
    (status.code().unwrap(), String::from_utf8(stdout).unwrap())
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
