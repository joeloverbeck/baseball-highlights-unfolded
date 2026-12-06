//! Public-conversation client for the opposing manager (`talk.sock` ONLY).
//!
//! Sends one JSON-line request to the Baseball table's public talk socket and
//! prints the exact JSON answer line. Carries zero choice or private capability
//! and links no Bevy crates.

use baseball_highlights_unfolded::manager::cli::{self, ClientSpec};
use serde_json::{Value, json};
use std::{process::ExitCode, time::Duration};
use unfolded_agent_players::client;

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
  remark <SESSION> [--id KEY] [--wait [--timeout SECONDS]] [--] <TEXT...>
      Initiate a public remark (deduplicated by --id), optionally waiting for a message.
  leave <SESSION>
      Close the public talk session cleanly.

Exit status: 0 answered, 1 refused, 3 elapsed/nothing_yet, 4 no table listening, 2 error.
PATH may also be given via $BASEBALL_MANAGER_TALK_SOCKET.";

const SPEC: ClientSpec<'static> = ClientSpec {
    help: HELP,
    socket_env: "BASEBALL_MANAGER_TALK_SOCKET",
    host_label: "Baseball talk host",
    prose_subcommands: &["reply", "remark"],
};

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
                exchange_id = Some(cli::parse_positive_u64(
                    tail.get(idx),
                    "--exchange requires a positive integer exchange ID.",
                )?);
            }
            "--wait" => wait = true,
            "--timeout" => {
                idx += 1;
                timeout = Some(cli::parse_timeout(tail.get(idx))?);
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
    Ok((req, cli::wait_within(timeout)))
}

fn parse_remark(rest: &[String]) -> Result<(Value, Option<Duration>), String> {
    let (session, tail) = rest.split_first().ok_or(
        "remark requires <SESSION> [--id KEY] [--wait [--timeout SECONDS]] <TEXT>; see --help.",
    )?;
    let mut remark_id: Option<String> = None;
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
            "--id" => {
                idx += 1;
                let value = tail
                    .get(idx)
                    .map(|raw| raw.trim())
                    .filter(|raw| !raw.is_empty())
                    .ok_or("--id requires a non-empty remark key.")?;
                remark_id = Some(value.to_owned());
            }
            "--wait" => wait = true,
            "--timeout" => {
                idx += 1;
                timeout = Some(cli::parse_timeout(tail.get(idx))?);
            }
            flag if flag.starts_with("--") => {
                return Err(format!("remark takes no {flag}; see --help."));
            }
            _ => text_parts.push(arg),
        }
        idx += 1;
    }

    if timeout.is_some() && !wait {
        return Err("--timeout requires --wait with remark.".into());
    }
    let text = text_parts.join(" ");
    if text.trim().is_empty() {
        return Err("remark requires non-empty message text.".into());
    }
    let mut req = json!({
        "op": "remark",
        "session": session,
        "text": text,
    });
    if let Some(key) = remark_id {
        req["remark_id"] = json!(key);
    }
    if wait {
        req["wait"] = json!(true);
    }
    if let Some(secs) = timeout {
        req["timeout_seconds"] = json!(secs);
    }
    Ok((req, cli::wait_within(timeout)))
}

fn parse_request(args: &[String]) -> Result<(Value, Option<Duration>), String> {
    let (command, rest) = args.split_first().ok_or("Name a command; see --help.")?;
    if command == "reply" {
        return parse_reply(rest);
    }
    if command == "remark" {
        return parse_remark(rest);
    }
    let mut positional = Vec::new();
    let mut timeout: Option<u64> = None;
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--timeout" if command == "wait" => {
                timeout = Some(cli::parse_timeout(iter.next())?);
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
    Ok((req, cli::wait_within(timeout)))
}

fn main() -> ExitCode {
    cli::main_exit(
        "baseball-manager-talk",
        cli::run_client(&SPEC, parse_request),
    )
}
