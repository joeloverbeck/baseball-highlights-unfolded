//! The signing route's readings on a retained `--signing` evidence directory, for
//! comparing Rust's verdicts with Python's (#115, proof (c)). Most are closures over
//! faces measured on an earlier capture in both routes, so they are not named frame
//! checks.
//!
//! `BASEBALL_SIGNING_EVIDENCE=DIR cargo test -p baseball-tools --test signing_captures
//! -- --ignored --nocapture` prints, for each size and capture: the Press Box and
//! replenished faces, the Finish buttons, each seat's Sign action (gold and focused)
//! beneath its slot-five face and Send to Minors (gold and focused) beneath its first
//! two demotion faces, and each seat's face-down differences. Then the motion of each
//! demotion and the recovered SF Scorecard rows.
use baseball_tools::{
    checks::{GOLD, round},
    market::{FOCUS, FaceBox, PAPER, annotation, card_boxes, row_runs},
    signing::{
        changed, demotion_action, face_down_differences, finish_buttons, secondary_offer_faces,
    },
};
use image::RgbImage;
use std::{env, path::Path};

fn point(found: Option<(i64, i64)>) -> String {
    found.map_or("None".to_owned(), |(x, y)| format!("({x}, {y})"))
}

fn faces(found: Option<Vec<FaceBox>>) -> String {
    found.map_or("None".to_owned(), |faces| {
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

fn truth(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

#[test]
#[ignore = "needs a retained --signing evidence directory"]
fn retained_captures_print_the_routes_readings() {
    let evidence = env::var("BASEBALL_SIGNING_EVIDENCE").expect("BASEBALL_SIGNING_EVIDENCE");
    for (size, (width, height)) in [("1080x720", (1080, 720)), ("3840x2160", (3840, 2160))] {
        let directory = Path::new(&evidence).join(size);
        let scale = f64::min(f64::from(width) / 1080.0, f64::from(height) / 720.0);
        let seat_faces = |seat: &str| {
            let market = card_boxes(&open(&directory.join(format!("{seat}-market.png"))));
            let pending = card_boxes(&open(
                &directory.join(format!("{seat}-pending-demotion.png")),
            ));
            (market.unwrap()[4], pending.unwrap())
        };
        let seats = [("sf", seat_faces("sf")), ("ny", seat_faces("ny"))];
        let mut captures: Vec<_> = glob::glob(&format!("{}/*.png", directory.display()))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        captures.sort();
        for capture in &captures {
            let image = open(capture);
            let name = format!("{size}/{}", capture.file_name().unwrap().to_string_lossy());
            println!("cards {name}: {}", faces(card_boxes(&image)));
            println!("secondary {name}: {}", faces(secondary_offer_faces(&image)));
            let buttons: Vec<_> = finish_buttons(&image, scale)
                .into_iter()
                .map(|found| point(Some(found)))
                .collect();
            println!("buttons {name}: [{}]", buttons.join(", "));
            for (seat, (sign_face, pending)) in &seats {
                println!(
                    "sign {seat} {name}: gold {} focus {}",
                    point(annotation(&image, *sign_face, scale, GOLD, true)),
                    point(annotation(&image, *sign_face, scale, FOCUS, true)),
                );
                for (index, face) in pending.iter().take(2).enumerate() {
                    println!(
                        "demote {seat} {name} face {index}: gold {} focus {}",
                        point(demotion_action(&image, *face, scale, GOLD)),
                        point(demotion_action(&image, *face, scale, FOCUS)),
                    );
                }
                if card_boxes(&image).is_some() {
                    let [lineup, minors] =
                        face_down_differences(&image, (width, height), seat).unwrap();
                    println!("face-down {seat} {name}: [{lineup:?}, {minors:?}]");
                }
            }
        }
        for seat in ["sf", "ny"] {
            let initial = open(&directory.join(format!("{seat}-demotion-initial.png")));
            let settled = open(&directory.join(format!("{seat}-demotion-settled.png")));
            let region = (
                i64::from(width) / 14,
                i64::from(height) / 8,
                i64::from(width) - i64::from(width) / 14,
                i64::from(height) - i64::from(height) / 10,
            );
            println!(
                "motion {size} {seat}: {}",
                truth(changed(&initial, &settled, region))
            );
        }
        let rest = open(&directory.join("sf-recovery.png"));
        let help = open(&directory.join("sf-recovered-scorecard.png"));
        let face = card_boxes(&rest).unwrap()[0];
        println!(
            "scorecard {size} action: {}",
            point(demotion_action(&help, face, scale, GOLD))
        );
        let left = face.right + round(14.0 * scale);
        for (colour, top) in [(PAPER, 18.0), ([237, 220, 186], 70.0)] {
            let rows = face.bottom + round(top * scale)..face.bottom + round((top + 20.0) * scale);
            let found = rows.into_iter().any(|y| {
                !row_runs(
                    &help,
                    y,
                    colour,
                    round(140.0 * scale),
                    Some((left, left + round(412.0 * scale))),
                )
                .is_empty()
            });
            println!("scorecard {size} row {top}: {}", truth(found));
        }
        let kept: Vec<_> = secondary_offer_faces(&rest)
            .unwrap()
            .into_iter()
            .map(|o| truth(!changed(&rest, &help, (o.left, o.top, o.right, o.bottom))))
            .collect();
        println!("scorecard {size} faces kept: [{}]", kept.join(", "));
    }
}
