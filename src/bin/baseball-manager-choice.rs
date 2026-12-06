//! Choice-role client for the opposing manager (`choice.sock` ONLY).
//!
//! Sends one JSON-line request to the Baseball table's choice socket and prints
//! the table's exact JSON answer line. Links no Bevy crates.

use serde_json::{Value, json};
use std::{
    fmt::Display,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};
use unfolded_agent_players::client::{self, Unanswered};

const HELP: &str = "\
baseball-manager-choice --socket PATH COMMAND

Play the opposing club at a running Baseball Highlights: 2045 table.
Each command prints one line of JSON.

  join <sf|ny> [--player PLAYER]
      Claim the opposing club. Keep \"player\" for later commands.
  observe <PLAYER>
      Read your club's current view and legal options.
  choose <PLAYER> <SERIES> <REVISION> <ID> [--wait [--timeout SECONDS]]
      Commit one legal option at SERIES and REVISION, optionally waiting.
  wait <PLAYER> [--timeout SECONDS]
      Wait until your club has a decision or a held choice is released.
  leave <PLAYER>
      Release the opposing club cleanly.

Exit status: 0 answered, 1 refused, 3 elapsed/nothing_yet, 4 no table listening, 2 error.
PATH may also be given via $BASEBALL_MANAGER_CHOICE_SOCKET.";

fn parse_club(raw: &str) -> Result<&'static str, String> {
    match raw {
        "sf" | "san_francisco" => Ok("san_francisco"),
        "ny" | "new_york" => Ok("new_york"),
        other => Err(format!("Unknown club '{other}'; expected sf or ny.")),
    }
}

fn parse_request(args: &[String]) -> Result<(Value, Option<Duration>), String> {
    let (command, rest) = args.split_first().ok_or("Name a command; see --help.")?;
    let mut positional = Vec::new();
    let mut wait = false;
    let mut timeout: Option<u64> = None;
    let mut player_opt: Option<&str> = None;
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--wait" if command == "choose" => wait = true,
            "--timeout" if command == "choose" || command == "wait" => {
                let raw = iter
                    .next()
                    .ok_or("--timeout requires a positive number of seconds.")?;
                let secs = raw
                    .parse::<u64>()
                    .ok()
                    .filter(|s| *s > 0)
                    .ok_or("--timeout requires a positive number of seconds.")?;
                timeout = Some(secs);
            }
            "--player" if command == "join" => {
                player_opt = Some(
                    iter.next()
                        .ok_or("--player requires your player identity.")?
                        .as_str(),
                );
            }
            flag if flag.starts_with("--") => {
                return Err(format!("{command} takes no {flag}; see --help."));
            }
            _ => positional.push(arg.as_str()),
        }
    }

    let mut req = match (command.as_str(), positional.as_slice()) {
        ("join", [club]) => {
            let club = parse_club(club)?;
            json!({ "op": "join", "club": club })
        }
        ("observe" | "wait" | "leave", [player]) => json!({ "op": command, "player": player }),
        ("choose", [player, series, revision, id]) => {
            let revision: u64 = revision
                .parse()
                .map_err(|_| "REVISION must be a non-negative integer.")?;
            json!({
                "op": "choose",
                "player": player,
                "series": series,
                "revision": revision,
                "id": id,
            })
        }
        _ => return Err("Invalid arguments; see --help.".into()),
    };

    if command == "join" {
        if let Some(player) = player_opt {
            req["player"] = json!(player);
        }
        if let Some(session) = client::session() {
            req["session"] = json!(session);
        }
    }
    if wait {
        req["wait"] = json!(true);
    }
    let waits = wait || command == "wait";
    if timeout.is_some() && !waits {
        return Err("--timeout requires --wait with choose.".into());
    }
    if let Some(secs) = timeout {
        req["timeout_seconds"] = json!(secs);
    }
    let within = timeout.map(|secs| Duration::from_secs(secs.saturating_add(30)));
    Ok((req, within))
}

fn unanswered(failed: Unanswered<String>, socket: &Path) -> (String, u8) {
    let words = |what: &str, error: &dyn Display| format!("{what} {}: {error}", socket.display());
    match failed {
        Unanswered::NotListening(error) => (words("No Baseball table is listening on", &error), 4),
        Unanswered::Closed => (
            "The Baseball table closed the connection without answering.".into(),
            2,
        ),
        Unanswered::Stopped(reason) => (reason, 2),
        other => (words("Cannot contact the Baseball table on", &other), 2),
    }
}

fn run() -> Result<u8, (String, u8)> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{HELP}");
        return Ok(0);
    }
    let socket = if args.first().is_some_and(|arg| arg == "--socket") {
        if args.len() < 2 {
            return Err(("--socket requires a path.".into(), 2));
        }
        let path = PathBuf::from(args.remove(1));
        args.remove(0);
        path
    } else if let Some(path) = std::env::var_os("BASEBALL_MANAGER_CHOICE_SOCKET") {
        PathBuf::from(path)
    } else {
        return Err(("--socket PATH is required; see --help.".into(), 2));
    };

    let (req, within) = parse_request(&args).map_err(|reason| (reason, 2))?;
    let deadline = within.and_then(|within| Instant::now().checked_add(within));
    let answer = client::request(&socket, &req.to_string(), || {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            Err("The Baseball table did not answer in time.".to_owned())
        } else {
            Ok(())
        }
    })
    .map_err(|failed| unanswered(failed, &socket))?;
    answer
        .write_to(&mut std::io::stdout().lock())
        .map_err(|error| (error.to_string(), 2))?;
    Ok(match answer.status().as_deref() {
        Some("refused") => 1,
        Some("elapsed" | "nothing_yet") => 3,
        Some(_) => 0,
        None => 2,
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err((reason, code)) => {
            eprintln!("baseball-manager-choice: {reason}");
            ExitCode::from(code)
        }
    }
}
