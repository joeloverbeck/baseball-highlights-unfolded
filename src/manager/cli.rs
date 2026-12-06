//! Shared zero-Bevy CLI helpers for the opposing-manager and terminal-talk client binaries.

use serde_json::Value;
use std::{
    fmt::Display,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};
use unfolded_agent_players::client::{self, Unanswered};

/// Configuration for one socket-backed client binary.
pub struct ClientSpec<'a> {
    pub help: &'a str,
    pub socket_env: &'a str,
    pub host_label: &'a str,
    pub prose_subcommands: &'a [&'a str],
}

/// Result of extracting `--socket` and checking for help requests.
#[derive(Debug, PartialEq, Eq)]
pub enum Invocation {
    Help,
    Command { socket: PathBuf, args: Vec<String> },
}

fn is_help_flag(arg: &str) -> bool {
    arg == "--help" || arg == "-h"
}

fn wants_help(args: &[String], prose_subcommands: &[&str]) -> bool {
    let Some((command, rest)) = args.split_first() else {
        return true;
    };
    if is_help_flag(command) {
        return true;
    }
    if !prose_subcommands.contains(&command.as_str()) {
        return rest.iter().any(|arg| is_help_flag(arg));
    }
    if command == "say" {
        return matches!(rest, [only] if is_help_flag(only));
    }
    // Prose-bearing subcommands with flags before prose (e.g. `reply`, `remark`):
    // trigger help only when `--help`/`-h` appears before `--` and before prose begins.
    let Some((first, tail)) = rest.split_first() else {
        return false;
    };
    if is_help_flag(first) {
        return true;
    }
    let accepts_positional_exchange = command == "reply";
    let mut seen_exchange = !accepts_positional_exchange;
    let mut idx = 0usize;
    while idx < tail.len() {
        let arg = tail[idx].as_str();
        if arg == "--" {
            return false;
        }
        if is_help_flag(arg) {
            return true;
        }
        match arg {
            "--exchange" if command == "reply" => {
                seen_exchange = true;
                idx += 2;
            }
            "--id" if command == "remark" => {
                idx += 2;
            }
            "--timeout" => {
                idx += 2;
            }
            "--wait" => {
                idx += 1;
            }
            flag if flag.starts_with("--") => {
                idx += 1;
            }
            _ => {
                if !seen_exchange
                    && arg.parse::<u64>().is_ok_and(|id| id > 0)
                    && idx + 1 < tail.len()
                {
                    seen_exchange = true;
                    idx += 1;
                } else {
                    return false;
                }
            }
        }
    }
    false
}

/// Extract a leading `--socket PATH` (or fall back to `socket_env`) before checking help flags.
pub fn extract_socket_and_check_help(
    mut args: Vec<String>,
    socket_env: &str,
    prose_subcommands: &[&str],
) -> Result<Invocation, (String, u8)> {
    if args.is_empty() || is_help_flag(&args[0]) {
        return Ok(Invocation::Help);
    }
    let explicit_socket = if args.first().is_some_and(|arg| arg == "--socket") {
        if args.len() < 2 {
            return Err(("--socket requires a path.".into(), 2));
        }
        let path = PathBuf::from(args.remove(1));
        args.remove(0);
        Some(path)
    } else {
        None
    };

    if wants_help(&args, prose_subcommands) {
        return Ok(Invocation::Help);
    }

    let socket = explicit_socket
        .or_else(|| std::env::var_os(socket_env).map(PathBuf::from))
        .ok_or_else(|| ("--socket PATH is required; see --help.".to_owned(), 2))?;
    Ok(Invocation::Command { socket, args })
}

/// Parse a positive `--timeout` value in seconds.
pub fn parse_timeout(raw: Option<&String>) -> Result<u64, String> {
    parse_positive_u64(raw, "--timeout requires a positive number of seconds.")
}

/// Parse a positive `u64` CLI value.
pub fn parse_positive_u64(raw: Option<&String>, error: &str) -> Result<u64, String> {
    raw.and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| error.to_owned())
}

