//! Which game a `--replay-from` run without `--executable` launches. Python's pinch-hit
//! route built this checkout and refused evidence recorded with another game;
//! Python's game one launched the game its evidence retained. A stand-in `cargo` on
//! `PATH` builds the "other game", so this test changes the process's environment and
//! has a test binary to itself.
use baseball_tools::{
    buy_round::{self, Replay},
    game_one, pinch_hit,
};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};
use unfolded_dev_tools::digest;

fn replay() -> Replay<'static> {
    Replay {
        launcher: "the replay test",
        prefix: "replay-",
        label: "Replay evidence",
        executable: None,
        assets: None,
    }
}

#[test]
fn a_pinch_hit_replay_builds_and_refuses_another_game_where_game_one_reuses_it() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let built = root.join("built-game");
    fs::write(&built, b"the game this checkout builds").unwrap();
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let artifact = format!(
        r#"{{"reason":"compiler-artifact","target":{{"name":"baseball-highlights-unfolded"}},"executable":"{}"}}"#,
        built.display()
    );
    fs::write(bin.join("cargo"), format!("#!/bin/sh\necho '{artifact}'\n")).unwrap();
    fs::set_permissions(bin.join("cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    let manifest = root.join("SHA256SUMS");
    fs::write(&manifest, b"art manifest").unwrap();
    let earlier = root.join("earlier");
    fs::create_dir(&earlier).unwrap();
    let retained = earlier.join("baseball-highlights-unfolded");
    fs::write(&retained, b"the game the earlier run retained").unwrap();
    let recorded = |game: &Path| format!("{}  {}\n", digest(game).unwrap(), game.display());
    let inputs = recorded(&retained) + &recorded(&manifest);
    fs::write(earlier.join("inputs.sha256"), inputs).unwrap();
    let evidence = root.join("evidence");
    fs::create_dir(&evidence).unwrap();
    // SAFETY: this binary's only test, so no other thread reads the environment.
    unsafe {
        let path = std::env::var("PATH").unwrap();
        std::env::set_var("PATH", format!("{}:{path}", bin.display()));
        std::env::set_var("TMPDIR", &evidence);
    }

    let refused = buy_round::replay_here(
        replay(),
        pinch_hit::inputs(&manifest, Some(&earlier)),
        |_| panic!("the replay should be refused before it starts"),
    )
    .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Replay evidence requires the binary and asset manifest used by the full PH run"
    );

    let mut launched = None;
    buy_round::replay_here(
        replay(),
        game_one::inputs(&manifest, Some(&earlier)),
        |run| {
            launched = Some(fs::read(run.executable)?);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        launched.as_deref(),
        Some(&b"the game the earlier run retained"[..])
    );
}
