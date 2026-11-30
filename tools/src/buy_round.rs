//! The Expert Buy Round that the `scripts/native-buy-round` routes open, and the save
//! reading they share: Python's `native_game_two.FIXTURE` and
//! `native_buy_round.position`.
use crate::source::root;
use anyhow::{Context, Result};
use serde_json::Value;
use std::{fs, path::Path, path::PathBuf};

/// The seeded start of game two's Buy Round, relative to the checkout.
pub const FIXTURE: &str = "tests/fixtures/expert-game-two-start.json";
/// The launch mode that opens the fixture's Buy Round.
pub const MODE: &[&str] = &["--review-buy-round"];
/// The window title of that mode.
pub const TITLE: &str = "Baseball Highlights / Expert Buy Round";

/// The fixture's path in this checkout.
pub fn fixture() -> PathBuf {
    root().join(FIXTURE)
}

/// The position a save holds, its `payload.position`.
pub fn position(save: &Path) -> Result<Value> {
    let mut record: Value = serde_json::from_slice(&fs::read(save)?)
        .with_context(|| format!("Cannot read the save {}", save.display()))?;
    Ok(record["payload"]["position"].take())
}
