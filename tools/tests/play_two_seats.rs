//! `scripts/play-two-seats` against a scripted xdotool and game on `PATH`: the launches,
//! titles, window placement, exit statuses and cleanup.
//!
//! Every test holds [`scripts`] while it runs anything, since the fakes are scripts it
//! writes and the tool then runs.

use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// Hold this from writing an executable until it has run. A process forked by another
/// test thread while a script is still open for writing would make running it fail with
/// "Text file busy".
fn scripts() -> MutexGuard<'static, ()> {
    static SCRIPTS: Mutex<()> = Mutex::new(());
    SCRIPTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Logs every call and answers `getdisplaygeometry` and a seat's window search.
const XDOTOOL: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE/xdotool.log"
case "$1" in
getdisplaygeometry) cat "$FAKE/geometry" ;;
search)
    pid=$(printf '%s\n' "$*" | sed 's/.*--pid \([0-9]*\).*/\1/')
    for seat in sf ny; do
        if [ "$(cat "$FAKE/pid-$seat" 2>/dev/null)" = "$pid" ]; then
            [ -e "$FAKE/hidden-$seat" ] && exit 1
            [ "$seat" = sf ] && echo 100 || echo 200
            exit 0
        fi
    done
    exit 1 ;;
esac
"#;

/// Records its arguments and environment, then exits after `$FAKE/life` seconds
/// with the status in `$FAKE/exit-SEAT`.
const GAME: &str = r#"#!/bin/sh
save=$2
previous=
for arg do
    if [ "$previous" = --seat ]; then
        seat=$arg
        break
    fi
    previous=$arg
done
[ -n "$seat" ] || exit 4
if [ "$seat" = sf ] && [ ! -e "$save" ]; then
    printf 'fake game one\n' > "$save"
fi
[ -f "$save" ] || exit 4
echo $$ > "$FAKE/pid-$seat"
printf '%s\n' "$@" > "$FAKE/$seat.args"
printf '%s %s\n' "${RUST_LOG-unset}" "${WAYLAND_DISPLAY-unset}" > "$FAKE/$seat.env"
echo "$seat game started"
sleep "$(cat "$FAKE/life")"
exit "$(cat "$FAKE/exit-$seat" 2>/dev/null || echo 0)"
"#;

struct Fake {
    dir: tempfile::TempDir,
    /// Held from writing the scripts until the last run of them ends.
    _scripts: MutexGuard<'static, ()>,
}

