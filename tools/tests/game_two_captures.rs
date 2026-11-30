//! Every frame reading of the `--game-two` route on a retained evidence directory,
//! for comparing Rust's verdicts with Python's (#115, proof (c)). Most are closures
//! in Python, over faces measured on an earlier frame, so they are not all named
//! frame checks.
//!
//! `BASEBALL_GAME_TWO_EVIDENCE=DIR cargo test -p baseball-tools --test
//! game_two_captures -- --ignored --nocapture` prints, for each capture at each size:
//! one `frame` line with the readings over the whole frame, then one `face` line
//! per face that the route measures on `02-sf-market.png`, `08-ny-market.png`,
//! `05-sf-eligible.png` and `10-ny-eligible.png`: help and Sign beside an offer and
//! Send to Minors beneath a demotion face.
use baseball_tools::{
    checks::{GOLD, first_failure, scale},
    game_two::{COMMITTED, field_frame_ready},
    glove::{HitBox, no_choices, pawn_at, selection_is},
    market::{Band, FaceBox, PAPER, annotation, card_boxes},
    order::{CHOOSER_READY, OBSERVER_READY},
    signing::{finish_buttons, secondary_offer_faces},
    stadium::{Geometry, action_span, check_park, faces_visible, geometry},
    start_game::{CLUB_PANEL, DUGOUT_FACES},
};
use image::RgbImage;
use std::{env, path::Path};

fn flag(value: bool) -> u8 {
    value.into()
}

fn point(found: Option<(i64, i64)>) -> String {
    found.map_or("-".to_owned(), |(x, y)| format!("{x},{y}"))
}

fn boxes(found: Option<Vec<FaceBox>>) -> String {
    found.map_or("-".to_owned(), |faces| {
        faces
            .iter()
            .map(|face| format!("{},{},{},{}", face.left, face.top, face.right, face.bottom))
            .collect::<Vec<_>>()
            .join(";")
    })
}

fn holds(parts: &[baseball_tools::checks::Part], image: &RgbImage) -> u8 {
    flag(first_failure(parts, image).is_none())
}

#[test]
#[ignore = "needs a retained --game-two evidence directory"]
fn retained_captures_print_the_routes_readings() {
    let evidence = env::var("BASEBALL_GAME_TWO_EVIDENCE").expect("BASEBALL_GAME_TWO_EVIDENCE");
    for size in ["1080x720", "3840x2160"] {
        let directory = Path::new(&evidence).join(size);
        let measured: Vec<(&str, Vec<FaceBox>)> = [
            "02-sf-market",
            "08-ny-market",
            "05-sf-eligible",
            "10-ny-eligible",
        ]
        .into_iter()
        .filter_map(|name| {
            let image = image::open(directory.join(format!("{name}.png"))).ok()?;
            Some((name, card_boxes(&image.to_rgb8())?))
        })
        .collect();
        let mut captures: Vec<_> = glob::glob(&format!("{}/*.png", directory.display()))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        captures.sort();
        for capture in captures {
            let image = image::open(&capture).unwrap().to_rgb8();
            let scale = scale(image.dimensions());
            let Geometry {
                scale: stadium_scale,
                park,
                hand_faces: hand,
            } = geometry(image.dimensions());
            let name = capture.file_name().unwrap().to_string_lossy();
            let visible: Vec<_> = (1..=6)
                .map(|count| flag(faces_visible(&image, &hand[..count], stadium_scale)).to_string())
                .collect();
            let spans: Vec<_> = hand
                .iter()
                .map(|&face| {
                    action_span(&image, face, stadium_scale, GOLD)
                        .map_or("-".to_owned(), |(start, end)| format!("{start},{end}"))
                })
                .collect();
            let finish: Vec<_> = finish_buttons(&image, scale)
                .into_iter()
                .map(|found| point(Some(found)))
                .collect();
            println!(
                "frame {size}/{name}: matchup {} dugouts {} observer {} chooser {} \
                 offers {} secondary {} finish {} selection {}{}{} no-choices {} pawn {} \
                 field {} committed {} park {} visible {} spans {}",
                holds(CLUB_PANEL, &image),
                holds(DUGOUT_FACES, &image),
                holds(OBSERVER_READY, &image),
                holds(CHOOSER_READY, &image),
                boxes(card_boxes(&image)),
                boxes(secondary_offer_faces(&image)),
                finish.join(";"),
                flag(selection_is(&image, None)),
                flag(selection_is(&image, Some(HitBox::BOTH[0]))),
                flag(selection_is(&image, Some(HitBox::BOTH[1]))),
                flag(no_choices(&image)),
                flag(pawn_at(&image, 1)),
                flag(field_frame_ready(&image)),
                holds(COMMITTED, &image),
                check_park(&image, park).map_or_else(|error| error.to_string(), |()| "ok".into()),
                visible.join(""),
                spans.join(";"),
            );
            for (source, faces) in &measured {
                for (index, &face) in faces.iter().enumerate() {
                    println!(
                        "face {size}/{name} {source} {}: help {} sign {} send {}",
                        index + 1,
                        point(annotation(&image, face, scale, PAPER, Band::HELP)),
                        point(annotation(&image, face, scale, GOLD, Band::ACTION)),
                        point(annotation(&image, face, scale, GOLD, Band::DEMOTION)),
                    );
                }
            }
        }
    }
}
