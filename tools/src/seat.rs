//! A manager seat: the game run windowless with `--agent-seat`, one long session over
//! its standard input and output. It prints `ready`, then answers one line for each
//! request line, and ends with `quit` → `bye` and a zero exit status. Requests and
//! statuses are spelled with `unfolded-seat-protocol`, and the live child session over
//! standard input and output is owned by `unfolded_seat_client::stdio::Session` (#213).
//!
//! Every exchange goes to the transcript with its seat, before its status is checked,
//! formatted as Python's `json.dumps` wrote it so the transcripts of both harnesses
//! compare line for line.
use crate::wait::timed;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fmt::Write as _,
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    time::{Duration, Instant},
};
use unfolded_dev_tools::process::check_interrupt;
use unfolded_seat_client::{
    RequestError,
    stdio::{OpenError, Reply, Session, WaitError},
};
use unfolded_seat_protocol::{Request, Status};

/// How long a seat may take to answer before it counts as stopped.
const ANSWER: Duration = Duration::from_secs(120);

/// One `manager-transcript.jsonl`, shared by the seats of a run.
#[derive(Clone)]
pub struct Transcript(Rc<RefCell<(File, PathBuf)>>);

impl Transcript {
    pub fn create(path: &Path) -> Result<Self> {
        Self::open(path, File::create(path))
    }

    /// Continue an earlier transcript at `path`, as Python's `open("a")`.
    pub fn append(path: &Path) -> Result<Self> {
        Self::open(path, File::options().append(true).create(true).open(path))
    }

    fn open(path: &Path, file: io::Result<File>) -> Result<Self> {
        let file = file.with_context(|| format!("Cannot write {}", path.display()))?;
        Ok(Self(Rc::new(RefCell::new((file, path.to_owned())))))
    }

    fn record(&self, seat: &str, request: Option<&str>, response: &str) -> Result<()> {
        let mut line = format!(
            "{{\"seat\": {}, \"request\": ",
            python_json(&json!(seat).to_string())?
        );
        line += &request.map_or(Ok("null".to_owned()), python_json)?;
        line += ", \"response\": ";
        line += &python_json(response)?;
        line += "}\n";
        let mut transcript = self.0.borrow_mut();
        transcript.0.write_all(line.as_bytes())?;
        transcript.0.flush()?;
        Ok(())
    }

    fn path(&self) -> PathBuf {
        self.0.borrow().1.clone()
    }
}

/// The game's manager-seat command for `seat`. The Python harness defined it
/// (`scripts/native_*.py`, readable at commit `ca9a65f`).
pub fn command(
    executable: &Path,
    save: &Path,
    seat: &str,
    mode: &[&str],
    assets: Option<&Path>,
) -> Command {
    let mut command = Command::new(executable);
    command
        .arg("--save")
        .arg(save)
        .args(["--agent-seat", seat])
        .args(mode)
        .env("RUST_LOG", "info");
    if let Some(assets) = assets {
        command.arg("--assets").arg(assets);
    }
    command
}

/// The controls a seat's reply lists in `table.controls`, or none.
pub fn controls(reply: &Value) -> impl Iterator<Item = &Value> {
    reply["table"]["controls"].as_array().into_iter().flatten()
}

/// The controls a seat's reply lists, failing on a reply without them, as Python's
/// `reply["table"]["controls"]` did.
pub fn listed(reply: &Value) -> Result<&Vec<Value>> {
    reply["table"]["controls"]
        .as_array()
        .context("The seat's reply lists no controls")
}

/// The revision a seat's reply was observed at.
pub fn revision(reply: &Value) -> Result<u64> {
    reply["revision"]
        .as_u64()
        .context("The seat's observation has no revision")
}

/// A control a seat presses, by its component or its choice: borrowed, `Target<&str>`,
/// to press it, or owned, `Target<String>`, to record it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target<N> {
    Component(N),
    Choice(N),
}

