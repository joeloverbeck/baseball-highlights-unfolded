//! Each route takes the Python route's flags and refuses anything else before it
//! builds, launches or writes evidence, with argparse's exit status 2.
use std::process::Command;

#[test]
fn the_xvfb_wrapper_rejects_malformed_screen_sizes_before_launching() {
    let wrapper = concat!(env!("CARGO_MANIFEST_DIR"), "/../scripts/with-xvfb");
    for (size, command) in [
        ("1280", "800"),
        ("1280X800", "/bin/true"),
        ("1280x800x24", "/bin/true"),
        ("1280x0", "/bin/true"),
    ] {
        let output = Command::new("/bin/sh")
            .args([wrapper, "1s", size, command])
            .env("PATH", "")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{size}: {stderr}");
        assert_eq!(
            stderr,
            "Screen size must be WIDTHxHEIGHT with positive decimal dimensions.\n"
        );
        assert!(output.stdout.is_empty());
    }
}

fn refuse(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(args)
        .env_remove("DISPLAY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{args:?}");
    assert!(output.stdout.is_empty(), "{args:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn order_takes_only_the_python_routes_flags() {
    assert!(refuse(&["order", "--size", "1080x720"]).contains("unexpected argument '--size'"));
    assert!(refuse(&["order", "--executable"]).contains("a value is required for '--executable"));
    assert!(refuse(&["order", "--seats-only", "extra"]).contains("unexpected argument 'extra'"));
}

#[test]
fn start_game_takes_only_the_python_routes_flags() {
    assert!(refuse(&["start-game", "--size", "1080x720"]).contains("unexpected argument '--size'"));
    assert!(refuse(&["start-game", "--assets"]).contains("a value is required for '--assets"));
    assert!(
        refuse(&["start-game", "--seats-only", "extra"]).contains("unexpected argument 'extra'")
    );
}

#[test]
fn without_a_display_the_start_game_route_says_how_to_launch() {
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["start-game", "--executable", "/bin/true"])
        .env_remove("DISPLAY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "Launch through scripts/native-buy-round --start-game to start the isolated display.\n"
    );
}

#[test]
fn market_takes_only_the_python_routes_flags() {
    assert!(refuse(&["market", "--seats-only"]).contains("unexpected argument '--seats-only'"));
    assert!(refuse(&["market", "--assets"]).contains("a value is required for '--assets"));
    assert!(refuse(&["market", "extra"]).contains("unexpected argument 'extra'"));
}

#[test]
fn game_two_takes_only_the_python_routes_flags() {
    assert!(refuse(&["game-two", "--seats-only"]).contains("unexpected argument '--seats-only'"));
    assert!(
        refuse(&["game-two", "--executable"]).contains("a value is required for '--executable")
    );
    assert!(
        refuse(&["game-two", "--assets", "x", "extra"]).contains("unexpected argument 'extra'")
    );
}

/// Python's game-two route names its evidence directory before it looks for the
/// display, as `native_game_two.main` did.
#[test]
fn without_a_display_game_two_names_its_evidence_then_says_how_to_launch() {
    let scratch = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["game-two", "--executable", "/bin/true"])
        .env_remove("DISPLAY")
        .env("TMPDIR", scratch.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let evidence = stdout
        .strip_prefix("Native game-two evidence in ")
        .and_then(|rest| rest.strip_suffix('\n'))
        .unwrap();
    let evidence = std::path::Path::new(evidence);
    assert!(evidence.is_dir() && evidence.starts_with(scratch.path()));
    let name = evidence.file_name().unwrap().to_str().unwrap();
    assert_eq!(name.len(), "baseball-native-game-two.".len() + 8, "{name}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "Launch through scripts/native-buy-round --game-two to start the isolated display.\n"
    );
}

#[test]
fn the_default_buy_round_takes_only_the_python_routes_flags() {
    assert!(refuse(&["buy-round", "--seats-only"]).contains("unexpected argument '--seats-only'"));
    assert!(
        refuse(&["buy-round", "--executable"]).contains("a value is required for '--executable")
    );
    assert!(refuse(&["buy-round", "extra"]).contains("unexpected argument 'extra'"));
}

#[test]
fn the_default_buy_round_help_closes_with_the_python_routes_epilog() {
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["buy-round", "--help"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8(output.stdout).unwrap().ends_with(
        "\nUse scripts/native-buy-round --game-two to replay the opening on both interfaces.\n"
    ));
}

