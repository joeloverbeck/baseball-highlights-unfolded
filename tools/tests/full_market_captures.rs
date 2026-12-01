//! The full-market and same-name routes' readings on retained evidence, for comparing
//! Rust's verdicts with Python's (#115, proof (c)). Most are closures over faces
//! measured on an earlier capture, so they are not named frame checks.
//!
//! `BASEBALL_FULL_MARKET_EVIDENCE=DIR BASEBALL_AUDIT=ASSETS,PROVENANCE cargo test -p
//! baseball-tools --test full_market_captures -- --ignored --nocapture` prints, for
//! each capture of each page and size: the Press Box and replenished faces, the
//! closest audited front to each, and, for each face of that size's
//! `six-offers.png`, the hover outline, the help point and the Sign action.
//!
//! `BASEBALL_NAMES_EVIDENCE=DIR … --test full_market_captures -- --ignored
//! --nocapture` prints, for each capture of each starter: the opening header, the
//! Press Box and replenished faces, the Sign action beneath `market.png`'s fifth
//! face and Send to Minors beneath each of `pending.png`'s faces.
mod common;

use baseball_tools::{
    checks::{GOLD, first_failure, pixel, scale},
    full_market::{Fronts, closest, normalized},
    market::{Band, FaceBox, PAPER, annotation, card_boxes},
    names::OPENING,
    signing::secondary_offer_faces,
};
use common::point;
use image::RgbImage;
use serde_json::Value;
use std::{env, fs, path::Path};

fn faces(found: &Option<Vec<FaceBox>>) -> String {
    found.as_ref().map_or("None".to_owned(), |faces| {
        let faces: Vec<_> = faces
            .iter()
            .map(|f| format!("({}, {}, {}, {})", f.left, f.top, f.right, f.bottom))
            .collect();
        format!("[{}]", faces.join(", "))
    })
}

fn open(path: &Path) -> RgbImage {
    image::open(path).unwrap().to_rgb8()
}

fn captures(directory: &Path) -> Vec<std::path::PathBuf> {
    let mut captures: Vec<_> = glob::glob(&format!("{}/*.png", directory.display()))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    captures.sort();
    captures
}

fn name(root: &Path, capture: &Path) -> String {
    capture.strip_prefix(root).unwrap().display().to_string()
}

#[test]
#[ignore = "needs a retained --full-market evidence directory and the audit"]
fn retained_full_market_captures_print_the_routes_readings() {
    let root = env::var("BASEBALL_FULL_MARKET_EVIDENCE").expect("BASEBALL_FULL_MARKET_EVIDENCE");
    let audit = env::var("BASEBALL_AUDIT").expect("BASEBALL_AUDIT");
    let (assets, provenance) = audit.split_once(',').unwrap();
    let provenance: Value = serde_json::from_slice(&fs::read(provenance).unwrap()).unwrap();
    let fronts: Fronts = (61..=120)
        .map(|id| {
            let identity = format!("FA-{id:03}");
            let face = provenance[&identity]["face"].as_str().unwrap();
            let front = open(&Path::new(assets).join(face));
            (identity, normalized(&front))
        })
        .collect();
    let root = Path::new(&root);
    let mut directories: Vec<_> = glob::glob(&format!("{}/page-*/*x*", root.display()))
        .unwrap()
        .map(Result::unwrap)
        .filter(|path| path.is_dir())
        .collect();
    directories.sort();
    for directory in directories {
        let size = directory.file_name().unwrap().to_string_lossy().to_string();
        let (width, height) = size.split_once('x').unwrap();
        let scale = scale((width.parse().unwrap(), height.parse().unwrap()));
        let offers = card_boxes(&open(&directory.join("six-offers.png"))).unwrap();
        for capture in captures(&directory) {
            let image = open(&capture);
            let name = name(root, &capture);
            let (cards, secondary) = (card_boxes(&image), secondary_offer_faces(&image));
            println!("cards {name}: {}", faces(&cards));
            println!("secondary {name}: {}", faces(&secondary));
            for (kind, found) in [("card", &cards), ("secondary", &secondary)] {
                for (index, face) in found.iter().flatten().enumerate() {
                    let (difference, identity) = closest(&image, *face, &fronts, scale).unwrap();
                    println!("closest {name} {kind} {index}: {identity} {difference:?}");
                }
            }
            for (index, face) in offers.iter().enumerate() {
                let outlined = pixel(&image, face.top_center()) == Some(GOLD);
                println!(
                    "offer {name} {index}: gold {} help {} sign {}",
                    if outlined { "True" } else { "False" },
                    point(annotation(&image, *face, scale, PAPER, Band::HELP)),
                    point(annotation(&image, *face, scale, GOLD, Band::ACTION)),
                );
            }
        }
    }
}

#[test]
#[ignore = "needs a retained --names evidence directory"]
fn retained_names_captures_print_the_routes_readings() {
    let root = env::var("BASEBALL_NAMES_EVIDENCE").expect("BASEBALL_NAMES_EVIDENCE");
    let root = Path::new(&root);
    let scale = scale((1280, 800));
    for starter in ["ST-004", "ST-005"] {
        let directory = root.join(starter);
        let market = card_boxes(&open(&directory.join("market.png"))).unwrap();
        let pending = card_boxes(&open(&directory.join("pending.png"))).unwrap();
        for capture in captures(&directory) {
            let image = open(&capture);
            let name = name(root, &capture);
            let opening = first_failure(OPENING, &image).is_none();
            println!("opening {name}: {}", if opening { "True" } else { "False" });
            println!("cards {name}: {}", faces(&card_boxes(&image)));
            println!(
                "secondary {name}: {}",
                faces(&secondary_offer_faces(&image))
            );
            println!(
                "sign {name}: {}",
                point(annotation(&image, market[4], scale, GOLD, Band::ACTION))
            );
            for (index, face) in pending.iter().enumerate() {
                println!(
                    "demote {name} {index}: {}",
                    point(annotation(&image, *face, scale, GOLD, Band::DEMOTION))
                );
            }
        }
    }
}