impl<N: AsRef<str>> Target<N> {
    /// The control member that names this target: `component` or `choice`.
    pub fn member(&self) -> &'static str {
        match self {
            Self::Component(_) => "component",
            Self::Choice(_) => "choice",
        }
    }

    /// The name the control lists under [`member`](Self::member).
    pub fn name(&self) -> &str {
        match self {
            Self::Component(name) | Self::Choice(name) => name.as_ref(),
        }
    }

    /// The same target, owning its name.
    pub fn owned(&self) -> Target<String> {
        match self {
            Self::Component(name) => Target::Component(name.as_ref().to_owned()),
            Self::Choice(name) => Target::Choice(name.as_ref().to_owned()),
        }
    }

    /// The control's `component` and `choice`, the other one null.
    fn members(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Component(name) => (Some(name.as_ref()), None),
            Self::Choice(name) => (None, Some(name.as_ref())),
        }
    }

    /// The `activate` request that presses this target at `revision`.
    fn request(&self, revision: u64) -> Request {
        let (component, choice) = self.members();
        Request::Activate {
            revision,
            component: component.map(str::to_owned),
            choice: choice.map(str::to_owned),
        }
    }
}

/// Python's `native_signing.control`: the first control whose component and choice
/// are exactly `target`'s, the other member null, on screen or not. It fails where
/// Python's subscripts did: on a reply without controls, or on a control without a
/// member that is read. As in Python's `and`, a control with another component is
/// not read further.
pub fn exact<'a>(reply: &'a Value, target: Target<&str>) -> Result<Option<&'a Value>> {
    let (component, choice) = target.members();
    for control in listed(reply)? {
        if *member(control, "component")? == json!(component)
            && *member(control, "choice")? == json!(choice)
        {
            return Ok(Some(control));
        }
    }
    Ok(None)
}

/// The first control that lists `name` under any of `members`, on screen or not:
/// Python's `next((control for control in reply["table"]["controls"] if name in
/// (control["component"], control["choice"])), None)` with those members. It fails
/// where those subscripts did: on a reply without controls, or on a control, up to
/// the one found, without one of `members`.
pub fn first<'a>(reply: &'a Value, name: &str, members: &[&str]) -> Result<Option<&'a Value>> {
    for control in listed(reply)? {
        let read = members
            .iter()
            .map(|key| member(control, key))
            .collect::<Result<Vec<_>>>()?;
        if read.iter().any(|&value| value == name) {
            return Ok(Some(control));
        }
    }
    Ok(None)
}

/// A control's `name` member, which Python subscripted.
fn member<'a>(control: &'a Value, name: &str) -> Result<&'a Value> {
    control
        .get(name)
        .with_context(|| format!("A control the seat listed has no {name}"))
}

/// Python's `named`: the first control `reply` lists on screen for `target`.
pub fn named<'a>(reply: &'a Value, target: Target<&str>) -> Option<&'a Value> {
    controls(reply)
        .find(|control| control[target.member()] == target.name() && control["on_screen"] == true)
}

/// A seat's answer that was not the status asked for, such as `refused`; Python's
/// `RuntimeError` from `receive`.
#[derive(Debug)]
struct Refusal(String);

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

struct SeatInfo {
    name: String,
    log: PathBuf,
    transcript: Transcript,
    timeout: Duration,
}

impl SeatInfo {
    fn message(&self, detail: impl std::fmt::Display) -> String {
        format!(
            "{} manager seat {detail}. See {}",
            self.name,
            self.log.display()
        )
    }

    fn stopped(&self) -> anyhow::Error {
        anyhow!(self.message("stopped responding"))
    }

    fn not_json(&self, line: &str, error: serde_json::Error) -> anyhow::Error {
        anyhow::Error::new(error).context(self.message(format_args!("wrote {line:?}")))
    }

