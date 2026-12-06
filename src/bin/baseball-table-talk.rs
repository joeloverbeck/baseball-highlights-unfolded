//! Human public-only terminal talk client (`human-talk.sock` ONLY).
//!
//! Used by the human player beside the game window as the terminal conversation
//! baseline (#264/#266). Never disclosed to or callable by either Codex role.
//! Links no Bevy crates.

use baseball_highlights_unfolded::manager::cli::{self, ClientSpec};
use serde_json::{Value, json};
use std::{process::ExitCode, time::Duration};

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
  retry <EXCHANGE_ID>
      Retry an uncertain/unanswered exchange under the same EXCHANGE_ID.
  dismiss <EXCHANGE_ID>
      Dismiss a pending/uncertain exchange and refuse any late reply.
  mute
      Mute incoming manager replies persistently until unmuted.
  unmute
      Unmute incoming manager replies and wake a waiting talk session.

Exit status: 0 answered, 1 refused, 3 elapsed/nothing_yet, 4 no table listening, 2 error.
PATH may also be given via $BASEBALL_TABLE_TALK_SOCKET.";

const SPEC: ClientSpec<'static> = ClientSpec {
    help: HELP,
    socket_env: "BASEBALL_TABLE_TALK_SOCKET",
    host_label: "Baseball table talk channel",
    prose_subcommands: &["say"],
};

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
                        timeout = Some(cli::parse_timeout(iter.next())?);
                    }
                    flag if flag.starts_with("--") => {
                        return Err(format!("wait-reply takes no {flag}; see --help."));
                    }
                    _ => positional.push(arg),
                }
            }
            let [raw_id] = positional.as_slice() else {
                return Err("Use wait-reply <EXCHANGE_ID> [--timeout SECONDS].".into());
            };
            let exchange_id =
                cli::parse_positive_u64(Some(*raw_id), "EXCHANGE_ID must be a positive integer.")?;
            let mut req = json!({
                "op": "wait_reply",
                "exchange_id": exchange_id,
            });
            if let Some(secs) = timeout {
                req["timeout_seconds"] = json!(secs);
            }
            Ok((req, cli::wait_within(timeout)))
        }
        "retry" | "dismiss" => {
            let [raw_id] = rest else {
                return Err(format!("Use {command} <EXCHANGE_ID>."));
            };
            let exchange_id =
                cli::parse_positive_u64(Some(raw_id), "EXCHANGE_ID must be a positive integer.")?;
            Ok((
                json!({
                    "op": command,
                    "exchange_id": exchange_id,
                }),
                None,
            ))
        }
        _ => Err("Unknown command; see --help.".into()),
    }
}

fn main() -> ExitCode {
    cli::main_exit("baseball-table-talk", cli::run_client(&SPEC, parse_request))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_retry_and_dismiss_commands() {
        let retry = parse_request(&["retry".into(), "7".into()]).unwrap();
        assert_eq!(retry.0, json!({ "op": "retry", "exchange_id": 7 }));
        assert_eq!(retry.1, None);

        let dismiss = parse_request(&["dismiss".into(), "12".into()]).unwrap();
        assert_eq!(dismiss.0, json!({ "op": "dismiss", "exchange_id": 12 }));
        assert_eq!(dismiss.1, None);

        assert!(parse_request(&["retry".into()]).is_err());
        assert!(parse_request(&["retry".into(), "0".into()]).is_err());
        assert!(parse_request(&["dismiss".into(), "abc".into()]).is_err());
        assert!(parse_request(&["dismiss".into(), "1".into(), "extra".into()]).is_err());
    }
}
