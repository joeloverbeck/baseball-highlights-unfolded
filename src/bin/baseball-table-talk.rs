//! Human public-only terminal talk client (`human-talk.sock` ONLY).
//!
//! Used by the human player beside the game window as the terminal conversation
//! baseline (#264/#266). Never disclosed to or callable by either Codex role.
//! Links no Bevy crates.

use serde_json::{Value, json};
use std::{
    fmt::Display,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};
use unfolded_agent_players::client::{self, Unanswered};

const HELP: &str = "\
baseball-table-talk --socket PATH COMMAND

Converse publicly with the opposing manager from your terminal beside the table.
Each command prints one line of JSON.

  status
      Show manager binding, series, baseball revision, mute state, and connection.
  transcript
      Show full and currently visible public conversation transcript.
  say [--] <TEXT...>
      Send one public message to the opposing manager.
  wait-reply <EXCHANGE_ID> [--timeout SECONDS]
      Wait until EXCHANGE_ID receives the manager's reply.
  mute
      Mute incoming manager replies persistently until unmuted.
  unmute
      Unmute incoming manager replies and wake a waiting talk session.

Exit status: 0 answered, 1 refused, 3 elapsed/nothing_yet, 4 no table listening, 2 error.
PATH may also be given via $BASEBALL_TABLE_TALK_SOCKET.";

fn parse_request(args: &[String]) -> Result<(Value, Option<Duration>), String> {
    let (command, rest) = args.split_first().ok_or("Name a command; see --help.")?;
    match command.as_str() {
        "status" | "transcript" | "mute" | "unmute" => {
            if !rest.is_empty() {
                return Err(format!("{command} takes no arguments; see --help."));
            }
            Ok((json!({ "op": command }), None))
        }
        "say" => {
            let words = if rest.first().is_some_and(|arg| arg == "--") {
                &rest[1..]
            } else {
                rest
            };
            let text = words.join(" ");
            if text.trim().is_empty() {
                return Err("say requires non-empty message text.".into());
            }
            Ok((json!({ "op": "say", "text": text }), None))
        }
        "wait-reply" => {
            let mut positional = Vec::new();
            let mut timeout: Option<u64> = None;
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--timeout" => {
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
                        return Err(format!("wait-reply takes no {flag}; see --help."));
                    }
                    _ => positional.push(arg.as_str()),
                }
            }
            let [raw_id] = positional.as_slice() else {
                return Err("Use wait-reply <EXCHANGE_ID> [--timeout SECONDS].".into());
            };
            let exchange_id = raw_id
                .parse::<u64>()
                .ok()
                .filter(|id| *id > 0)
                .ok_or("EXCHANGE_ID must be a positive integer.")?;
            let mut req = json!({
                "op": "wait_reply",
                "exchange_id": exchange_id,
            });
            if let Some(secs) = timeout {
                req["timeout_seconds"] = json!(secs);
            }
            let within = timeout.map(|secs| Duration::from_secs(secs.saturating_add(30)));
            Ok((req, within))
        }
        _ => Err("Unknown command; see --help.".into()),
    }
}

fn unanswered(failed: Unanswered<String>, socket: &Path) -> (String, u8) {
    let words = |what: &str, error: &dyn Display| format!("{what} {}: {error}", socket.display());
    match failed {
        Unanswered::NotListening(error) => (
            words("No Baseball table talk channel is listening on", &error),
            4,
        ),
        Unanswered::Closed => (
            "The Baseball table talk channel closed the connection without answering.".into(),
            2,
        ),
        Unanswered::Stopped(reason) => (reason, 2),
        other => (
            words("Cannot contact the Baseball table talk channel on", &other),
            2,
        ),
    }
}

fn run() -> Result<u8, (String, u8)> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty()
        || (args[0] != "say" && args.iter().any(|arg| arg == "--help" || arg == "-h"))
        || (args.len() == 2 && args[0] == "say" && (args[1] == "--help" || args[1] == "-h"))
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
    } else if let Some(path) = std::env::var_os("BASEBALL_TABLE_TALK_SOCKET") {
        PathBuf::from(path)
    } else {
        return Err(("--socket PATH is required; see --help.".into(), 2));
    };

    if args.is_empty()
        || (args[0] != "say" && args.iter().any(|arg| arg == "--help" || arg == "-h"))
        || (args.len() == 2 && args[0] == "say" && (args[1] == "--help" || args[1] == "-h"))
    {
        println!("{HELP}");
        return Ok(0);
    }

    let (req, within) = parse_request(&args).map_err(|reason| (reason, 2))?;
    let deadline = within.and_then(|within| Instant::now().checked_add(within));
    let answer = client::request(&socket, &req.to_string(), || {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            Err("The Baseball table talk channel did not answer in time.".to_owned())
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
            eprintln!("baseball-table-talk: {reason}");
            ExitCode::from(code)
        }
    }
}
