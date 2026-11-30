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
use baseball_tools::{
    checks::GOLD,
    market::{PAPER, annotation, card_boxes},
    signing::{demotion_action, finish_buttons},
};
use std::{env, path::Path};

fn point(found: Option<(i64, i64)>) -> String {
    found.map_or("None".to_owned(), |(x, y)| format!("({x}, {y})"))
}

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
        let (width, height) = image.dimensions();
        let scale = f64::min(f64::from(width) / 1080.0, f64::from(height) / 720.0);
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
                    point(annotation(&image, face, scale, PAPER, false)),
                    point(annotation(&image, face, scale, GOLD, true)),
                );
            }
        }
        for (source, faces) in &pendings {
            for (index, &face) in faces.iter().enumerate() {
                println!(
                    "reading {name} {source} face {}: send {}",
                    index + 1,
                    point(demotion_action(&image, face, scale, GOLD)),
                );
            }
        }
    }
}
