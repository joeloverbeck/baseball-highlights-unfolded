//! The opening route's readings on retained captures, for #115's proof (c): what
//! `replay_desktop` requires of a frame it has already captured, which no single
//! named check covers. Each line is what `scripts/native_game_one.py` computes for
//! the same frame, so the two outputs compare line by line.
//!
//! `GAME_ONE_EVIDENCE=DIR[:DIR…] cargo test -p baseball-tools --test game_one_captures
//! -- --ignored --nocapture` reads every client directory (one holding
//! `opening-disabled.png`) under each evidence directory and prints lines starting
//! `R `.
use baseball_tools::{
    buy_round::Team,
    checks::{Part, same_within},
    game_one::{
        CHOSEN_OUTLINE, HOVER_DISABLED, ON_DECK_PRIVATE, OpeningDesk, SELECTION_KEPT,
        check_buy_help_fits, check_home_marker, check_price_badges, check_reading,
    },
};
use image::RgbImage;
use serde_json::json;
use std::path::{Path, PathBuf};

fn frame(client: &Path, name: &str) -> Option<RgbImage> {
    image::open(client.join(name))
        .ok()
        .map(|image| image.to_rgb8())
}

fn verdict(result: anyhow::Result<()>) -> String {
    result.map_or_else(|error| error.to_string(), |()| "ok".to_owned())
}

fn readings(client: &Path, out: &mut Vec<String>) {
    let mut say =
        |what: &str, value: String| out.push(format!("R {} {what}: {value}", client.display()));
    let Some(opening) = frame(client, "opening-disabled.png") else {
        return;
    };
    for home in [Team::Sf, Team::Ny] {
        let marker = check_home_marker(&opening, home, "N");
        say(&format!("home {}", home.name()), verdict(marker));
    }
    let desk = OpeningDesk::new(opening.dimensions());
    let read: [(&str, &str, Part); 4] = [
        ("hover-without-selection", "hover disabled", HOVER_DISABLED),
        ("opening-selected", "outline", CHOSEN_OUTLINE),
        ("selection-with-other-hover", "other hover", SELECTION_KEPT),
        ("other-on-deck-empty", "private", ON_DECK_PRIVATE),
    ];
    for (name, what, reading) in read {
        if let Some(image) = frame(client, &format!("{name}.png")) {
            say(what, verdict(check_reading(&image, reading)));
        }
    }
    if let Some(market) = frame(client, "lower-row-buy-help.png") {
        say("badges", verdict(check_price_badges(&market)));
    }
    let mut slots = Vec::new();
    for slot in 1..=6 {
        if let Some(shown) = frame(client, &format!("buy-help-slot-{slot}.png")) {
            for pinch_hitter in [false, true] {
                let player = json!({"name": "P", "pinch_hitter": pinch_hitter});
                let fits = verdict(check_buy_help_fits(&shown, &desk, slot, &player));
                say(&format!("slot {slot} PH {pinch_hitter}"), fits);
            }
            slots.push((slot, shown));
        }
    }
    if let Some(focused) = frame(client, "buy-help-keyboard.png") {
        for pinch_hitter in [false, true] {
            let player = json!({"name": "P", "pinch_hitter": pinch_hitter});
            let fits = verdict(check_buy_help_fits(&focused, &desk, 6, &player));
            say(&format!("keyboard PH {pinch_hitter}"), fits);
        }
        for (slot, shown) in &slots {
            let same = same_within(&focused, shown, desk.buy_help_rail());
            say(&format!("keyboard same as {slot}"), same.to_string());
        }
    }
}

fn clients(root: &Path, found: &mut Vec<PathBuf>) {
    if root.join("opening-disabled.png").is_file() {
        found.push(root.to_owned());
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    children.sort();
    for child in children.into_iter().filter(|child| child.is_dir()) {
        clients(&child, found);
    }
}

#[test]
#[ignore = "reads retained evidence named by GAME_ONE_EVIDENCE"]
fn opening_readings_on_retained_captures() {
    let evidence = std::env::var("GAME_ONE_EVIDENCE").expect("GAME_ONE_EVIDENCE");
    let mut found = Vec::new();
    for root in evidence.split(':') {
        clients(Path::new(root), &mut found);
    }
    let mut out = Vec::new();
    for client in found {
        readings(&client, &mut out);
    }
    println!("{}", out.join("\n"));
}