    fn deadline<'a>(
        &'a self,
        timeout: Duration,
        on_timeout: impl Fn(&Self) -> anyhow::Error + 'a,
    ) -> impl FnMut() -> Result<()> + 'a {
        let limit = Instant::now() + timeout;
        move || {
            check_interrupt()?;
            ensure!(Instant::now() < limit, on_timeout(self));
            Ok(())
        }
    }

    fn record_and_check(
        &self,
        request: Option<&str>,
        line: &str,
        reply: &Value,
        expected: Status,
    ) -> Result<()> {
        self.transcript.record(&self.name, request, line)?;
        let received = reply["status"].as_str().unwrap_or("nothing");
        if reply["ok"] != true || received != expected.name() {
            return Err(Refusal(format!(
                "{} manager seat expected {expected}, received {received}. {} See {} and {}",
                self.name,
                reply["error"].as_str().unwrap_or(""),
                self.log.display(),
                self.transcript.path().display()
            ))
            .into());
        }
        Ok(())
    }

    fn unrecognised(&self, request: Option<&str>, line: &str, expected: Status) -> anyhow::Error {
        match serde_json::from_str(line) {
            Ok(reply) => self
                .record_and_check(request, line, &reply, expected)
                .expect_err("unrecognised reply cannot match expected status"),
            Err(error) => self.not_json(line, error),
        }
    }
}

/// One manager-seat process and its session. Not the rules library's `Seat`, the
/// team a manager plays.
pub struct ManagerSeat {
    info: SeatInfo,
    session: Session,
}

impl ManagerSeat {
    /// Start `command` as seat `name`, its standard error in `log`, and wait for `ready`.
    pub fn open(command: Command, name: &str, log: &Path, transcript: &Transcript) -> Result<Self> {
        Self::open_with_timeout(command, name, log, transcript, ANSWER)
    }

    /// Like [`open`](Self::open), setting the per-reply timeout for deterministic timeout
    /// testing while `open` uses the 120s default.
    pub fn open_with_timeout(
        command: Command,
        name: &str,
        log: &Path,
        transcript: &Transcript,
        timeout: Duration,
    ) -> Result<Self> {
        let info = SeatInfo {
            name: name.to_owned(),
            log: log.to_owned(),
            transcript: transcript.clone(),
            timeout,
        };
        let stderr =
            File::create(log).with_context(|| format!("Cannot write {}", log.display()))?;
        let session = timed(&info.message("readiness"), || {
            match Session::open(command, stderr, info.deadline(timeout, SeatInfo::stopped)) {
                Ok(session) => {
                    let ready = session.ready();
                    info.record_and_check(None, &ready.line, &ready.response, Status::Ready)?;
                    Ok(session)
                }
                Err(OpenError::Spawn(error)) => {
                    Err(error).with_context(|| format!("Cannot start the {name} manager seat"))
                }
                Err(OpenError::Stopped(error)) => Err(error),
                Err(OpenError::Unreadable(_) | OpenError::Exited(_)) => Err(info.stopped()),
                Err(OpenError::NotJson { line, error }) => Err(info.not_json(&line, error)),
                Err(OpenError::Unrecognised { line }) => {
                    Err(info.unrecognised(None, &line, Status::Ready))
                }
                Err(OpenError::Refused(answer) | OpenError::Unexpected(answer)) => Err(info
                    .record_and_check(None, &answer.line, &answer.response, Status::Ready)
                    .expect_err("refused or unexpected start line cannot match ready")),
                Err(error) => Err(error.into()),
            }
        })?;
        Ok(Self { info, session })
    }

    /// Send `request` and require a reply with `status`.
    pub fn request(&mut self, request: &Request, status: Status) -> Result<Value> {
        let line = request.to_string();
        let check = self.info.deadline(self.info.timeout, SeatInfo::stopped);
        match self.session.request_line(&line, check) {
            Ok(Reply::Answer(answer)) => {
                self.info
                    .record_and_check(Some(&line), &answer.line, &answer.response, status)?;
                Ok(answer.response)
            }
            Ok(Reply::Ended(_)) | Err(RequestError::Unreadable(_)) => Err(self.info.stopped()),
            Err(RequestError::Stopped(error)) => Err(error),
            Err(RequestError::NotJson { line, error }) => Err(self.info.not_json(&line, error)),
            Err(RequestError::Unrecognised { line: reply, .. }) => {
                Err(self.info.unrecognised(Some(&line), &reply, status))
            }
        }
    }