#[test]
fn signing_takes_only_the_python_routes_flags() {
    assert!(refuse(&["signing", "--seats-only"]).contains("unexpected argument '--seats-only'"));
    assert!(refuse(&["signing", "--executable"]).contains("a value is required for '--executable"));
    assert!(refuse(&["signing", "extra"]).contains("unexpected argument 'extra'"));
}

#[test]
fn full_market_takes_only_the_python_routes_flags() {
    let audit = ["--assets", "a", "--printed-audit", "p", "--provenance", "v"];
    let route = |extra: &[&[&str]]| refuse(&[&["full-market"][..], &extra.concat()].concat());
    assert!(route(&[&audit[2..]]).contains("--assets <ASSETS>"));
    assert!(route(&[&audit[..4]]).contains("--provenance <PROVENANCE>"));
    assert!(route(&[&audit, &["--seats-only"]]).contains("unexpected argument '--seats-only'"));
    assert!(route(&[&audit, &["--smoke", "extra"]]).contains("unexpected argument 'extra'"));
}

#[test]
fn names_takes_only_the_python_routes_flags() {
    assert!(refuse(&["names", "--smoke"]).contains("unexpected argument '--smoke'"));
    assert!(refuse(&["names", "--assets"]).contains("a value is required for '--assets"));
    assert!(refuse(&["names", "extra"]).contains("unexpected argument 'extra'"));
}

#[test]
fn the_camera_takes_a_binary_and_a_collection() {
    assert!(
        refuse(&["camera", "--executable", "x"]).contains("unexpected argument '--executable'")
    );
}

#[test]
fn glove_takes_a_collection_and_an_executable_or_binary() {
    assert!(refuse(&["glove", "--seats-only"]).contains("unexpected argument '--seats-only'"));
    assert!(refuse(&["glove", "--binary"]).contains("a value is required for '--executable"));
    assert!(refuse(&["glove", "--assets"]).contains("a value is required for '--assets"));
}

/// Python's Glove route names its evidence before it looks for the display.
#[test]
fn without_a_display_the_glove_route_says_how_to_launch() {
    let scratch = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["glove", "--binary", "/bin/true"])
        .env_remove("DISPLAY")
        .env("TMPDIR", scratch.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let evidence = stdout
        .strip_prefix("Native Glove evidence in ")
        .and_then(|rest| rest.strip_suffix('\n'))
        .unwrap();
    let prefix = scratch.path().join("baseball-native-glove.");
    assert!(
        evidence.starts_with(&*prefix.to_string_lossy()),
        "{evidence}"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "Launch through scripts/native-glove to start the isolated display.\n"
    );
}

#[test]
fn the_stadium_takes_a_binary_and_a_collection() {
    assert!(
        refuse(&["stadium", "--executable", "x"]).contains("unexpected argument '--executable'")
    );
    assert!(refuse(&["stadium", "--binary"]).contains("a value is required for '--binary"));
    assert!(refuse(&["stadium", "extra"]).contains("unexpected argument 'extra'"));
}

/// Python's stadium route names its evidence before it looks for the display.
#[test]
fn without_a_display_the_stadium_names_its_evidence_and_says_how_to_launch() {
    let scratch = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["stadium", "--binary", "/bin/true"])
        .env_remove("DISPLAY")
        .env("TMPDIR", scratch.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let evidence = stdout
        .strip_prefix("Stadium evidence in ")
        .and_then(|rest| rest.strip_suffix('\n'))
        .unwrap();
    let prefix = scratch.path().join("baseball-native-stadium.");
    assert!(
        evidence.starts_with(&*prefix.to_string_lossy()),
        "{evidence}"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "Launch through scripts/native-stadium to start the isolated display.\n"
    );
}

