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
    buy_round::Team,
    checks::{GOLD, scale},
    market::{FOCUS, FaceBox, annotation, card_boxes},
    signing::{
        demotion_action, face_down_differences, faces_kept, finish_buttons, moved, scorecard_rows,
        secondary_offer_faces,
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
        let scale = scale((width, height));
        let seat_faces = |team: Team| {
            let seat = team.name();
            let market = card_boxes(&open(&directory.join(format!("{seat}-market.png"))));
            let pending = card_boxes(&open(
                &directory.join(format!("{seat}-pending-demotion.png")),
            ));
            (team, (market.unwrap()[4], pending.unwrap()))
        };
        let seats = [seat_faces(Team::Sf), seat_faces(Team::Ny)];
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
            for &(team, (sign_face, ref pending)) in &seats {
                let seat = team.name();
                println!(
                    "sign {seat} {name}: gold {} focus {}",
                    point(annotation(&image, sign_face, scale, GOLD, true)),
                    point(annotation(&image, sign_face, scale, FOCUS, true)),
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
                        face_down_differences(&image, (width, height), team).unwrap();
                    println!("face-down {seat} {name}: [{lineup:?}, {minors:?}]");
                }
            }
        }
        for seat in ["sf", "ny"] {
            let initial = open(&directory.join(format!("{seat}-demotion-initial.png")));
            let settled = open(&directory.join(format!("{seat}-demotion-settled.png")));
            println!(
                "motion {size} {seat}: {}",
                truth(moved(&initial, &settled, (width, height)))
            );
        }
        let rest = open(&directory.join("sf-recovery.png"));
        let help = open(&directory.join("sf-recovered-scorecard.png"));
        let face = card_boxes(&rest).unwrap()[0];
        println!(
            "scorecard {size} action: {}",
            point(demotion_action(&help, face, scale, GOLD))
        );
        for (shown, top) in scorecard_rows(&help, face, scale)
            .into_iter()
            .zip([18.0, 70.0])
        {
            println!("scorecard {size} row {top}: {}", truth(shown));
        }
        let kept: Vec<_> = faces_kept(&rest, &help)
            .unwrap()
            .into_iter()
            .map(truth)
            .collect();
        println!("scorecard {size} faces kept: [{}]", kept.join(", "));
    }
}
