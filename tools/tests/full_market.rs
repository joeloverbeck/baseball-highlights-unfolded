//! The full-market route's face reading and its audit, without a display. Every
//! expected difference was read by `scripts/native_full_market.py`'s own `normalized`
//! and `assert_face` arithmetic on identical images: a patterned 1080 × 720 frame and
//! three fronts, a solid one, a doubled copy of the face at (103, 103) and a pattern.
//! That Python file is readable at commit `ca9a65f`.
use baseball_tools::{
    full_market::{Fronts, assert_face, closest, normalized},
    market::FaceBox,
};
use image::{Rgb, RgbImage};
use std::{fs, process::Command};

fn base(x: u32, y: u32) -> Rgb<u8> {
    Rgb([
        ((x * 7 + y * 3) % 256) as u8,
        ((x * y) % 251) as u8,
        ((x + 2 * y) % 256) as u8,
    ])
}

fn fronts() -> Fronts {
    let solid = RgbImage::from_pixel(70, 96, Rgb([200, 40, 90]));
    let doubled = RgbImage::from_fn(228, 388, |x, y| base(x / 2 + 103, y / 2 + 103));
    let pattern = RgbImage::from_fn(70, 96, |x, y| {
        Rgb([
            ((x * 11) % 256) as u8,
            ((y * 5) % 256) as u8,
            (((x + y) * 3) % 256) as u8,
        ])
    });
    [("FA-061", solid), ("FA-062", doubled), ("FA-063", pattern)]
        .into_iter()
        .map(|(identity, front)| (identity.to_owned(), normalized(&front)))
        .collect()
}

fn face(left: i64, top: i64) -> FaceBox {
    FaceBox {
        left,
        top,
        right: left + 120,
        bottom: top + 200,
    }
}

#[test]
fn the_closest_front_and_its_difference_are_pythons() {
    let frame = RgbImage::from_fn(1080, 720, base);
    let fronts = fronts();
    assert_eq!(
        closest(&frame, face(100, 100), &fronts, 1.0),
        Some((0.14759259259259258, "FA-062"))
    );
    assert_eq!(
        closest(&frame, face(100, 100), &fronts, 1.5),
        Some((3.566296296296296, "FA-062"))
    );
    assert_eq!(
        closest(&frame, face(400, 300), &fronts, 1.0),
        Some((62.266111111111115, "FA-063"))
    );
}

#[test]
fn a_face_must_be_its_identity_and_closer_than_18() {
    let frame = RgbImage::from_fn(1080, 720, base);
    let fronts = fronts();
    assert_face(&frame, face(100, 100), &fronts, "FA-062", 1.5).unwrap();
    assert_eq!(
        assert_face(&frame, face(100, 100), &fronts, "FA-061", 1.0)
            .unwrap_err()
            .to_string(),
        "Expected native face FA-061, closest is FA-062 (difference 0.1)"
    );
    assert_eq!(
        assert_face(&frame, face(400, 300), &fronts, "FA-063", 1.0)
            .unwrap_err()
            .to_string(),
        "Expected native face FA-063, closest is FA-063 (difference 62.3)"
    );
}

/// The audit is read before the route looks for a display or builds anything.
#[test]
fn an_audit_out_of_order_is_refused_before_any_evidence() {
    let scratch = tempfile::tempdir().unwrap();
    let audit = scratch.path().join("printed.csv");
    let mut rows = String::from("identity,name,price,marks\n");
    for number in (61..=120).rev() {
        rows += &format!("FA-{number:03},Name,4,A\n");
    }
    fs::write(&audit, rows).unwrap();
    let provenance = scratch.path().join("provenance.json");
    fs::write(&provenance, "{}").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("full-market")
        .arg("--assets")
        .arg(scratch.path())
        .arg("--printed-audit")
        .arg(&audit)
        .arg("--provenance")
        .arg(&provenance)
        .env_remove("DISPLAY")
        .env("TMPDIR", scratch.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "The printed audit must cover FA-061 through FA-120 in order\n"
    );
}
