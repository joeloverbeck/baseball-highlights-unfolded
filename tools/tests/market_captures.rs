//! The route's annotation readings on a retained `--market` evidence directory, for
//! comparing Rust's verdicts with Python's (#115, proof (c)). They are closures over
//! the at-rest boxes in both routes, so they are not named frame checks.
//!
//! `BASEBALL_MARKET_EVIDENCE=DIR cargo test -p baseball-tools --test market_captures
//! -- --ignored --nocapture` prints one `reading` line per capture and offer: the
//! hover and focus outlines, help, Sign, focused help and focused Sign.
use baseball_tools::{
    checks::{GOLD, pixel},
    market::{FOCUS, PAPER, annotation, card_boxes},
};
use std::{env, path::Path};

fn point(found: Option<(i64, i64)>) -> String {
    found.map_or("None".to_owned(), |(x, y)| format!("({x}, {y})"))
}

#[test]
#[ignore = "needs a retained --market evidence directory"]
fn retained_captures_print_the_routes_readings() {
    let evidence = env::var("BASEBALL_MARKET_EVIDENCE").expect("BASEBALL_MARKET_EVIDENCE");
    for size in ["1080x720", "3840x2160"] {
        let directory = Path::new(&evidence).join(size);
        let rest = image::open(directory.join("at-rest.png"))
            .unwrap()
            .to_rgb8();
        let boxes = card_boxes(&rest).expect("six faces at rest");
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
            for (index, &card) in boxes.iter().enumerate() {
                let outline = |colour| pixel(&image, card.top_center()) == Some(colour);
                let read = |colour, action| point(annotation(&image, card, scale, colour, action));
                println!(
                    "reading {size}/{name} offer {}: hover {} focus {} help {} sign {} \
                     focused-help {} focused-sign {}",
                    index + 1,
                    if outline(GOLD) { "True" } else { "False" },
                    if outline(FOCUS) { "True" } else { "False" },
                    read(PAPER, false),
                    read(GOLD, true),
                    read(FOCUS, false),
                    read(FOCUS, true),
                );
            }
        }
    }
}
