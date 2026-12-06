//! Choice-role client for the opposing manager (`choice.sock` ONLY).
//!
//! Sends one JSON-line request to the Baseball table's choice socket and prints
//! the table's exact JSON answer line. Links no Bevy crates.

use baseball_highlights_unfolded::manager::cli::{self, ClientSpec};
use serde_json::{Value, json};
use std::{process::ExitCode, time::Duration};
use unfolded_agent_players::client;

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

const SPEC: ClientSpec<'static> = ClientSpec {
    help: HELP,
    socket_env: "BASEBALL_MANAGER_CHOICE_SOCKET",
    host_label: "Baseball table",
    prose_subcommands: &[],
};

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
                timeout = Some(cli::parse_timeout(iter.next())?);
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
    Ok((req, cli::wait_within(timeout)))
}

fn main() -> ExitCode {
    cli::main_exit(
        "baseball-manager-choice",
        cli::run_client(&SPEC, parse_request),
    )
}
