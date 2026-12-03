//! The manager-seat client over a child's standard input and output, against scripted
//! seats. The transcript lines are what Python's `json.dumps` wrote for the same
//! replies in `scripts/native_game_two.py`'s `manager`.
//! That Python file is readable at commit `ca9a65f`.
use baseball_tools::seat::{ManagerSeat, Target, Transcript, exact};
use serde_json::json;
use std::{
    fs,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use unfolded_seat_protocol::{Request, Status};

fn scripted(script: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", script]);
    command
}

const READY: &str = r#"printf '%s\n' '{"ok":true,"mode":"seat","status":"ready","label":"Café – 1.0","x":1.5e-7,"n":-0,"big":1e16,"f":2.50}'"#;

fn lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_exchange_is_written_to_the_transcript_as_python_wrote_it() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("manager-transcript.jsonl");
    let transcript = Transcript::create(&path).unwrap();
    let script = format!(
        r#"{READY}
read line; printf '%s\n' '{{"ok":true,"status":"observed","revision":3,"settled":true}}'
read line; printf '%s\n' '{{"ok":true,"status":"activated"}}'
read line; printf '%s\n' '{{"ok":true,"status":"bye"}}'"#
    );
    let log = scratch.path().join("sf-agent.log");

    let mut seat = ManagerSeat::open(scripted(&script), "sf", &log, &transcript).unwrap();
    let reply = seat
        .request(&Request::Observe {}, Status::Observed)
        .unwrap();
    seat.request(
        &Request::Activate {
            revision: 3,
            component: None,
            choice: Some("buy-first-sf".into()),
        },
        Status::Activated,
    )
    .unwrap();
    seat.quit().unwrap();

    assert_eq!(reply["revision"], 3);
    assert_eq!(
        lines(&path),
        [
            // Python escapes é and the en dash as backslash-u00e9 and backslash-u2013.
            &format!(
                r#"{{"seat": "sf", "request": null, "response": {{"ok": true, "mode": "seat", "status": "ready", "label": "Caf{0}u00e9 {0}u2013 1.0", "x": 1.5e-07, "n": 0, "big": 1e+16, "f": 2.5}}}}"#,
                '\\'
            ),
            r#"{"seat": "sf", "request": {"op": "observe"}, "response": {"ok": true, "status": "observed", "revision": 3, "settled": true}}"#,
            r#"{"seat": "sf", "request": {"op": "activate", "revision": 3, "choice": "buy-first-sf"}, "response": {"ok": true, "status": "activated"}}"#,
            r#"{"seat": "sf", "request": {"op": "quit"}, "response": {"ok": true, "status": "bye"}}"#,
        ]
    );
}

#[test]
fn an_unexpected_status_fails_with_the_seat_log_and_is_still_recorded() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("manager-transcript.jsonl");
    let transcript = Transcript::create(&path).unwrap();
    let script = format!(
        r#"{READY}
read line; printf '%s\n' '{{"ok":false,"status":"refused","error":"Outdated revision."}}'
sleep 30"#
    );
    let log = scratch.path().join("ny-agent.log");
    let mut seat = ManagerSeat::open(scripted(&script), "ny", &log, &transcript).unwrap();

    let error = seat
        .request(
            &Request::Activate {
                revision: 1,
                component: None,
                choice: Some("buy-first-ny".into()),
            },
            Status::Activated,
        )
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "ny manager seat expected activated, received refused. Outdated revision. See {} and {}",
            log.display(),
            path.display()
        )
    );
    assert!(lines(&path)[1].contains(r#""status": "refused""#));
}

#[test]
fn a_seat_that_stops_answering_names_its_log() {
    let scratch = tempfile::tempdir().unwrap();
    let transcript = Transcript::create(&scratch.path().join("t.jsonl")).unwrap();
    let log = scratch.path().join("sf-agent.log");
    let script = format!("{READY}\necho 'seat broke' >&2");
    let mut seat = ManagerSeat::open(scripted(&script), "sf", &log, &transcript).unwrap();

    let error = seat
        .request(&Request::Observe {}, Status::Observed)
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("sf manager seat stopped responding. See {}", log.display())
    );
    assert_eq!(fs::read_to_string(&log).unwrap(), "seat broke\n");
}

#[test]
fn a_seat_that_exits_uncleanly_after_quit_fails() {
    let scratch = tempfile::tempdir().unwrap();
    let transcript = Transcript::create(&scratch.path().join("t.jsonl")).unwrap();
    let log = scratch.path().join("sf-agent.log");
    let script = format!(
        r#"{READY}
read line; printf '%s\n' '{{"ok":true,"status":"bye"}}'; exit 3"#
    );
    let seat = ManagerSeat::open(scripted(&script), "sf", &log, &transcript).unwrap();

    let error = seat.quit().unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("sf manager seat failed at exit. See {}", log.display())
    );
}

