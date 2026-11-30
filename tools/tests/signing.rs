//! The signing route's pixel readings on a synthetic 1080 × 720 frame. Every expected
//! value was read by `scripts/native_signing.py`'s own functions on an identical
//! frame: a patterned background, six frame-coloured faces framed on rows 100 and
//! 300 and again on rows 400 and 520, a gold run on row 330 under the first face and
//! two Finish-paper runs on row 76.
use baseball_tools::{
    checks::GOLD,
    market::{FOCUS, FRAME, FaceBox, card_boxes},
    signing::{
        FINISH, check_face_down, demotion_action, face_down_differences, finish_buttons,
        resize_bilinear, secondary_offer_faces,
    },
};
use image::{Rgb, RgbImage};

fn base(x: u32, y: u32) -> Rgb<u8> {
    Rgb([
        ((x * 7 + y * 3) % 256) as u8,
        ((x * y) % 251) as u8,
        ((x + 2 * y) % 256) as u8,
    ])
}

fn paint(image: &mut RgbImage, y: u32, xs: std::ops::Range<u32>, colour: [u8; 3]) {
    for x in xs {
        image.put_pixel(x, y, Rgb(colour));
    }
}

fn frame(secondary_bottom: u32) -> RgbImage {
    let mut image = RgbImage::from_fn(1080, 720, base);
    for face in 0..6 {
        let left = 100 + face * 150;
        for y in [100, 300, 400, secondary_bottom] {
            paint(&mut image, y, left..left + 120, FRAME);
        }
    }
    paint(&mut image, 330, 120..190, GOLD);
    paint(&mut image, 76, 700..760, FINISH);
    paint(&mut image, 76, 800..900, FINISH);
    image
}

fn face(left: i64, top: i64, right: i64, bottom: i64) -> FaceBox {
    FaceBox {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn the_replenished_row_is_six_faces_far_enough_apart_below_the_middle() {
    let faces = secondary_offer_faces(&frame(520)).unwrap();
    let lefts: Vec<_> = faces.iter().map(|face| face.left).collect();
    assert_eq!(lefts, [100, 250, 400, 550, 700, 850]);
    assert_eq!(faces[0], face(100, 400, 220, 520));
    assert_eq!(faces[5], face(850, 400, 970, 520));
    // Eighty rows apart is not more than an eighth of 720.
    assert_eq!(secondary_offer_faces(&frame(480)), None);
}

#[test]
fn send_to_minors_is_read_in_its_band_beneath_a_face() {
    let image = frame(520);
    let first = card_boxes(&image).unwrap()[0];
    assert_eq!(first, face(100, 100, 220, 300));
    assert_eq!(demotion_action(&image, first, 1.0, GOLD), Some((155, 338)));
    assert_eq!(demotion_action(&image, first, 1.0, FOCUS), None);
}

#[test]
fn finish_buying_and_round_history_are_read_on_their_row() {
    assert_eq!(finish_buttons(&frame(520), 1.0), [(730, 88), (850, 88)]);
}

#[test]
fn a_crop_is_resized_as_pillow_resizes_it() {
    let resized = resize_bilinear(&frame(520), (40, 196, 90, 266), (23, 31));
    let read = |x, y| resized.get_pixel(x, y).0;
    assert_eq!(read(0, 0), [108, 86, 179]);
    assert_eq!(read(11, 15), [120, 146, 14]);
    assert_eq!(read(22, 30), [130, 158, 104]);
    assert_eq!(read(5, 27), [109, 93, 54]);
}

#[test]
fn face_down_piles_are_compared_with_the_deck_as_python_compared_them() {
    let image = frame(520);
    assert_eq!(
        face_down_differences(&image, (1080, 720), "sf").unwrap(),
        [57.36839644693782, 78.94576905095839]
    );
    assert_eq!(
        face_down_differences(&image, (1080, 720), "ny").unwrap(),
        [35.35250116877045, 72.70219728845255]
    );
    assert_eq!(
        check_face_down(&image, (1080, 720), "ny")
            .unwrap_err()
            .to_string(),
        "ny Lineup must use the visible back of the Free Agent Deck"
    );
}

#[test]
fn piles_showing_the_deck_back_pass() {
    let mut image = frame(520);
    // The deck's crop and both SF piles' crops, painted alike.
    for (left, top, right, bottom) in [
        (40, 196, 90, 266),
        (60, 448, 120, 523),
        (430, 448, 490, 523),
    ] {
        for y in top..bottom {
            paint(&mut image, y, left..right, [30, 60, 90]);
        }
    }
    assert_eq!(
        face_down_differences(&image, (1080, 720), "sf").unwrap(),
        [0.0, 0.0]
    );
    check_face_down(&image, (1080, 720), "sf").unwrap();
}

fn grade(check: &str, accept: &str, reject: &str) -> String {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["frame-check", check, "--accept", accept, "--reject", reject])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{check}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn frame_check_grades_the_pending_demotion_and_its_buttons() {
    let scratch = tempfile::tempdir().unwrap();
    std::fs::write(
        scratch.path().join("source.txt"),
        "commit 0123456789abcdef0123456789abcdef01234567\n",
    )
    .unwrap();
    let base = scratch.path().display();
    frame(520).save(scratch.path().join("pending.png")).unwrap();
    frame(480).save(scratch.path().join("close.png")).unwrap();
    let mut topless = frame(520);
    paint(&mut topless, 100, 0..1080, [0, 0, 0]);
    topless.save(scratch.path().join("topless.png")).unwrap();
    let mut one_button = frame(520);
    paint(&mut one_button, 76, 800..900, [0, 0, 0]);
    one_button
        .save(scratch.path().join("one-button.png"))
        .unwrap();

    assert_eq!(
        grade(
            "signing.pending_demotion",
            &format!("{base}/pending.png"),
            &format!("{base}/[ct]*.png")
        ),
        format!(
            "ok       accept {base}/pending.png\n\
             ok       reject {base}/close.png (failed: secondary offers)\n\
             ok       reject {base}/topless.png (failed: six framed faces)\n\
             Frame check holds for signing.pending_demotion.\n"
        )
    );
    assert_eq!(
        grade(
            "signing.secondary_offers",
            &format!("{base}/topless.png"),
            &format!("{base}/close.png")
        ),
        format!(
            "ok       accept {base}/topless.png\n\
             ok       reject {base}/close.png (failed: secondary offers)\n\
             Frame check holds for signing.secondary_offers.\n"
        )
    );
    assert_eq!(
        grade(
            "signing.finish_buttons",
            &format!("{base}/pending.png"),
            &format!("{base}/one-button.png")
        ),
        format!(
            "ok       accept {base}/pending.png\n\
             ok       reject {base}/one-button.png (failed: two finish buttons)\n\
             Frame check holds for signing.finish_buttons.\n"
        )
    );
}

#[test]
fn a_frame_without_the_buy_row_fails_the_face_down_check() {
    assert_eq!(
        check_face_down(&RgbImage::new(1080, 720), (1080, 720), "sf")
            .unwrap_err()
            .to_string(),
        "Six offers must return to the complete Buy Row after demotion"
    );
}
