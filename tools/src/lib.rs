//! Baseball Highlights' native smoke harness (#115): build the ordinary game, run it
//! on an isolated X11 display, drive both manager seats and the desktop window,
//! capture frames and write the evidence directory.
//!
//! Expected geometry and appearance come from the Python route each port replaced and
//! from the accepted design reviews. Nothing here reads the game's layout,
//! presentation or tabletop code; the rules library only sets up seeded positions.
pub mod buy_round;
pub mod camera;
pub mod capture;
pub mod checks;
pub mod cli;
pub mod default_round;
pub mod delivery;
pub mod desktop;
pub mod frame_check;
pub mod full_market;
pub mod game_one;
pub mod game_two;
pub mod glove;
pub mod json;
pub mod market;
pub mod names;
pub mod order;
pub mod pillow;
pub mod pinch_hit;
pub mod pixels;
pub mod play_two_seats;
pub mod run;
pub mod runner_targets;
pub mod seat;
pub mod select;
pub mod signing;
pub mod source;
pub mod stadium;
pub mod staged_series;
pub mod start_game;
pub mod wait;
pub mod world_series;

pub use anyhow::{Context, Result, bail, ensure};