/// Client-side deadline buffer around a server-side wait timeout.
pub fn wait_within(timeout_seconds: Option<u64>) -> Option<Duration> {
    timeout_seconds.map(|secs| Duration::from_secs(secs.saturating_add(30)))
}

/// Map a transport-level failure to a human-readable error message and exit code.
pub fn unanswered(failed: Unanswered<String>, socket: &Path, host_label: &str) -> (String, u8) {
    let words = |what: &str, error: &dyn Display| format!("{what} {}: {error}", socket.display());
    match failed {
        Unanswered::NotListening(error) => (
            words(&format!("No {host_label} is listening on"), &error),
            4,
        ),
        Unanswered::Closed => (
            format!("The {host_label} closed the connection without answering."),
            2,
        ),
        Unanswered::Stopped(reason) => (reason, 2),
        other => (
            words(&format!("Cannot contact the {host_label} on"), &other),
            2,
        ),
    }
}

/// Map a JSON answer's `"status"` field to the documented CLI exit code.
pub fn status_exit_code(status: Option<&str>) -> u8 {
    match status {
        Some("refused") => 1,
        Some("elapsed" | "nothing_yet") => 3,
        Some(_) => 0,
        None => 2,
    }
}

/// Send one JSON request to `socket`, print the exact answer line to stdout, and return the exit code.
pub fn send_request(
    socket: &Path,
    req: &Value,
    within: Option<Duration>,
    host_label: &str,
) -> Result<u8, (String, u8)> {
    let deadline = within.and_then(|within| Instant::now().checked_add(within));
    let answer = client::request(socket, &req.to_string(), || {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            Err(format!("The {host_label} did not answer in time."))
        } else {
            Ok(())
        }
    })
    .map_err(|failed| unanswered(failed, socket, host_label))?;
    answer
        .write_to(&mut std::io::stdout().lock())
        .map_err(|error| (error.to_string(), 2))?;
    Ok(status_exit_code(answer.status().as_deref()))
}

