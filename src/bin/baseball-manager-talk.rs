//! Public-conversation client for the opposing manager (`talk.sock` ONLY).
//!
//! Sends one JSON-line request to the Baseball table's public talk socket and
//! prints the exact JSON answer line. Carries zero choice or private capability
//! and links no Bevy crates.

use serde_json::{Value, json};
use std::{
    fmt::Display,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};
use unfolded_agent_players::client::{self, Unanswered};

const HELP: &str = "\
baseball-manager-talk --socket PATH COMMAND

Converse publicly as the opposing manager at a Baseball Highlights: 2045 table.
Each command prints one line of JSON.

  join
      Open the public talk session. Keep \"session\" for later commands.
  observe <SESSION>
      Read the current public game snapshot and conversation transcript.
  wait <SESSION> [--timeout SECONDS]
      Wait for an unread human message while unmuted.
  reply <SESSION> [--exchange ID] [--wait [--timeout SECONDS]] [--] <TEXT...>
      Reply once to pending exchange ID, optionally waiting for the next message.
  leave <SESSION>
      Close the public talk session cleanly.

Exit status: 0 answered, 1 refused, 3 elapsed/nothing_yet, 4 no table listening, 2 error.
PATH may also be given via $BASEBALL_MANAGER_TALK_SOCKET.";

fn parse_reply(rest: &[String]) -> Result<(Value, Option<Duration>), String> {
    let (session, tail) = rest
        .split_first()
        .ok_or("reply requires <SESSION> --exchange <ID> <TEXT>; see --help.")?;
    let mut exchange_id: Option<u64> = None;
    let mut wait = false;
    let mut timeout: Option<u64> = None;
    let mut text_parts: Vec<&str> = Vec::new();
    let mut idx = 0usize;
    while idx < tail.len() {
        let arg = tail[idx].as_str();
        if arg == "--" {
            for part in &tail[idx + 1..] {
                text_parts.push(part.as_str());
            }
            break;
        }
        if !text_parts.is_empty() {
            text_parts.push(arg);
            idx += 1;
            continue;
        }
        match arg {
            "--exchange" => {
                idx += 1;
                let raw = tail.get(idx).ok_or("--exchange requires an exchange ID.")?;
                let parsed = raw
                    .parse::<u64>()
                    .ok()
                    .filter(|id| *id > 0)
                    .ok_or("--exchange requires a positive integer exchange ID.")?;
                exchange_id = Some(parsed);
            }
            "--wait" => wait = true,
            "--timeout" => {
                idx += 1;
                let raw = tail
                    .get(idx)
                    .ok_or("--timeout requires a positive number of seconds.")?;
                let secs = raw
                    .parse::<u64>()
                    .ok()
                    .filter(|s| *s > 0)
                    .ok_or("--timeout requires a positive number of seconds.")?;
                timeout = Some(secs);
            }
            flag if flag.starts_with("--") => {
                return Err(format!("reply takes no {flag}; see --help."));
            }
            _ => {
                if exchange_id.is_none()
                    && let Ok(parsed) = arg.parse::<u64>()
                    && parsed > 0
                    && idx + 1 < tail.len()
                {
                    exchange_id = Some(parsed);
                } else {
                    text_parts.push(arg);
                }
            }
        }
        idx += 1;
    }

    if timeout.is_some() && !wait {
        return Err("--timeout requires --wait with reply.".into());
    }
    let exchange_id =
        exchange_id.ok_or("reply requires --exchange <ID> (a positive integer); see --help.")?;
    let text = text_parts.join(" ");
    if text.trim().is_empty() {
        return Err("reply requires non-empty message text.".into());
    }
    let mut req = json!({
        "op": "reply",
        "session": session,
        "exchange_id": exchange_id,
        "text": text,
    });
    if wait {
        req["wait"] = json!(true);
    }
    if let Some(secs) = timeout {
        req["timeout_seconds"] = json!(secs);
    }
    let within = timeout.map(|secs| Duration::from_secs(secs.saturating_add(30)));
    Ok((req, within))
}

fn parse_request(args: &[String]) -> Result<(Value, Option<Duration>), String> {
    let (command, rest) = args.split_first().ok_or("Name a command; see --help.")?;
    if command == "reply" {
        return parse_reply(rest);
    }
    let mut positional = Vec::new();
    let mut timeout: Option<u64> = None;
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--timeout" if command == "wait" => {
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
            flag if flag.starts_with("--") => {
                return Err(format!("{command} takes no {flag}; see --help."));
            }
            _ => positional.push(arg.as_str()),
        }
    }

    let mut req = match (command.as_str(), positional.as_slice()) {
        ("join", []) => {
            let mut req = json!({ "op": "join" });
            if let Some(session_id) = client::session() {
                req["session_id"] = json!(session_id);
            }
            req
        }
        ("observe" | "wait" | "leave", [session]) => json!({ "op": command, "session": session }),
        _ => return Err("Invalid arguments; see --help.".into()),
    };
    if let Some(secs) = timeout {
        req["timeout_seconds"] = json!(secs);
    }
    let within = timeout.map(|secs| Duration::from_secs(secs.saturating_add(30)));
    Ok((req, within))
}

fn unanswered(failed: Unanswered<String>, socket: &Path) -> (String, u8) {
    let words = |what: &str, error: &dyn Display| format!("{what} {}: {error}", socket.display());
    match failed {
        Unanswered::NotListening(error) => {
            (words("No Baseball talk host is listening on", &error), 4)
        }
        Unanswered::Closed => (
            "The Baseball talk host closed the connection without answering.".into(),
            2,
        ),
        Unanswered::Stopped(reason) => (reason, 2),
        other => (words("Cannot contact the Baseball talk host on", &other), 2),
    }
}

fn run() -> Result<u8, (String, u8)> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty()
        || (args[0] != "reply" && args.iter().any(|arg| arg == "--help" || arg == "-h"))
        || (args.len() == 2 && args[0] == "reply" && (args[1] == "--help" || args[1] == "-h"))
    {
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
    } else if let Some(path) = std::env::var_os("BASEBALL_MANAGER_TALK_SOCKET") {
        PathBuf::from(path)
    } else {
        return Err(("--socket PATH is required; see --help.".into(), 2));
    };

    if args.is_empty()
        || (args[0] != "reply" && args.iter().any(|arg| arg == "--help" || arg == "-h"))
        || (args.len() == 2 && args[0] == "reply" && (args[1] == "--help" || args[1] == "-h"))
    {
        println!("{HELP}");
        return Ok(0);
    }

    let (req, within) = parse_request(&args).map_err(|reason| (reason, 2))?;
    let deadline = within.and_then(|within| Instant::now().checked_add(within));
    let answer = client::request(&socket, &req.to_string(), || {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            Err("The Baseball talk host did not answer in time.".to_owned())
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
            eprintln!("baseball-manager-talk: {reason}");
            ExitCode::from(code)
        }
    }
}