    /// End the session: `quit` → `bye`, then a zero exit status within five seconds.
    pub fn quit(mut self) -> Result<()> {
        self.request(&Request::Quit {}, Status::Bye)?;
        let failed = |info: &SeatInfo| anyhow!(info.message("failed at exit"));
        match self
            .session
            .wait_exit(self.info.deadline(Duration::from_secs(5), failed))
        {
            Ok(status) if status.success() => Ok(()),
            Err(WaitError::Stopped(error)) => Err(error),
            Ok(_) | Err(_) => Err(failed(&self.info)),
        }
    }

    /// Python's `activate`: press `target`, which must be on screen in the settled
    /// position, and return the observation that follows.
    pub fn activate(&mut self, target: Target<&str>) -> Result<Value> {
        self.activate_control(target)
            .map(|(_, observation)| observation)
    }

    /// [`activate`](Self::activate), also returning the control pressed, as it was
    /// listed before the press: what `native_game_two.activate` recorded in its trace.
    pub fn activate_control(&mut self, target: Target<&str>) -> Result<(Value, Value)> {
        let before = self.observe()?;
        // The first control with that name, which must be on screen; unlike `named`,
        // a later on-screen control of the same name does not make it reachable.
        let control = controls(&before).find(|control| control[target.member()] == target.name());
        let Some(control) = control.filter(|control| truthy(&control["on_screen"])) else {
            bail!(
                "{} cannot reach {} {}",
                self.info.name,
                target.member(),
                target.name()
            );
        };
        let control = control.clone();
        let after = self.press(revision(&before)?, target)?;
        Ok((control, after["observation"].clone()))
    }

    /// Python's `native_game_two.play`: inspect `identity` in the hand, then play it,
    /// each through the route's `press` (`activate`, or `choose` with its trace).
    pub fn play<T>(
        &mut self,
        identity: &str,
        mut press: impl FnMut(&mut Self, Target<&str>) -> Result<T>,
    ) -> Result<T> {
        press(self, Target::Component(&format!("inspect-{identity}")))?;
        press(self, Target::Choice(&format!("play-{identity}")))
    }

    /// Send `activate` for `target` at `revision` and require `activated`, without
    /// [`activate`](Self::activate)'s reachability check.
    pub fn press(&mut self, revision: u64, target: Target<&str>) -> Result<Value> {
        self.request(&target.request(revision), Status::Activated)
    }

    /// Python's `native_signing.refuse`: activating `choice` at `revision` must be
    /// refused with an answer that contains `message`. Only a refusal counts, as
    /// Python caught only the `RuntimeError` of an unexpected status; any other
    /// failure, such as an unreadable answer, fails as itself.
    pub fn refuse(&mut self, revision: u64, choice: &str, message: &str) -> Result<()> {
        let refusal = self.refusal(revision, choice)?;
        ensure!(refusal.contains(message), "{refusal}");
        Ok(())
    }

    /// The text of the refusal that activating `choice` at `revision` must meet, for a
    /// route that reads it otherwise than [`refuse`](Self::refuse), as Glove's
    /// casefolded reason does.
    pub fn refusal(&mut self, revision: u64, choice: &str) -> Result<String> {
        match self.press(revision, Target::Choice(choice)) {
            Ok(_) => bail!("The manager incorrectly activated {choice}."),
            Err(error) => error.downcast::<Refusal>().map(|Refusal(text)| text),
        }
    }

    /// Rest the seat's pointer on `component` at `revision`: Python's `point` request.
    pub fn point(&mut self, revision: u64, component: &str) -> Result<Value> {
        let request = Request::Point {
            revision,
            component: Some(component.to_owned()),
            choice: None,
        };
        self.request(&request, Status::Pointed)
    }

    /// Send `key` at `revision`, naming the `focused` control when given, and
    /// require `pressed`.
    pub fn key(&mut self, revision: u64, key: &str, focused: Option<&str>) -> Result<Value> {
        self.request(
            &Request::Key {
                key: key.to_owned(),
                revision,
                focused: focused.map(str::to_owned),
            },
            Status::Pressed,
        )
    }