/// Game one takes Python's flags: one focused case at most, `--size` and
/// `--replay-from`.
#[test]
fn game_one_takes_the_python_routes_flags() {
    assert!(
        refuse(&["game-one", "--opening", "--size", "1080x721"])
            .contains("invalid value '1080x721' for '--size <SIZE>'")
    );
    assert!(
        refuse(&["game-one", "--opening", "--save-case", "tie"]).contains("cannot be used with")
    );
    assert!(
        refuse(&["game-one", "--save-case", "draw"])
            .contains("[possible values: decline, lineup, on-deck, tie]")
    );
    assert!(refuse(&["game-one", "--extra-inning", "--opening"]).contains("cannot be used with"));
    assert!(
        refuse(&["game-one", "--extra-inning", "--save-case", "tie"])
            .contains("cannot be used with")
    );
    for other in [
        &["--opening"][..],
        &["--save-case", "tie"],
        &["--extra-inning"],
    ] {
        let message = refuse(&[&["game-one", "--long-extra-inning", "finish"][..], other].concat());
        assert!(message.contains("cannot be used with"), "{message}");
    }
    assert!(
        refuse(&["game-one", "--long-extra-inning", "draw"])
            .contains("[possible values: recycle, pinch-hit, finish]")
    );
    for earned in ["--earned-buy-round", "--earned-buy-round-after-extras"] {
        for other in [
            &["--opening"][..],
            &["--save-case", "tie"],
            &["--extra-inning"],
            &["--long-extra-inning", "finish"],
        ] {
            let message = refuse(&[&["game-one", earned][..], other].concat());
            assert!(message.contains("cannot be used with"), "{message}");
        }
        let sizes = ["--size", "1080x720", "--size", "3440x1440"];
        let repeated = refuse(&[&["game-one", earned][..], &sizes].concat());
        assert!(
            repeated.contains(
                "Repeat --size only with --opening or --save-case, without --replay-from"
            ),
            "{repeated}"
        );
    }
    let both = [
        "game-one",
        "--earned-buy-round",
        "--earned-buy-round-after-extras",
    ];
    assert!(refuse(&both).contains("cannot be used with"));
    for unfocused in [&["--size", "1080x720"][..], &["--replay-from", "x"]] {
        let message = refuse(&[&["game-one"][..], unfocused].concat());
        assert!(
            message.contains("--size and --replay-from require a focused game-one case"),
            "{message}"
        );
    }
    let repeated = refuse(&[
        "game-one",
        "--save-case",
        "tie",
        "--size",
        "1080x720",
        "--size",
        "3440x1440",
        "--replay-from",
        "x",
    ]);
    assert!(
        repeated
            .contains("Repeat --size only with --opening or --save-case, without --replay-from"),
        "{repeated}"
    );
    // Python repeats a size only for --opening and --save-case.
    for case in [&["--extra-inning"][..], &["--long-extra-inning", "recycle"]] {
        let sizes = ["--size", "1080x720", "--size", "3440x1440"];
        let repeated = refuse(&[&["game-one"][..], case, &sizes].concat());
        assert!(
            repeated.contains(
                "Repeat --size only with --opening or --save-case, without --replay-from"
            ),
            "{repeated}"
        );
    }
    let repeated = refuse(&[
        "game-one",
        "--opening",
        "--size",
        "1080x720",
        "--size",
        "3440x1440",
        "--replay-from",
        "x",
    ]);
    assert!(
        repeated
            .contains("Repeat --size only with --opening or --save-case, without --replay-from"),
        "{repeated}"
    );
}

/// A repeated size counts once, so it is no repeat, and the route goes on to look
/// for its display.
#[test]
fn without_a_display_game_one_says_how_to_launch() {
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["game-one", "--opening", "--replay-from", "x"])
        .args(["--size", "1080x720", "--size", "1080x720"])
        .env_remove("DISPLAY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "Launch through scripts/native-buy-round --game-one to start the isolated display.\n"
    );
}

/// The full route, `--extra-inning`, `--long-extra-inning` and the earned Buy Rounds
/// with `--replay-from` or one size, and a repeated `--save-case` size are no argument errors.
#[test]
fn without_a_display_the_full_game_one_route_and_save_cases_say_how_to_launch() {
    let launch =
        "Launch through scripts/native-buy-round --game-one to start the isolated display.\n";
    for args in [
        &["game-one"][..],
        &["game-one", "--extra-inning", "--replay-from", "x"],
        &[
            "game-one",
            "--long-extra-inning",
            "finish",
            "--replay-from",
            "x",
        ],
        &[
            "game-one",
            "--long-extra-inning",
            "pinch-hit",
            "--size",
            "3840x2160",
        ],
        &["game-one", "--earned-buy-round", "--replay-from", "x"],
        &[
            "game-one",
            "--earned-buy-round-after-extras",
            "--size",
            "3440x1440",
        ],
        &[
            "game-one",
            "--save-case",
            "on-deck",
            "--size",
            "1080x720",
            "--size",
            "3840x2160",
        ],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
            .args(args)
            .env_remove("DISPLAY")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(String::from_utf8(output.stderr).unwrap(), launch);
    }
}

