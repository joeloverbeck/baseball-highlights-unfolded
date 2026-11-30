//! The default Buy Round route's readings beside a face on a retained evidence
//! directory, for comparing Rust's verdicts with Python's (#115, proof (c)). They
//! are closures over faces measured on an earlier frame in both routes, so they are
//! not named frame checks.
//!
//! `BASEBALL_BUY_ROUND_EVIDENCE=DIR cargo test -p baseball-tools --test
//! default_round_captures -- --ignored --nocapture` prints, for every capture: the
//! Finish row's buttons; the help and Sign action beneath each face measured on
//! `sf-opening.png` and `ny-opening.png`; and Send to Minors beneath each face
//! measured on `sf-pending.png` and `ny-pending.png`.
mod common;

use baseball_tools::{
    checks::{GOLD, scale},
    market::{Band, PAPER, annotation, card_boxes},
    signing::finish_buttons,
};
use common::point;
use std::{env, path::Path};

#[test]
#[ignore = "needs a retained default Buy Round evidence directory"]
fn retained_captures_print_the_routes_readings() {
    let evidence = env::var("BASEBALL_BUY_ROUND_EVIDENCE").expect("BASEBALL_BUY_ROUND_EVIDENCE");
    let directory = Path::new(&evidence);
    let boxes = |name: &str| {
        let image = image::open(directory.join(format!("{name}.png")))
            .unwrap()
            .to_rgb8();
        card_boxes(&image).expect("six faces")
    };
    let openings = [
        ("sf-opening", boxes("sf-opening")),
        ("ny-opening", boxes("ny-opening")),
    ];
    let pendings = [
        ("sf-pending", boxes("sf-pending")),
        ("ny-pending", boxes("ny-pending")),
    ];
    let mut captures: Vec<_> = glob::glob(&format!("{}/*.png", directory.display()))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    captures.sort();
    for capture in captures {
        let image = image::open(&capture).unwrap().to_rgb8();
        let scale = scale(image.dimensions());
        let name = capture.file_name().unwrap().to_string_lossy();
        let finish: Vec<_> = finish_buttons(&image, scale)
            .into_iter()
            .map(|found| point(Some(found)))
            .collect();
        println!("reading {name} finish [{}]", finish.join(", "));
        for (source, faces) in &openings {
            for (index, &face) in faces.iter().enumerate() {
                println!(
                    "reading {name} {source} face {}: help {} sign {}",
                    index + 1,
                    point(annotation(&image, face, scale, PAPER, Band::HELP)),
                    point(annotation(&image, face, scale, GOLD, Band::ACTION)),
                );
            }
        }
        for (source, faces) in &pendings {
            for (index, &face) in faces.iter().enumerate() {
                println!(
                    "reading {name} {source} face {}: send {}",
                    index + 1,
                    point(annotation(&image, face, scale, GOLD, Band::DEMOTION)),
                );
            }
        }
    }
}