#[test]
fn activate_refuses_a_control_that_is_off_screen_or_missing_without_pressing_it() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("manager-transcript.jsonl");
    let transcript = Transcript::create(&path).unwrap();
    let observed = r#"{"ok":true,"status":"observed","revision":4,"settled":true,"table":{"controls":[{"component":null,"choice":"start-game-two","on_screen":false},{"component":"open-dugout-sf","choice":null,"on_screen":true}]}}"#;
    let script = format!(
        "{READY}\nread line; printf '%s\\n' '{observed}'\nread line; printf '%s\\n' '{observed}'\nsleep 30"
    );
    let log = scratch.path().join("sf-agent.log");
    let mut seat = ManagerSeat::open(scripted(&script), "sf", &log, &transcript).unwrap();

    let off_screen = seat.activate(Target::Choice("start-game-two")).unwrap_err();
    // A choice of that name is no component of that name.
    let missing = seat
        .activate(Target::Component("start-game-two"))
        .unwrap_err();

    assert_eq!(
        off_screen.to_string(),
        "sf cannot reach choice start-game-two"
    );
    assert_eq!(
        missing.to_string(),
        "sf cannot reach component start-game-two"
    );
    // Each refusal observed and sent nothing else.
    let requests: Vec<_> = lines(&path)
        .iter()
        .skip(1)
        .map(|line| line.contains(r#""request": {"op": "observe"}"#))
        .collect();
    assert_eq!(requests, [true, true]);
}

#[test]
fn activate_refuses_when_the_first_control_of_that_name_is_off_screen() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("manager-transcript.jsonl");
    let transcript = Transcript::create(&path).unwrap();
    // Python's `activate` takes the first control named `pass`, then requires it on
    // screen; a later on-screen `pass` does not make it reachable.
    let observed = r#"{"ok":true,"status":"observed","revision":4,"settled":true,"table":{"controls":[{"component":null,"choice":"pass","on_screen":false},{"component":null,"choice":"pass","on_screen":true}]}}"#;
    let script = format!(
        r#"{READY}
read line; printf '%s\n' '{observed}'
read line; printf '%s\n' '{{"ok":true,"status":"activated","observation":{{}}}}'
sleep 30"#
    );
    let log = scratch.path().join("sf-agent.log");
    let mut seat = ManagerSeat::open(scripted(&script), "sf", &log, &transcript).unwrap();

    let error = seat.activate(Target::Choice("pass")).unwrap_err();

    assert_eq!(error.to_string(), "sf cannot reach choice pass");
    assert_eq!(lines(&path).len(), 2, "activate pressed the second control");
}

/// A seat that answers each request line with one of `answers`, then waits.
fn answering(answers: &[&str]) -> Command {
    let mut script = READY.to_owned();
    for answer in answers {
        script += &format!("\nread line; printf '%s\\n' '{answer}'");
    }
    scripted(&(script + "\nsleep 30"))
}

#[test]
fn refuse_accepts_a_refusal_that_gives_the_reason() {
    let scratch = tempfile::tempdir().unwrap();
    let transcript = Transcript::create(&scratch.path().join("t.jsonl")).unwrap();
    let log = scratch.path().join("sf-agent.log");
    let refused = r#"{"ok":false,"status":"refused","error":"Outdated revision."}"#;
    let mut seat = ManagerSeat::open(answering(&[refused]), "sf", &log, &transcript).unwrap();

    seat.refuse(2, "sign-5-28", "Outdated").unwrap();
}

#[test]
fn refuse_fails_on_a_refusal_for_another_reason_with_the_seats_words() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("t.jsonl");
    let transcript = Transcript::create(&path).unwrap();
    let log = scratch.path().join("sf-agent.log");
    let refused = r#"{"ok":false,"status":"refused","error":"Outdated revision."}"#;
    let mut seat = ManagerSeat::open(answering(&[refused]), "sf", &log, &transcript).unwrap();

    let error = seat.refuse(2, "demote-FA-1-1", "unavailable").unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "sf manager seat expected activated, received refused. Outdated revision. See {} and {}",
            log.display(),
            path.display()
        )
    );
}

#[test]
fn refuse_fails_when_the_seat_activates() {
    let scratch = tempfile::tempdir().unwrap();
    let transcript = Transcript::create(&scratch.path().join("t.jsonl")).unwrap();
    let log = scratch.path().join("sf-agent.log");
    let activated = r#"{"ok":true,"status":"activated"}"#;
    let mut seat = ManagerSeat::open(answering(&[activated]), "sf", &log, &transcript).unwrap();

    let error = seat.refuse(2, "sign-5-28", "Outdated").unwrap_err();

    assert_eq!(
        error.to_string(),
        "The manager incorrectly activated sign-5-28."
    );
}