/// Standard entry point shared by all three socket-backed CLI clients.
pub fn run_client<F>(spec: &ClientSpec<'_>, parse_request: F) -> Result<u8, (String, u8)>
where
    F: FnOnce(&[String]) -> Result<(Value, Option<Duration>), String>,
{
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    match extract_socket_and_check_help(raw_args, spec.socket_env, spec.prose_subcommands)? {
        Invocation::Help => {
            println!("{}", spec.help);
            Ok(0)
        }
        Invocation::Command { socket, args } => {
            let (req, within) = parse_request(&args).map_err(|reason| (reason, 2))?;
            send_request(&socket, &req, within, spec.host_label)
        }
    }
}

/// Convert a client result into an `ExitCode`, writing errors prefixed by `program` to stderr.
pub fn main_exit(program: &str, result: Result<u8, (String, u8)>) -> ExitCode {
    match result {
        Ok(code) => ExitCode::from(code),
        Err((reason, code)) => {
            eprintln!("{program}: {reason}");
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec_s(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn socket_is_extracted_before_help_and_prose_flags_do_not_hijack_say_or_reply() {
        let env = "BASEBALL_TEST_UNUSED_SOCKET_ENV";

        assert_eq!(
            extract_socket_and_check_help(vec_s(&[]), env, &["say"]),
            Ok(Invocation::Help)
        );
        assert_eq!(
            extract_socket_and_check_help(vec_s(&["--help"]), env, &["say"]),
            Ok(Invocation::Help)
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&["--socket", "/tmp/h.sock", "say", "--help"]),
                env,
                &["say"]
            ),
            Ok(Invocation::Help)
        );
        assert_eq!(
            extract_socket_and_check_help(vec_s(&["say", "-h"]), env, &["say"]),
            Ok(Invocation::Help)
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&["--socket", "/tmp/h.sock", "say", "--", "--help please"]),
                env,
                &["say"],
            ),
            Ok(Invocation::Command {
                socket: PathBuf::from("/tmp/h.sock"),
                args: vec_s(&["say", "--", "--help please"]),
            })
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&["--socket", "/tmp/h.sock", "say", "--", "--help"]),
                env,
                &["say"],
            ),
            Ok(Invocation::Command {
                socket: PathBuf::from("/tmp/h.sock"),
                args: vec_s(&["say", "--", "--help"]),
            })
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&["--socket", "/tmp/h.sock", "say", "please", "-h", "now"]),
                env,
                &["say"],
            ),
            Ok(Invocation::Command {
                socket: PathBuf::from("/tmp/h.sock"),
                args: vec_s(&["say", "please", "-h", "now"]),
            })
        );

        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&["--socket", "/tmp/t.sock", "reply", "--help"]),
                env,
                &["reply"],
            ),
            Ok(Invocation::Help)
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&[
                    "--socket",
                    "/tmp/t.sock",
                    "reply",
                    "sess-1",
                    "--exchange",
                    "1",
                    "-h"
                ]),
                env,
                &["reply"],
            ),
            Ok(Invocation::Help)
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&[
                    "--socket",
                    "/tmp/t.sock",
                    "reply",
                    "sess-1",
                    "--exchange",
                    "1",
                    "--",
                    "-h test",
                ]),
                env,
                &["reply"],
            ),
            Ok(Invocation::Command {
                socket: PathBuf::from("/tmp/t.sock"),
                args: vec_s(&["reply", "sess-1", "--exchange", "1", "--", "-h test"]),
            })
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&[
                    "--socket",
                    "/tmp/t.sock",
                    "reply",
                    "sess-1",
                    "--exchange",
                    "1",
                    "--",
                    "-h",
                    "test",
                ]),
                env,
                &["reply"],
            ),
            Ok(Invocation::Command {
                socket: PathBuf::from("/tmp/t.sock"),
                args: vec_s(&["reply", "sess-1", "--exchange", "1", "--", "-h", "test"]),
            })
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&[
                    "--socket",
                    "/tmp/t.sock",
                    "reply",
                    "sess-1",
                    "--exchange",
                    "1",
                    "Hello",
                    "--help",
                ]),
                env,
                &["reply"],
            ),
            Ok(Invocation::Command {
                socket: PathBuf::from("/tmp/t.sock"),
                args: vec_s(&["reply", "sess-1", "--exchange", "1", "Hello", "--help"]),
            })
        );

        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&["--socket", "/tmp/t.sock", "remark", "--help"]),
                env,
                &["reply", "remark"],
            ),
            Ok(Invocation::Help)
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&[
                    "--socket",
                    "/tmp/t.sock",
                    "remark",
                    "sess-1",
                    "--id",
                    "open-1",
                    "-h",
                ]),
                env,
                &["reply", "remark"],
            ),
            Ok(Invocation::Help)
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&[
                    "--socket",
                    "/tmp/t.sock",
                    "remark",
                    "sess-1",
                    "--id",
                    "open-1",
                    "--",
                    "-h test",
                ]),
                env,
                &["reply", "remark"],
            ),
            Ok(Invocation::Command {
                socket: PathBuf::from("/tmp/t.sock"),
                args: vec_s(&["remark", "sess-1", "--id", "open-1", "--", "-h test"]),
            })
        );
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&[
                    "--socket",
                    "/tmp/t.sock",
                    "remark",
                    "sess-1",
                    "42",
                    "--help",
                ]),
                env,
                &["reply", "remark"],
            ),
            Ok(Invocation::Command {
                socket: PathBuf::from("/tmp/t.sock"),
                args: vec_s(&["remark", "sess-1", "42", "--help"]),
            })
        );

        // Non-prose subcommand still triggers help on `--help` / `-h`.
        assert_eq!(
            extract_socket_and_check_help(
                vec_s(&["--socket", "/tmp/c.sock", "join", "--help"]),
                env,
                &[],
            ),
            Ok(Invocation::Help)
        );
        assert_eq!(
            extract_socket_and_check_help(vec_s(&["--socket"]), env, &[])
                .unwrap_err()
                .1,
            2
        );
        assert_eq!(status_exit_code(Some("ok")), 0);
        assert_eq!(status_exit_code(Some("refused")), 1);
        assert_eq!(status_exit_code(Some("elapsed")), 3);
        assert_eq!(status_exit_code(Some("nothing_yet")), 3);
        assert_eq!(status_exit_code(None), 2);
    }
}
