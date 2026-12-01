//! The Glove route's comparisons that are not named frame checks, on a retained
//! `scripts/native-glove` evidence directory, for comparing Rust's verdicts with
//! Python's (#115, proof (c)): `pawn_at` and the three crop comparisons, `live`,
//! `park` and `stadium`, through `same_within`.
//!
//! `BASEBALL_GLOVE_EVIDENCE=DIR cargo test -p baseball-tools --test glove_captures --
//! --ignored --nocapture` prints, for each desk directory, a `pawn` line per capture
//! (a runner on first, on second) and a line per comparison and pair of captures.
//! With `BASEBALL_GLOVE_OTHER=DIR` it also compares each capture with the capture of
//! the same name in that other run.
use baseball_tools::{
    checks::{Bounds, same_within},
    glove::{LIVE, PARK, pawn_at, study},
    stadium,
};
use image::RgbImage;
use std::{env, path::Path};

const CAPTURES: [&str; 9] = [
    "ny-pending.png",
    "sf-pending.png",
    "sf-preview-1.png",
    "sf-preview-2.png",
    "sf-preview-3.png",
    "sf-reopened-pending.png",
    "sf-selected.png",
    "sf-resolved.png",
    "ny-resolved.png",
];
/// A comparison's box at a client size.
type Boxed = fn((u32, u32)) -> Bounds;
const BOXES: [(&str, Boxed); 3] = [
    ("live", |size| study(size, LIVE)),
    ("park", |size| study(size, PARK)),
    ("stadium", |size| stadium::geometry(size).park),
];

fn python(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

fn open(path: &Path) -> Option<RgbImage> {
    path.is_file().then(|| image::open(path).unwrap().to_rgb8())
}

#[test]
#[ignore = "needs a retained scripts/native-glove evidence directory"]
fn retained_captures_print_the_routes_comparisons() {
    let evidence = env::var("BASEBALL_GLOVE_EVIDENCE").expect("BASEBALL_GLOVE_EVIDENCE");
    let other = env::var("BASEBALL_GLOVE_OTHER").ok();
    let mut desks: Vec<_> = glob::glob(&format!("{evidence}/*/box-*/*x*"))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    desks.sort();
    for desk in desks {
        let name = desk.strip_prefix(&evidence).unwrap().display().to_string();
        let name = name.trim_start_matches('/');
        let captures: Vec<_> = CAPTURES
            .iter()
            .filter_map(|&capture| open(&desk.join(capture)).map(|image| (capture, image)))
            .collect();
        for (capture, image) in &captures {
            let (first, second) = (pawn_at(image, 1), pawn_at(image, 2));
            println!("pawn {name}/{capture} {} {}", python(first), python(second));
        }
        for (index, (a, first)) in captures.iter().enumerate() {
            for (b, second) in &captures[index + 1..] {
                for (label, box_) in BOXES {
                    let same = same_within(first, second, box_(first.dimensions()));
                    println!("{label} {name}/{a} {name}/{b} {}", python(same));
                }
            }
        }
        let Some(other) = &other else { continue };
        for (capture, image) in &captures {
            let Some(theirs) = open(&Path::new(other).join(name).join(capture)) else {
                continue;
            };
            for (label, box_) in BOXES {
                let same = same_within(image, &theirs, box_(image.dimensions()));
                println!("{label} {name}/{capture} other {}", python(same));
            }
        }
    }
}
