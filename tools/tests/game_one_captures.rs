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
    checks::{round, same_within, scale},
    game_one::{
        BACKGROUND, DISABLED, GOLD, OpeningDesk, PRICE, check_buy_help_fits, check_home_marker,
        outline_pixels,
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

fn colour(image: &RgbImage, (x, y): (i64, i64)) -> [u8; 3] {
    image.get_pixel(x as u32, y as u32).0
}

fn verdict(result: anyhow::Result<()>) -> String {
    result.map_or_else(|error| error.to_string(), |()| "ok".to_owned())
}

fn readings(client: &Path, out: &mut Vec<String>) {
    let mut say =
        |what: &str, value: String| out.push(format!("R {} {what}: {value}", client.display()));
    if let Some(opening) = frame(client, "opening-disabled.png") {
        for home in ["sf", "ny"] {
            say(
                &format!("home {home}"),
                verdict(check_home_marker(&opening, home, "N")),
            );
        }
    }
    let Some(any) = frame(client, "opening-disabled.png") else {
        return;
    };
    let size = any.dimensions();
    let desk = OpeningDesk::new(size);
    let set_on_deck = desk.footer(713, 669);
    let outline = desk.hand(815, 230);
    if let Some(read) = frame(client, "hover-without-selection.png") {
        say(
            "hover disabled",
            (colour(&read, set_on_deck) == DISABLED).to_string(),
        );
    }
    if let Some(selected) = frame(client, "opening-selected.png") {
        say("outline", (colour(&selected, outline) == GOLD).to_string());
    }
    if let Some(read) = frame(client, "selection-with-other-hover.png") {
        let held = colour(&read, outline) == GOLD && colour(&read, set_on_deck) == GOLD;
        say("other hover", held.to_string());
    }
    if let Some(market) = frame(client, "lower-row-buy-help.png") {
        let scale = scale(size);
        for badge_y in [111, 386] {
            let (start, row) = desk.buy_row(774, badge_y);
            let (end, _) = desk.buy_rail(818, badge_y);
            let last = (start..end)
                .filter(|&x| colour(&market, (x, row)) == PRICE)
                .max();
            let clear = last.is_some_and(|last| end - last - 1 >= round(12.0 * scale) - 1);
            say(&format!("badge {badge_y}"), clear.to_string());
        }
        let (price_left, _) = desk.buy_row(774, 386);
        let clear = outline_pixels(&market)
            .into_iter()
            .max()
            .map(|last| (price_left - last - 1 >= round(2.0 * scale) - 1).to_string());
        say("badge outline", clear.unwrap_or_else(|| "empty".to_owned()));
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
    if let Some(observer) = frame(client, "other-on-deck-empty.png") {
        let private = colour(&observer, desk.hand(470, 260)) == BACKGROUND;
        say("private", private.to_string());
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
