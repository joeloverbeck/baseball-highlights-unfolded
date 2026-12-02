//! `scripts/native-capture` in Rust: the Python tool's flags and refusals, its header
//! strip and its wait for a rendered, settled frame.
use std::process::{Command, Output};

fn capture(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("capture")
        .args(args)
        .env_remove("DISPLAY")
        .output()
        .unwrap()
}

/// argparse's refusal: exit status 2, nothing on standard output.
fn refuse(args: &[&str]) -> String {
    let output = capture(args);
    assert_eq!(output.status.code(), Some(2), "{args:?}");
    assert!(output.stdout.is_empty(), "{args:?}");
    String::from_utf8(output.stderr).unwrap()
}

/// A refusal after parsing: exit status 1 and its message.
fn fail(args: &[&str]) -> String {
    let output = capture(args);
    assert_eq!(output.status.code(), Some(1), "{args:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn a_seed_or_a_save_is_required_but_not_both() {
    assert!(refuse(&[]).contains("--seed"));
    assert!(refuse(&["--seed", "4", "--save", "x.json"]).contains("cannot be used with"));
}

#[test]
fn malformed_values_are_refused() {
    assert!(refuse(&["--seed", "four"]).contains("--seed"));
    assert!(refuse(&["--seed", "4", "--size", "1080"]).contains("--size"));
    assert!(refuse(&["--seed", "4", "--size", "1080x720x3"]).contains("--size"));
    assert!(refuse(&["--seed", "4", "--click", "40"]).contains("--click"));
    assert!(refuse(&["--seed", "4", "--seat", "la"]).contains("--seat"));
    assert!(refuse(&["--seed", "4", "--crop", "footer"]).contains("--crop"));
    assert!(refuse(&["--seed", "4", "--frames"]).contains("unexpected argument '--frames'"));
}

#[test]
fn clicks_need_exactly_one_size_before_the_display_is_checked() {
    assert_eq!(
        fail(&[
            "--seed",
            "4",
            "--size",
            "1080x720",
            "--size",
            "3840X2160",
            "--click",
            "-5,40"
        ]),
        "Client-pixel clicks need exactly one --size\n"
    );
}

#[test]
fn without_a_display_it_says_how_to_launch() {
    for args in [
        &["--seed", "4"][..],
        &[
            "--save",
            "x.json",
            "--size",
            "3840X2160",
            "--click",
            "-5,40",
        ],
        // argparse took a negative seed and left refusing it to the game.
        &["--seed", "-5"],
        &[
            "--seed",
            "4",
            "--seat",
            "ny",
            "--crop",
            "header",
            "--allow-change",
        ],
    ] {
        assert_eq!(
            fail(args),
            "Launch through scripts/native-capture to start the isolated display.\n",
            "{args:?}"
        );
    }
}

/// A frame whose rows are numbered in their red and green channels.
fn rows(width: u32, height: u32) -> image::RgbImage {
    image::RgbImage::from_fn(width, height, |_, y| {
        image::Rgb([(y % 256) as u8, (y / 256) as u8, 0])
    })
}

#[test]
fn the_header_strip_is_the_top_56_design_units_centred_as_python_cropped_it() {
    // Python's `header` box `(0, top, width, bottom)` for each size, from running it.
    for (size, top, bottom) in [
        ((1080, 720), 0, 56),
        ((3840, 2160), 0, 168),
        ((1920, 1080), 0, 84),
        ((1080, 900), 90, 146),
        ((1080, 721), 0, 56),
        ((1080, 723), 2, 58),
        ((1366, 768), 0, 60),
        ((800, 720), 93, 134),
    ] {
        let strip = baseball_tools::capture::header(&rows(size.0, size.1));
        assert_eq!(strip.dimensions(), (size.0, bottom - top), "{size:?}");
        assert_eq!(
            strip.get_pixel(0, 0),
            rows(1, 1000).get_pixel(0, top),
            "{size:?}"
        );
    }
}

#[test]
fn rendered_means_more_than_64_colours() {
    let scratch = tempfile::tempdir().unwrap();
    std::fs::write(
        scratch.path().join("source.txt"),
        "commit 0123456789abcdef0123456789abcdef01234567\n",
    )
    .unwrap();
    rows(1080, 64)
        .save(scratch.path().join("unpainted.png"))
        .unwrap();
    rows(1080, 65)
        .save(scratch.path().join("drawn.png"))
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["frame-check", "capture.rendered", "--verbose", "--accept"])
        .arg(scratch.path().join("drawn.png"))
        .arg("--reject")
        .arg(scratch.path().join("unpainted.png"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("(failed: rendered)"), "{stdout}");
}
