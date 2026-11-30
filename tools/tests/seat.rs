//! The manager-seat client over a child's standard input and output, against scripted
//! seats. The transcript lines are what Python's `json.dumps` wrote for the same
//! replies in `scripts/native_game_two.py`'s `manager`.
use baseball_tools::seat::{ManagerSeat, Target, Transcript};
use std::{fs, path::Path, process::Command};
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
