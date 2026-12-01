//! The regulation and Visitor Save routes' closures and readings on retained
//! captures, for #115's proof (c): what no single named check covers. Each line is
//! what `scripts/native_game_one.py` computes for the same frame, so the two outputs
//! compare line by line.
//!
//! `GAME_ONE_EVIDENCE=DIR[:DIR…] cargo test -p baseball-tools --test
//! game_one_save_captures -- --ignored --nocapture` reads every PNG in the
//! regulation clients (`regulation/WxH`), the Save clients (`CASE/WxH`) and the fresh
//! desktop under each evidence directory, and prints lines starting `R `.
use baseball_tools::{
    buy_round::Team,
    checks::GOLD,
    game_one::{
        ExtraDesk, check_home_marker, check_save_projections, extra_outlined, regulation_hand,
    },
    stadium::{action_span, check_park, geometry},
};
use image::RgbImage;
use std::path::{Path, PathBuf};

fn verdict(result: anyhow::Result<()>) -> String {
    result.map_or_else(|error| error.to_string(), |()| "ok".to_owned())
}

fn pngs(directory: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(directory)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    found.retain(|path| path.extension().is_some_and(|extension| extension == "png"));
    found.sort();
    found
}

fn open(path: &Path) -> RgbImage {
    image::open(path).unwrap().to_rgb8()
}

/// `regulation_desktop`'s hand closure for each hand size, its play closure for each
/// face, and `check_park`.
fn regulation(path: &Path, out: &mut Vec<String>) {
    let image = open(path);
    let stadium = geometry(image.dimensions());
    let hands: Vec<String> = (1..=6)
        .map(|count| regulation_hand(&image, count).unwrap_or("ok").to_owned())
        .collect();
    let plays: Vec<String> = stadium
        .hand_faces
        .iter()
        .map(|&face| {
            action_span(&image, face, stadium.scale, GOLD)
                .map_or("None".to_owned(), |(start, end)| {
                    format!("({start}, {end})")
                })
        })
        .collect();
    let park = verdict(check_park(&image, stadium.park));
    out.push(format!(
        "R {} hand {} play {} park {park}",
        path.display(),
        hands.join(","),
        plays.join(",")
    ));
}

/// `check_save_projections`, then `select_extra`'s closure and the Pinch hit reading.
fn visitor_save(path: &Path, out: &mut Vec<String>) {
    let image = open(path);
    let projections = verdict(check_save_projections(&image, 745.0));
    let desk = ExtraDesk::new(image.dimensions());
    let (x, y) = desk.commit();
    let commit = image.get_pixel(x as u32, y as u32).0 == [255, 197, 125];
    let (x, y) = desk.pinch_hit();
    let [r, g, b] = image.get_pixel(x as u32, y as u32).0;
    out.push(format!(
        "R {} projections {projections} outlined {:?} commit {commit} pinch ({r}, {g}, {b})",
        path.display(),
        extra_outlined(&image)
    ));
}

fn walk(root: &Path, out: &mut Vec<String>) {
    let fresh = root.join("fresh-desktop.png");
    if fresh.is_file() {
        let image = open(&fresh);
        for home in [Team::Sf, Team::Ny] {
            let marker = verdict(check_home_marker(&image, home, "Seed-0 fresh desktop"));
            out.push(format!(
                "R {} home {} {marker}",
                fresh.display(),
                home.name()
            ));
        }
    }
    for (case, read) in [
        ("regulation", regulation as fn(&Path, &mut Vec<String>)),
        ("decline", visitor_save),
        ("lineup", visitor_save),
        ("on-deck", visitor_save),
        ("tie", visitor_save),
    ] {
        let Ok(entries) = std::fs::read_dir(root.join(case)) else {
            continue;
        };
        let mut clients: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        clients.sort();
        for client in clients.into_iter().filter(|client| client.is_dir()) {
            for path in pngs(&client) {
                read(&path, out);
            }
        }
    }
}

#[test]
#[ignore = "reads retained evidence named by GAME_ONE_EVIDENCE"]
fn regulation_and_save_readings_on_retained_captures() {
    let evidence = std::env::var("GAME_ONE_EVIDENCE").expect("GAME_ONE_EVIDENCE");
    let mut out = Vec::new();
    for root in evidence.split(':') {
        walk(Path::new(root), &mut out);
    }
    println!("{}", out.join("\n"));
}
