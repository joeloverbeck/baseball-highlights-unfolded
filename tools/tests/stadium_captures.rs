//! The route's readings on a retained `scripts/native-stadium` evidence directory, for
//! comparing Rust's verdicts with Python's (#115, proof (c)). Most are closures over
//! one face in both routes, so they are not named frame checks.
//!
//! `BASEBALL_STADIUM_EVIDENCE=DIR cargo test -p baseball-tools --test stadium_captures
//! -- --ignored --nocapture` prints, for each capture of each size, the park's colours
//! after Pillow's shrink, the three named checks and `check_park`, the bases and the
//! static park against `at-rest.png`, and for each face its gold and focus outlines,
//! its gold and focus Play and the outline beneath it.
use baseball_tools::{
    checks::{GOLD, crop_resize, first_failure, same_within},
    market::FOCUS,
    stadium::{
        PARK, RENDERED, WAITING, action_span, check_park, check_visible_bases, layout, outline,
        outline_below,
    },
};
use std::{collections::HashSet, env, path::Path};

fn python_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

fn span(found: Option<(i64, i64)>) -> String {
    found.map_or("None".to_owned(), |(top, bottom)| {
        format!("({top}, {bottom})")
    })
}

#[test]
#[ignore = "needs a retained scripts/native-stadium evidence directory"]
fn retained_captures_print_the_routes_readings() {
    let evidence = env::var("BASEBALL_STADIUM_EVIDENCE").expect("BASEBALL_STADIUM_EVIDENCE");
    let scratch = tempfile::tempdir().unwrap();
    for size in ["1080x720", "1280x800", "3840x2160"] {
        let directory = Path::new(&evidence).join(size);
        let Ok(rest) = image::open(directory.join("at-rest.png")) else {
            continue;
        };
        let rest = rest.to_rgb8();
        let mut captures: Vec<_> = glob::glob(&format!("{}/*.png", directory.display()))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        captures.sort();
        for capture in captures {
            let image = image::open(&capture).unwrap().to_rgb8();
            let layout = layout(image.dimensions());
            let (s, park) = (layout.scale, layout.park);
            let name = capture.file_name().unwrap().to_string_lossy();
            let colours: HashSet<_> = crop_resize(&image, park, (32, 16))
                .pixels()
                .map(|pixel| pixel.0)
                .collect();
            let verdict = |parts| first_failure(parts, &image).unwrap_or("holds");
            let checked =
                check_park(&image, park).map_or_else(|error| error.to_string(), |()| "ok".into());
            let bases =
                check_visible_bases(&rest, &image, park, s, &scratch.path().join("help.png"))
                    .map_or_else(
                        |error| error.to_string().split(". See").next().unwrap().to_owned(),
                        |()| "ok".into(),
                    );
            let (left, top, right, bottom) = park;
            let fixed = (left + 2, top + 2, right - 2, (top + bottom) / 2);
            println!(
                "reading {size}/{name}: colours {} rendered {} waiting {} park {} \
                 check_park {checked} bases {bases} static {}",
                colours.len(),
                verdict(RENDERED),
                verdict(WAITING),
                verdict(PARK),
                python_bool(same_within(&rest, &image, fixed)),
            );
            for (index, &face) in layout.faces.iter().enumerate() {
                let play = action_span(&image, face, s, GOLD);
                let below = play
                    .and_then(|(top, _)| outline_below(&image, face, top))
                    .map_or("None".to_owned(), |y| y.to_string());
                println!(
                    "reading {size}/{name} face {}: hover {} focus {} play {} \
                     focused-play {} below {below}",
                    index + 1,
                    python_bool(outline(&image, face, s, GOLD)),
                    python_bool(outline(&image, face, s, FOCUS)),
                    span(play),
                    span(action_span(&image, face, s, FOCUS)),
                );
            }
        }
    }
}
