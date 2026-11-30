//! The stadium route's readings that are not named frame checks, on a retained
//! `scripts/native-stadium` evidence directory, for comparing Rust's verdicts with
//! Python's (#115, proof (c)). The named `stadium.*` checks are graded with
//! `scripts/frame-check` instead.
//!
//! `BASEBALL_STADIUM_EVIDENCE=DIR cargo test -p baseball-tools --test stadium_captures
//! -- --ignored --nocapture` prints a `reading` line for each capture of each size: the
//! park's colours after Pillow's shrink, `check_park`'s message, and the comparisons
//! against `at-rest.png` that need two frames, `check_visible_bases` and the anchored
//! area. Any later proof of a route that reuses these readings runs it the same way.
use baseball_tools::{
    checks::same_within,
    pillow::crop_resize,
    stadium::{anchored_area, check_park, check_visible_bases, geometry},
};
use std::{collections::HashSet, env, path::Path};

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
            let stadium_at = geometry(image.dimensions());
            let park = stadium_at.park;
            let name = capture.file_name().unwrap().to_string_lossy();
            let colours: HashSet<_> = crop_resize(&image, park, (32, 16))
                .pixels()
                .map(|pixel| pixel.0)
                .collect();
            let checked =
                check_park(&image, park).map_or_else(|error| error.to_string(), |()| "ok".into());
            let help = scratch.path().join("help.png");
            let bases = check_visible_bases(&rest, &image, park, stadium_at.scale, &help)
                .map_or_else(
                    |error| error.to_string().split(". See").next().unwrap().to_owned(),
                    |()| "ok".into(),
                );
            let fixed = same_within(&rest, &image, anchored_area(park));
            println!(
                "reading {size}/{name}: colours {} check_park {checked} bases {bases} static {}",
                colours.len(),
                if fixed { "True" } else { "False" },
            );
        }
    }
}