    /// Observe the settled, current position: settle first if the seat is still moving.
    pub fn observe(&mut self) -> Result<Value> {
        let mut reply = self.request(&Request::Observe {}, Status::Observed)?;
        if reply["settled"] != true {
            self.request(&Request::Settle { steps: None }, Status::Settled)?;
            reply = self.request(&Request::Observe {}, Status::Observed)?;
        }
        ensure!(
            reply["settled"] == true && !truthy(&reply["table"]["refresh_error"]),
            "Could not observe the settled, current position"
        );
        Ok(reply)
    }
}

/// Python's truth value of a decoded JSON value.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(members) => !members.is_empty(),
    }
}

/// One JSON text rewritten as Python's `json.dumps(json.loads(text))` writes it:
/// members in their order, `", "` and `": "` between them, every character outside
/// printable ASCII escaped, and numbers as Python reads and prints them.
///
/// It stays, rather than serde_json's compact text, because text is read byte for
/// byte: game one's Save leak check searches the observation for `"identity": "…"`
/// as Python wrote it, the `controls.json` that game two writes keeps Python's escaping, and
/// `tools/tests/seat.rs` asserts each transcript line. Python defined the format
/// (`scripts/native_*.py`, readable at commit `ca9a65f`).
pub fn python_json(text: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut rest = text.trim();
    while let Some(first) = rest.chars().next() {
        match first {
            ' ' | '\t' | '\n' | '\r' => rest = &rest[1..],
            ',' | ':' => {
                out.push(first);
                out.push(' ');
                rest = &rest[1..];
            }
            '{' | '}' | '[' | ']' => {
                out.push(first);
                rest = &rest[1..];
            }
            '"' => {
                let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<String>();
                let string = stream.next().context("Unterminated JSON string")??;
                python_string(&mut out, &string);
                rest = &rest[stream.byte_offset()..];
            }
            _ => {
                let end = rest
                    .find([',', ':', '}', ']', ' ', '\t', '\n', '\r'])
                    .unwrap_or(rest.len());
                let token = &rest[..end];
                match token {
                    "true" | "false" | "null" => out.push_str(token),
                    "-0" => out.push('0'),
                    _ if token.contains(['.', 'e', 'E']) => {
                        out.push_str(&python_float(
                            token
                                .parse()
                                .with_context(|| format!("Invalid JSON number {token}"))?,
                        ));
                    }
                    _ => {
                        token
                            .parse::<i128>()
                            .with_context(|| format!("Invalid JSON number {token}"))?;
                        out.push_str(token);
                    }
                }
                rest = &rest[end..];
            }
        }
    }
    Ok(out)
}

/// `json.dumps(members, indent=2)` with the members in Python's order, plus its
/// trailing newline.
pub fn python_indented(members: &[(&str, Value)]) -> Result<String> {
    let mut text = String::from("{\n");
    for (index, (key, value)) in members.iter().enumerate() {
        let value = serde_json::to_string_pretty(value)?.replace('\n', "\n  ");
        let separator = if index + 1 < members.len() { "," } else { "" };
        text += &format!("  {}: {value}{separator}\n", json!(key));
    }
    Ok(text + "}\n")
}

fn python_string(out: &mut String, text: &str) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(character),
            _ => {
                let mut units = [0; 2];
                for unit in character.encode_utf16(&mut units) {
                    write!(out, "\\u{unit:04x}").unwrap();
                }
            }
        }
    }
    out.push('"');
}

/// Python's `repr` of a float: the shortest round-trip digits, with an exponent below
/// 1e-4 and from 1e16, written as `e-05` or `e+16`.
fn python_float(value: f64) -> String {
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    let text = format!("{value:?}");
    match text.split_once('e') {
        None => text,
        Some((mantissa, exponent)) => {
            let (sign, digits) = match exponent.strip_prefix('-') {
                Some(digits) => ('-', digits),
                None => ('+', exponent),
            };
            format!("{mantissa}e{sign}{digits:0>2}")
        }
    }
}