#[test]
fn refuse_does_not_take_a_broken_answer_that_mentions_the_reason_for_a_refusal() {
    let scratch = tempfile::tempdir().unwrap();
    let transcript = Transcript::create(&scratch.path().join("t.jsonl")).unwrap();
    let log = scratch.path().join("sf-agent.log");
    // Python's `json.loads` raised a `ValueError`, which its `refuse` did not catch.
    let mut seat = ManagerSeat::open(
        answering(&["unavailable, not JSON"]),
        "sf",
        &log,
        &transcript,
    )
    .unwrap();

    let error = seat.refuse(2, "sign-5-28", "unavailable").unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "sf manager seat wrote \"unavailable, not JSON\". See {}",
            log.display()
        )
    );
}

#[test]
fn exact_takes_the_first_control_whose_component_and_choice_are_exactly_the_targets() {
    let reply = json!({"table": {"controls": [
        {"component": "inspect-slot-5", "choice": "sign-5-28", "on_screen": true},
        {"component": null, "choice": "sign-5-28", "on_screen": false},
    ]}});

    let found = exact(&reply, Target::Choice("sign-5-28")).unwrap();

    // Off screen still counts, unlike `named`.
    assert_eq!(found, Some(&reply["table"]["controls"][1]));
    assert_eq!(exact(&reply, Target::Choice("pass")).unwrap(), None);
}

#[test]
fn exact_does_not_read_the_choice_of_a_control_with_another_component() {
    // Python's `item["component"] == component and item["choice"] == choice`.
    let reply = json!({"table": {"controls": [
        {"component": "round-history"},
        {"component": null, "choice": "pass"},
    ]}});

    let found = exact(&reply, Target::Choice("pass")).unwrap();

    assert_eq!(found, Some(&reply["table"]["controls"][1]));
}

#[test]
fn exact_fails_where_python_subscripts_failed() {
    let no_choice = json!({"table": {"controls": [{"component": null}]}});
    let no_component = json!({"table": {"controls": [{"choice": "pass"}]}});
    let no_controls = json!({"table": {}});

    let errors = [&no_choice, &no_component, &no_controls].map(|reply| {
        exact(reply, Target::Choice("pass"))
            .unwrap_err()
            .to_string()
    });

    assert_eq!(
        errors,
        [
            "A control the seat listed has no choice",
            "A control the seat listed has no component",
            "The seat's reply lists no controls",
        ]
    );
}

#[test]
fn refusal_gives_the_refusals_own_words_for_a_route_to_read() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("t.jsonl");
    let transcript = Transcript::create(&path).unwrap();
    let log = scratch.path().join("sf-agent.log");
    // Glove's Python casefolded this text before looking for its reason.
    let refused = r#"{"ok":false,"status":"refused","error":"Named control is UNAVAILABLE."}"#;
    let mut seat = ManagerSeat::open(answering(&[refused]), "sf", &log, &transcript).unwrap();

    let refusal = seat.refusal(4, "commit-glove-target").unwrap();

    assert_eq!(
        refusal,
        format!(
            "sf manager seat expected activated, received refused. Named control is UNAVAILABLE. \
             See {} and {}",
            log.display(),
            path.display()
        )
    );
}

/// Python's `native_game_two.play`: inspect the card, then play it, both through the
/// route's own press, returning what the play returned.
#[test]
fn play_inspects_then_plays_through_the_routes_press() {
    let scratch = tempfile::tempdir().unwrap();
    let transcript = Transcript::create(&scratch.path().join("t.jsonl")).unwrap();
    let log = scratch.path().join("sf-agent.log");
    let mut seat = ManagerSeat::open(answering(&[]), "sf", &log, &transcript).unwrap();
    let mut pressed = Vec::new();

    let last = seat
        .play("ST-013", |_, target| {
            pressed.push(format!("{} {}", target.member(), target.name()));
            Ok(pressed.len())
        })
        .unwrap();

    assert_eq!(pressed, ["component inspect-ST-013", "choice play-ST-013"]);
    assert_eq!(last, 2);
}

