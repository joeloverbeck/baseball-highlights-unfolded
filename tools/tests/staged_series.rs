//! `scripts/stage-world-series DIRECTORY` (#306): the deterministic World Series trace
//! writes the named late-series saves the owner, the live runs and the native route open.
//! Each save reopens as an ordinary series save at the position its name promises. The
//! expected standings are the `ELEVEN_GAMES` trace's, pinned by #300 after the rules'
//! invariants: New York leads 4-3 after Game 7, 5-5 after Game 10, and wins Game 11.
use baseball_highlights_unfolded::{Game, GameOneEnd, Seat};
use std::{fs, path::Path, process::Command};

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

fn stage(directory: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("stage-world-series")
        .arg(directory)
        .output()
        .unwrap()
}

/// Wins in SF, NY order, counted from the recorded results.
fn wins(game: &Game) -> [u8; 2] {
    let results = game.observe(SF).results;
    [SF, NY].map(|seat| {
        results
            .iter()
            .filter(|result| result.winner == seat)
            .count() as u8
    })
}

fn reopen(directory: &Path, name: &str) -> Game {
    let game = Game::open_game_one(directory.join(name), None)
        .unwrap_or_else(|error| panic!("{name} reopens: {error}"));
    assert!(!game.created_on_open(), "{name} is a staged series");
    game
}

#[test]
fn the_trace_writes_each_named_late_series_save() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path().join("staged saves");
    let output = stage(&directory);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8(output.stdout).unwrap();

    // Between Games 7 and 8: the Buy Round is done and Game 8 waits to start.
    let game = reopen(&directory, "between-games-7-8.json");
    let view = game.observe(NY);
    assert_eq!(view.results.len(), 7);
    assert_eq!(wins(&game), [3, 4], "New York leads 4-3");
    assert_eq!(view.next_game.map(|next| next.standing.game), Some(8));

    // The Game 10 final, tied 5-5: one save for the owner, another for Codex, so the
    // two checkpoints never play the same file.
    for name in ["game-10-final.json", "codex-late-series.json"] {
        let game = reopen(&directory, name);
        let view = game.observe(SF);
        assert_eq!(
            view.standing.map(|standing| standing.game),
            Some(10),
            "{name}"
        );
        assert!(
            matches!(view.game_one_end, Some(GameOneEnd::Decided { .. })),
            "{name} shows Game 10's final Scorebook"
        );
        assert_eq!(view.results.len(), 10, "{name}");
        assert_eq!(wins(&game), [5, 5], "{name} is tied 5-5");
        assert!(view.next_game.is_none() && !view.series_over, "{name}");
    }

    // The deciding game has just started, both opening choices pending.
    let game = reopen(&directory, "game-11-start.json");
    let view = game.observe(SF);
    assert_eq!(view.standing.map(|standing| standing.game), Some(11));
    assert_eq!(view.opening_setup, Some([true, true]));
    assert_eq!(wins(&game), [5, 5]);

    // The finished series: New York takes Game 11 and the World Series 6-5.
    let game = reopen(&directory, "series-over.json");
    let view = game.observe(SF);
    assert!(view.series_over);
    assert_eq!(view.series_winner, Some(NY));
    assert_eq!(view.results.len(), 11);
    assert_eq!(wins(&game), [5, 6]);

    for name in [
        "between-games-7-8.json",
        "game-10-final.json",
        "codex-late-series.json",
        "game-11-start.json",
        "series-over.json",
    ] {
        assert!(
            printed.contains(&directory.join(name).display().to_string()),
            "the command names {name}: {printed}"
        );
    }
}

#[test]
fn staging_refuses_a_directory_that_already_holds_a_save() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let kept = directory.join("game-10-final.json");
    fs::write(&kept, "the owner's earlier checkpoint").unwrap();
    let output = stage(directory);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("game-10-final.json"), "{error}");
    assert_eq!(
        fs::read_to_string(&kept).unwrap(),
        "the owner's earlier checkpoint"
    );
    assert_eq!(
        fs::read_dir(directory).unwrap().count(),
        1,
        "nothing staged"
    );
}
