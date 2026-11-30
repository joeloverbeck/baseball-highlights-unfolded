//! The Press Box route's frame checks and pixel readings, on synthetic 1080 × 720
//! frames painted from the definitions in `scripts/native_market.py`: frame colour
//! (81, 107, 101) runs of at least `width // 12` on two rows at least `height / 5`
//! apart, the help paper (248, 238, 217) and the gold Sign action (245, 199, 122)
//! in the bands `annotation` searches beneath a face.
use baseball_tools::market::{FaceBox, annotation, card_boxes};
use image::{Rgb, RgbImage};
use std::{fs, process::Command};

const BACKGROUND: Rgb<u8> = Rgb([12, 32, 36]);
const FRAME: Rgb<u8> = Rgb([81, 107, 101]);
const PAPER: [u8; 3] = [248, 238, 217];
const GOLD: [u8; 3] = [245, 199, 122];

/// Six 120-pixel faces, 50 pixels apart from x = 100, framed on rows 100 and `bottom`.
fn press_box(bottom: u32, faces: u32) -> RgbImage {
    let mut image = RgbImage::from_pixel(1080, 720, BACKGROUND);
    for face in 0..faces {
        let left = 100 + face * 150;
        for x in left..left + 120 {
            image.put_pixel(x, 100, FRAME);
            image.put_pixel(x, bottom, FRAME);
        }
    }
    image
}

fn paint(image: &mut RgbImage, y: u32, xs: std::ops::Range<u32>, colour: [u8; 3]) {
    for x in xs {
        image.put_pixel(x, y, Rgb(colour));
    }
}

#[test]
fn six_faces_on_two_rows_far_enough_apart_are_the_offer_row() {
    let boxes = card_boxes(&press_box(300, 6)).unwrap();
    assert_eq!(boxes.len(), 6);
    assert_eq!(
        boxes[0],
        FaceBox {
            left: 100,
            top: 100,
            right: 220,
            bottom: 300
        }
    );
    assert_eq!(
        boxes[5],
        FaceBox {
            left: 850,
            top: 100,
            right: 970,
            bottom: 300
        }
    );
    // 200 pixels apart is enough at 720; 143 is not more than 720 / 5.
    assert!(card_boxes(&press_box(243, 6)).is_none());
    assert!(card_boxes(&press_box(300, 5)).is_none());
}

#[test]
fn help_and_sign_are_read_in_their_bands_beneath_a_face() {
    let mut image = press_box(300, 6);
    let face = card_boxes(&image).unwrap()[1];
    assert_eq!(annotation(&image, face, 1.0, PAPER, false), None);
    // Help paper as wide as the face, beside it, 27 to 56 pixels below its bottom.
    paint(&mut image, 330, 420..540, PAPER);
    assert_eq!(
        annotation(&image, face, 1.0, PAPER, false),
        Some((480, 338))
    );
    // A Sign action at least half the face wide, within its columns, 51 to 90 below.
    paint(&mut image, 389, 260..320, GOLD);
    assert_eq!(annotation(&image, face, 1.0, GOLD, true), Some((290, 397)));
    // Outside the band, or narrower than half the face, it is not the action.
    let mut narrow = press_box(300, 6);
    paint(&mut narrow, 390, 260..300, GOLD);
    paint(&mut narrow, 340, 260..340, GOLD);
    assert_eq!(annotation(&narrow, face, 1.0, GOLD, true), None);
}

fn grade(check: &str, accept: &str, reject: &str) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["frame-check", check, "--accept", accept, "--reject", reject])
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

fn evidence() -> tempfile::TempDir {
    let scratch = tempfile::tempdir().unwrap();
    fs::write(
        scratch.path().join("source.txt"),
        "commit 0123456789abcdef0123456789abcdef01234567\n",
    )
    .unwrap();
    scratch
}

#[test]
fn frame_check_grades_the_offer_row() {
    let scratch = evidence();
    let base = scratch.path().display();
    press_box(300, 6)
        .save(scratch.path().join("at-rest.png"))
        .unwrap();
    press_box(300, 5)
        .save(scratch.path().join("five.png"))
        .unwrap();

    let (status, stdout) = grade(
        "market.card_boxes",
        &format!("{base}/at-rest.png"),
        &format!("{base}/five.png"),
    );

    assert_eq!(
        stdout,
        format!(
            "ok       accept {base}/at-rest.png\n\
             ok       reject {base}/five.png (failed: six framed faces)\n\
             Frame check holds for market.card_boxes.\n"
        )
    );
    assert_eq!(status, 0);
}

#[test]
fn frame_check_grades_a_finished_render_by_its_header_and_footer() {
    let scratch = evidence();
    let base = scratch.path().display();
    let header = Rgb([26, 41, 33]);
    let mut finished = RgbImage::from_pixel(1080, 720, BACKGROUND);
    finished.put_pixel(10, 20, header);
    finished.put_pixel(1070, 710, Rgb([21, 40, 47]));
    finished.save(scratch.path().join("finished.png")).unwrap();
    let mut plain = finished.clone();
    plain.put_pixel(1070, 710, header);
    plain.save(scratch.path().join("plain-footer.png")).unwrap();
    let mut unfinished = finished.clone();
    unfinished.put_pixel(1070, 710, BACKGROUND);
    unfinished
        .save(scratch.path().join("unfinished.png"))
        .unwrap();
    let mut headless = finished;
    headless.put_pixel(10, 20, BACKGROUND);
    headless.save(scratch.path().join("headless.png")).unwrap();

    let (status, stdout) = grade(
        "market.rendered",
        &format!("{base}/[fp]*.png"),
        &format!("{base}/[hu]*.png"),
    );

    assert_eq!(
        stdout,
        format!(
            "ok       accept {base}/finished.png\n\
             ok       accept {base}/plain-footer.png\n\
             ok       reject {base}/headless.png (failed: header)\n\
             ok       reject {base}/unfinished.png (failed: footer)\n\
             Frame check holds for market.rendered.\n"
        )
    );
    assert_eq!(status, 0);
}