fn process_is_dead(pid: u32, timeout: Duration) -> bool {
    let stat_path = Path::new("/proc").join(pid.to_string()).join("stat");
    let deadline = Instant::now() + timeout;
    loop {
        let dead = match fs::read_to_string(&stat_path) {
            Err(_) => true,
            Ok(stat) => stat
                .rsplit_once(')')
                .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
        };
        if dead {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_seat_that_exits_before_ready_names_its_log_and_retains_stderr() {
    let scratch = tempfile::tempdir().unwrap();
    let transcript = Transcript::create(&scratch.path().join("t.jsonl")).unwrap();
    let log = scratch.path().join("sf-agent.log");
    let script = "echo 'failed before ready' >&2; exit 2";

    let error = match ManagerSeat::open(scripted(script), "sf", &log, &transcript) {
        Ok(_) => panic!("expected open to fail when the seat exits before ready"),
        Err(error) => error,
    };

    assert_eq!(
        error.to_string(),
        format!("sf manager seat stopped responding. See {}", log.display())
    );
    assert_eq!(fs::read_to_string(&log).unwrap(), "failed before ready\n");
}

#[test]
fn open_timeout_names_the_log_retains_stderr_and_cleans_up_the_child() {
    let scratch = tempfile::tempdir().unwrap();
    let transcript = Transcript::create(&scratch.path().join("t.jsonl")).unwrap();
    let log = scratch.path().join("sf-agent.log");
    let pid_file = scratch.path().join("pid");
    let script = format!(
        "printf '%s\\n' \"$$\" > '{}'\necho 'stalled at startup' >&2\nsleep 30",
        pid_file.display()
    );

    let error = match ManagerSeat::open_with_timeout(
        scripted(&script),
        "sf",
        &log,
        &transcript,
        Duration::from_millis(250),
    ) {
        Ok(_) => panic!("expected open to time out"),
        Err(error) => error,
    };

    assert_eq!(
        error.to_string(),
        format!("sf manager seat stopped responding. See {}", log.display())
    );
    assert_eq!(fs::read_to_string(&log).unwrap(), "stalled at startup\n");
    let pid: u32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        !Path::new("/proc").join(pid.to_string()).exists(),
        "timed-out startup child {pid} was not reaped"
    );
}

#[test]
fn request_timeout_and_drop_clean_up_the_seat_process_group() {
    let scratch = tempfile::tempdir().unwrap();
    let transcript = Transcript::create(&scratch.path().join("t.jsonl")).unwrap();
    let log = scratch.path().join("ny-agent.log");
    let pid_file = scratch.path().join("pids");
    let script = format!(
        "sleep 30 </dev/null >/dev/null 2>&1 &\n\
         child=$!\n\
         printf '%s %s\\n' \"$$\" \"$child\" > '{}'\n\
         {READY}\n\
         read line\n\
         echo 'stalled on observe' >&2\n\
         sleep 30",
        pid_file.display()
    );
    let mut seat = ManagerSeat::open_with_timeout(
        scripted(&script),
        "ny",
        &log,
        &transcript,
        Duration::from_millis(250),
    )
    .unwrap();

    let error = seat
        .request(&Request::Observe {}, Status::Observed)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("ny manager seat stopped responding. See {}", log.display())
    );
    assert_eq!(fs::read_to_string(&log).unwrap(), "stalled on observe\n");

    let pids: Vec<u32> = fs::read_to_string(&pid_file)
        .unwrap()
        .split_whitespace()
        .map(|s| s.parse().unwrap())
        .collect();
    assert_eq!(pids.len(), 2);
    drop(seat);

    assert!(
        !Path::new("/proc").join(pids[0].to_string()).exists(),
        "direct child {} was not reaped on drop",
        pids[0]
    );
    assert!(
        process_is_dead(pids[1], Duration::from_secs(2)),
        "process-group descendant {} survived drop",
        pids[1]
    );
}

#[test]
fn startup_refusal_is_recorded_and_fails_with_seat_log_and_transcript() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("manager-transcript.jsonl");
    let transcript = Transcript::create(&path).unwrap();
    let log = scratch.path().join("sf-agent.log");
    let script = r#"printf '%s\n' '{"ok":false,"status":"refused","error":"Save missing."}'"#;

    let error = match ManagerSeat::open(scripted(script), "sf", &log, &transcript) {
        Ok(_) => panic!("expected refused startup to fail"),
        Err(error) => error,
    };

    assert_eq!(
        error.to_string(),
        format!(
            "sf manager seat expected ready, received refused. Save missing. See {} and {}",
            log.display(),
            path.display()
        )
    );
    assert_eq!(
        lines(&path),
        [
            r#"{"seat": "sf", "request": null, "response": {"ok": false, "status": "refused", "error": "Save missing."}}"#
        ]
    );
}

#[test]
fn unrecognised_json_status_is_recorded_and_fails_as_unexpected_status() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("manager-transcript.jsonl");
    let transcript = Transcript::create(&path).unwrap();
    let log = scratch.path().join("ny-agent.log");
    let mystery = r#"{"ok":true,"status":"mystery","error":"Unknown step."}"#;
    let mut seat = ManagerSeat::open(answering(&[mystery]), "ny", &log, &transcript).unwrap();

    let error = seat
        .request(&Request::Observe {}, Status::Observed)
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "ny manager seat expected observed, received mystery. Unknown step. See {} and {}",
            log.display(),
            path.display()
        )
    );
    assert!(lines(&path)[1].contains(r#""status": "mystery""#));
}