/// `--pinch-hit` takes `--assets`, `--executable` and `--replay-from EVIDENCE`.
#[test]
fn pinch_hit_takes_only_the_python_routes_flags() {
    assert!(refuse(&["pinch-hit", "--size", "1080x720"]).contains("unexpected argument '--size'"));
    assert!(
        refuse(&["pinch-hit", "--replay-from"])
            .contains("a value is required for '--replay-from <EVIDENCE>'")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args([
            "pinch-hit",
            "--replay-from",
            "x",
            "--executable",
            "/bin/true",
        ])
        .env_remove("DISPLAY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "Launch through scripts/native-buy-round --pinch-hit to start the isolated display.\n"
    );
}

#[test]
fn an_unknown_route_is_refused() {
    assert!(refuse(&["--game-one"]).contains("unexpected argument '--game-one'"));
}

/// The message a route given `extra` prints, before anything else, and its exit
/// status 1, when run without the display its launcher starts.
fn without_a_display(route: &str, extra: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args([route, "--executable", "/bin/true"])
        .args(extra)
        .env_remove("DISPLAY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{route}");
    assert!(output.stdout.is_empty(), "{route}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn without_a_display_each_route_says_how_to_launch() {
    for route in ["order", "market", "signing", "names", "runner-targets"] {
        assert_eq!(
            without_a_display(route, &[]),
            format!(
                "Launch through scripts/native-buy-round --{route} to start the isolated display.\n"
            )
        );
    }
}

#[test]
fn without_a_display_the_default_buy_round_says_how_to_launch() {
    assert_eq!(
        without_a_display("buy-round", &[]),
        "Launch through scripts/native-buy-round to start the isolated display.\n"
    );
}

#[test]
fn runner_targets_takes_only_the_python_routes_flags() {
    assert!(
        refuse(&["runner-targets", "--size", "1080x720"]).contains("unexpected argument '--size'")
    );
    assert!(refuse(&["runner-targets", "--assets"]).contains("a value is required for '--assets"));
    assert!(
        refuse(&["runner-targets", "--keyboard-only", "extra"])
            .contains("unexpected argument 'extra'")
    );
}

/// Python checks the display first with `--keyboard-only` too.
#[test]
fn without_a_display_the_keyboard_only_runner_targets_says_how_to_launch() {
    assert_eq!(
        without_a_display("runner-targets", &["--keyboard-only"]),
        "Launch through scripts/native-buy-round --runner-targets to start the isolated display.\n"
    );
}

/// argparse's long-option handling, which the Python routes had: a unique prefix
/// names its flag, an ambiguous one is refused, an exact name beats a longer flag it
/// begins, and a repeated option keeps its last value.
mod parsing {
    use baseball_tools::cli::Cli;
    use clap::{ArgMatches, CommandFactory, error::ErrorKind};

    fn game_one(args: &[&str]) -> Result<ArgMatches, clap::Error> {
        let line = ["baseball-tools", "game-one"].iter().chain(args);
        let matches = Cli::command().try_get_matches_from(line)?;
        Ok(matches.subcommand_matches("game-one").unwrap().clone())
    }

    #[test]
    fn a_unique_prefix_names_its_flag() {
        let matches = game_one(&["--ext"]).unwrap();
        assert!(matches.get_flag("extra_inning"));
        let late = game_one(&["--l", "finish"]).unwrap();
        assert!(late.contains_id("long_extra_inning"));
    }

    #[test]
    fn an_ambiguous_prefix_is_refused() {
        let error = game_one(&["--earned"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnknownArgument);
        assert_eq!(error.exit_code(), 2);
    }

    #[test]
    fn an_exact_name_beats_a_longer_flag_it_begins() {
        let matches = game_one(&["--earned-buy-round"]).unwrap();
        assert!(matches.get_flag("earned_buy_round"));
        assert!(!matches.get_flag("earned_buy_round_after_extras"));
    }

    #[test]
    fn a_repeated_option_keeps_its_last_value() {
        let matches = game_one(&["--save-case", "tie", "--save-case", "lineup"]).unwrap();
        assert_eq!(
            matches.get_one::<String>("save_case").map(String::as_str),
            Some("lineup")
        );
    }
}