impl Fake {
    fn new(geometry: &str) -> Self {
        let held = scripts();
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        for (path, text) in [
            (bin.join("xdotool"), XDOTOOL),
            (dir.path().join("game"), GAME),
        ] {
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(dir.path().join("geometry"), format!("{geometry}\n")).unwrap();
        fs::write(dir.path().join("life"), "1\n").unwrap();
        Self {
            dir,
            _scripts: held,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_baseball-tools"));
        command
            .arg("play-two-seats")
            .args(args)
            .env("FAKE", self.dir.path())
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.path("bin").display(),
                    std::env::var("PATH").unwrap()
                ),
            )
            .env_remove("RUST_LOG")
            .env("WAYLAND_DISPLAY", "wayland-7");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// The xdotool calls, with a seat's repeated window searches made into one.
    fn calls(&self) -> Vec<String> {
        let mut calls: Vec<String> = self
            .read("xdotool.log")
            .lines()
            .map(str::to_owned)
            .collect();
        calls.dedup();
        calls
    }

    fn pid(&self, seat: &str) -> String {
        self.read(&format!("pid-{seat}")).trim().to_owned()
    }

    fn search(&self, seat: &str) -> String {
        format!(
            "search --onlyvisible --all --limit 1 --pid {} --name ^Baseball Highlights",
            self.pid(seat)
        )
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// The seat-log directory the run printed.
fn seat_logs(stdout: &str) -> PathBuf {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("Seat logs: "))
        .map(PathBuf::from)
        .unwrap()
}

#[test]
fn both_seats_open_on_the_recorded_start_with_distinct_titles_side_by_side() {
    let fake = Fake::new("4096 2304");
    let game = fake.path("game");
    let output = fake.run(&[
        "--executable",
        game.to_str().unwrap(),
        "--assets",
        "relative/cards",
    ]);

    let stdout = text(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let logs = seat_logs(&stdout);
    let save = logs.join("series.json");
    assert!(
        logs.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("baseball-playthrough.")
    );
    assert_eq!(
        stdout,
        format!(
            "Game executable: {}\nShared save: {}\nSeat logs: {}\n\
             Both seats are open. SF window 100, NY window 200.\n",
            game.display(),
            save.display(),
            logs.display()
        )
    );
    assert_eq!(
        fs::read(&save).unwrap(),
        fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/expert-game-two-start.json")
        )
        .unwrap()
    );
    for seat in ["sf", "ny"] {
        assert_eq!(
            fake.read(&format!("{seat}.args")),
            format!(
                "--save\n{}\n--review-buy-round\n--seat\n{seat}\n--assets\nrelative/cards\n",
                save.display()
            )
        );
        assert_eq!(fake.read(&format!("{seat}.env")), "unset wayland-7\n");
        assert_eq!(
            fs::read_to_string(logs.join(format!("{seat}.log"))).unwrap(),
            format!("{seat} game started\n")
        );
    }
    assert_eq!(
        fake.calls(),
        [
            "getdisplaygeometry".to_owned(),
            fake.search("sf"),
            "set_window --name Baseball Highlights / SF 100".to_owned(),
            fake.search("ny"),
            "set_window --name Baseball Highlights / NY 200".to_owned(),
            "windowsize 100 1920 1080".to_owned(),
            "windowmove 100 40 60".to_owned(),
            "windowsize 200 1920 1080".to_owned(),
            "windowmove 200 2010 60".to_owned(),
            "windowraise 100".to_owned(),
            "windowraise 200".to_owned(),
        ]
    );
}

#[test]
fn game_one_seeds_the_first_seat_and_prints_a_shared_resume_command() {
    let fake = Fake::new("2680 880");
    let game = fake.path("game");
    let cards = fake.path("owner's card collection");
    let output = fake.run(&[
        "--game-one",
        "--seed",
        "53",
        "--executable",
        game.to_str().unwrap(),
        "--assets",
        cards.to_str().unwrap(),
    ]);

    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    let save = seat_logs(&stdout).join("series.json");
    assert_eq!(fs::read_to_string(&save).unwrap(), "fake game one\n");
    assert_eq!(
        fake.read("sf.args"),
        format!(
            "--save\n{}\n--seed\n53\n--seat\nsf\n--assets\n{}\n",
            save.display(),
            cards.display()
        )
    );
    assert_eq!(
        fake.read("ny.args"),
        format!(
            "--save\n{}\n--seat\nny\n--assets\n{}\n",
            save.display(),
            cards.display()
        )
    );
    assert!(
        stdout.lines().any(|line| {
            line.starts_with("Resume: ") && line.ends_with(&format!(
            " --game-one --save '{}' --executable '{}' --assets '{}/owner'\\''s card collection'",
            save.display(), game.display(), fake.dir.path().display()
        ))
        }),
        "{stdout}"
    );
    assert!(stdout.contains("Both seats are open. SF window 100, NY window 200."));
}

#[test]
fn game_one_reopens_both_seats_without_redealing() {
    let fake = Fake::new("1280 800");
    let save = fake.path("existing series.json");
    fs::write(&save, "committed position").unwrap();
    let output = fake.run(&[
        "--game-one",
        "--save",
        save.to_str().unwrap(),
        "--executable",
        fake.path("game").to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    for seat in ["sf", "ny"] {
        assert_eq!(
            fake.read(&format!("{seat}.args")),
            format!("--save\n{}\n--seat\n{seat}\n", save.display())
        );
    }
    assert_eq!(fs::read_to_string(&save).unwrap(), "committed position");
}

#[test]
fn a_seed_requires_game_one_and_a_fresh_save() {
    let fake = Fake::new("1280 800");
    for args in [
        &["--seed", "53"][..],
        &["--game-one", "--seed", "53", "--save", "series.json"][..],
    ] {
        let output = fake.run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(!fake.path("xdotool.log").exists(), "{args:?}");
    }
}

#[test]
fn smaller_displays_leave_the_window_sizes_alone() {
    for (geometry, placed) in [
        (
            "2680 880",
            &["windowmove 100 30 50", "windowmove 200 1350 50"][..],
        ),
        (
            "4000 1159",
            &["windowmove 100 30 50", "windowmove 200 1350 50"],
        ),
        ("4000 879", &[]),
        ("2679 2000", &[]),
    ] {
        let fake = Fake::new(geometry);
        let save = fake.path("series.json");
        fs::write(&save, "{}").unwrap();
        let output = fake.run(&[
            "--executable",
            fake.path("game").to_str().unwrap(),
            "--save",
            save.to_str().unwrap(),
        ]);

        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        let stdout = text(&output.stdout);
        assert!(stdout.contains(&format!("Shared save: {}\n", save.display())));
        assert!(!seat_logs(&stdout).join("series.json").exists());
        assert_eq!(
            fake.read("sf.args"),
            format!(
                "--save\n{}\n--review-buy-round\n--seat\nsf\n",
                save.display()
            )
        );
        let calls = fake.calls();
        assert_eq!(calls[5..calls.len() - 2], *placed, "{geometry}");
        assert_eq!(
            calls[calls.len() - 2..],
            ["windowraise 100", "windowraise 200"]
        );
    }
}

#[test]
fn a_seat_that_exits_with_an_error_fails_with_its_log() {
    let fake = Fake::new("1280 800");
    fs::write(fake.path("exit-ny"), "3\n").unwrap();
    let output = fake.run(&["--executable", fake.path("game").to_str().unwrap()]);

    assert_eq!(output.status.code(), Some(1));
    let logs = seat_logs(&text(&output.stdout));
    assert_eq!(
        text(&output.stderr),
        format!(
            "The NY seat exited. See {}\n",
            logs.join("ny.log").display()
        )
    );
}

#[test]
fn a_seat_whose_window_never_appears_fails_with_its_log() {
    let fake = Fake::new("1280 800");
    fs::write(fake.path("hidden-sf"), "").unwrap();
    fs::write(fake.path("life"), "0\n").unwrap();
    let output = fake.run(&["--executable", fake.path("game").to_str().unwrap()]);

    assert_eq!(output.status.code(), Some(1));
    let logs = seat_logs(&text(&output.stdout));
    assert_eq!(
        text(&output.stderr),
        format!(
            "The SF seat did not open. See {}\n",
            logs.join("sf.log").display()
        )
    );
    assert!(!fake.path("ny.args").exists());
}

#[test]
fn an_interrupt_ends_both_seats_and_exits_130() {
    let fake = Fake::new("1280 800");
    fs::write(fake.path("life"), "60\n").unwrap();
    let mut tool = fake
        .command(&["--executable", fake.path("game").to_str().unwrap()])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(tool.stdout.take().unwrap()).lines();
    while !lines
        .next()
        .unwrap()
        .unwrap()
        .starts_with("Both seats are open.")
    {}
    let pids = [fake.pid("sf"), fake.pid("ny")];

    Command::new("kill")
        .args(["-TERM", &tool.id().to_string()])
        .status()
        .unwrap();
    let status = tool.wait().unwrap();

    assert_eq!(status.code(), Some(130));
    let deadline = Instant::now() + Duration::from_secs(5);
    while pids.iter().any(|pid| Path::new("/proc").join(pid).exists()) {
        assert!(Instant::now() < deadline, "a seat outlived the interrupt");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn missing_inputs_are_refused_before_anything_launches() {
    let fake = Fake::new("1280 800");
    let plain = fake.path("geometry");
    let directory = fake.path("bin");
    for (args, message) in [
        (
            vec!["--save", directory.to_str().unwrap()],
            format!(
                "Expected an existing series file at {}\n",
                directory.display()
            ),
        ),
        (
            vec!["--executable", plain.to_str().unwrap()],
            format!("Expected a game executable at {}\n", plain.display()),
        ),
        (
            vec!["--executable", directory.to_str().unwrap()],
            format!("Expected a game executable at {}\n", directory.display()),
        ),
    ] {
        let output = fake.run(&args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(text(&output.stderr), message, "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
    let output = fake.run(&["--save", fake.path("missing.json").to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("missing.json"));
}

#[test]
fn without_xdotool_it_says_to_install_it() {
    let _scripts = scripts();
    let empty = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("play-two-seats")
        .env("PATH", empty.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stderr),
        "Install xdotool to launch and arrange both seats.\n"
    );
}

#[test]
fn the_two_seat_launcher_does_not_accept_a_seat_override() {
    let _scripts = scripts();
    let output = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .args(["play-two-seats", "--seat", "sf"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("unexpected argument '--seat'"));
}
