//! Reusable three-socket opposing-manager test server and JSON client runner
//! shared across manager integration tests (#284, #286).
//!
//! Wraps the real `Game`, `ChoiceHost`, `TalkHost`, and `CompanionStore` behind
//! three Unix sockets (`choice.sock`, `talk.sock`, `human-talk.sock`) without
//! linking Bevy, so integration tests can drive the actual `baseball-manager-choice`,
//! `baseball-manager-talk`, and `baseball-table-talk` binaries end to end.

use baseball_highlights_unfolded::{
    Action, Game, Observation, Refusal, Seat, Submission,
    manager::{
        ChoiceHost, CompanionStore, ManagerBinding, PublicSnapshot, Table, TalkHost, companion_path,
    },
};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

static EXEC_INSTALL_LOCK: Mutex<()> = Mutex::new(());

/// Shared lock held from executable installation through execution so parallel
/// test threads cannot inherit a writable file descriptor (`ETXTBSY`).
#[allow(dead_code)]
pub fn exec_install_lock() -> MutexGuard<'static, ()> {
    EXEC_INSTALL_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct DirectTable {
    game: Game,
    settled: bool,
}

impl Table for DirectTable {
    fn game(&self) -> &Game {
        &self.game
    }

    fn settled(&self) -> bool {
        self.settled
    }

    fn commit(&mut self, submission: Submission) -> Result<(), Refusal> {
        self.game.submit(submission)
    }
}

#[derive(Clone, Copy)]
enum Channel {
    Choice,
    Talk,
    HumanTalk,
}

enum ServerMsg {
    Request {
        channel: Channel,
        line: String,
        reply: mpsc::Sender<String>,
    },
    HumanCommit {
        action: Action,
        reply: mpsc::Sender<Result<u64, String>>,
    },
    Observe {
        seat: Seat,
        reply: mpsc::Sender<Observation>,
    },
    Stop,
}

/// Live three-socket manager table hosting `ChoiceHost`, `TalkHost`, and `Game`.
pub struct ManagerServer {
    choice_socket: PathBuf,
    talk_socket: PathBuf,
    human_talk_socket: PathBuf,
    tx: mpsc::Sender<ServerMsg>,
    stop: Arc<AtomicBool>,
    handles: Vec<thread::JoinHandle<()>>,
}

impl ManagerServer {
    /// Open `save_path` and its companion file with `binding`, bind the three Unix
    /// sockets inside `socket_dir`, and start serving requests.
    pub fn start(
        save_path: &Path,
        human_seat: Seat,
        binding: ManagerBinding,
        socket_dir: &Path,
    ) -> Result<Self, String> {
        let opponent = human_seat.opponent();
        if binding.club != opponent {
            return Err(format!(
                "Opposing manager club {} must oppose human club {}.",
                binding.club.abbreviation(),
                human_seat.abbreviation()
            ));
        }
        let game = Game::open_game_one(save_path, None).map_err(|error| error.to_string())?;
        let series = game.observe(human_seat).series;
        let store = CompanionStore::open(companion_path(save_path), &series, binding)?;

        fs::create_dir_all(socket_dir)
            .map_err(|error| format!("Could not create {}: {error}", socket_dir.display()))?;
        let choice_socket = socket_dir.join("choice.sock");
        let talk_socket = socket_dir.join("talk.sock");
        let human_talk_socket = socket_dir.join("human-talk.sock");

        let (tx, rx) = mpsc::channel::<ServerMsg>();
        let stop = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::new();

        for (sock, channel) in [
            (&choice_socket, Channel::Choice),
            (&talk_socket, Channel::Talk),
            (&human_talk_socket, Channel::HumanTalk),
        ] {
            let _ = fs::remove_file(sock);
            let listener = UnixListener::bind(sock)
                .map_err(|error| format!("Could not bind {}: {error}", sock.display()))?;
            listener
                .set_nonblocking(true)
                .map_err(|error| format!("Could not configure {}: {error}", sock.display()))?;
            let tx_c = tx.clone();
            let stop_c = Arc::clone(&stop);
            handles.push(thread::spawn(move || {
                while !stop_c.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let tx_conn = tx_c.clone();
                            thread::spawn(move || handle_conn(stream, channel, tx_conn));
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            }));
        }

        let main_handle = thread::spawn(move || {
            let mut table = DirectTable {
                game,
                settled: true,
            };
            let mut choice_host: ChoiceHost<mpsc::Sender<String>> = ChoiceHost::new(opponent);
            let mut talk_host: TalkHost<mpsc::Sender<String>> = TalkHost::new(store);
            let send_all = |answers: Vec<(mpsc::Sender<String>, Value)>| {
                for (r, v) in answers {
                    let _ = r.send(v.to_string());
                }
            };
            loop {
                match rx.recv_timeout(Duration::from_millis(20)) {
                    Ok(ServerMsg::Request {
                        channel,
                        line,
                        reply,
                    }) => {
                        let now = Instant::now();
                        match channel {
                            Channel::Choice => {
                                send_all(choice_host.receive(&mut table, reply, &line, now));
                            }
                            Channel::Talk => {
                                let snap = PublicSnapshot::from_game(&table.game);
                                send_all(talk_host.receive(&snap, reply, &line, now));
                            }
                            Channel::HumanTalk => {
                                let snap = PublicSnapshot::from_game(&table.game);
                                send_all(talk_host.receive_human(&snap, reply, &line, now));
                            }
                        }
                    }
                    Ok(ServerMsg::HumanCommit { action, reply }) => {
                        let obs = table.game.observe(human_seat);
                        let res = table
                            .game
                            .submit(obs.submission(action))
                            .map(|()| table.game.revision())
                            .map_err(|refusal| refusal.to_string());
                        let now = Instant::now();
                        send_all(choice_host.poll(&table, now));
                        let _ = reply.send(res);
                    }
                    Ok(ServerMsg::Observe { seat, reply }) => {
                        let _ = reply.send(table.game.observe(seat));
                    }
                    Ok(ServerMsg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        send_all(choice_host.close("Server stopped."));
                        send_all(talk_host.close("Server stopped."));
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let now = Instant::now();
                        send_all(choice_host.settle(&mut table, now));
                        send_all(choice_host.poll(&table, now));
                        let snap = PublicSnapshot::from_game(&table.game);
                        send_all(talk_host.poll(&snap, now));
                    }
                }
            }
        });
        handles.push(main_handle);

        Ok(Self {
            choice_socket,
            talk_socket,
            human_talk_socket,
            tx,
            stop,
            handles,
        })
    }

    pub fn choice_socket(&self) -> &Path {
        &self.choice_socket
    }

    pub fn talk_socket(&self) -> &Path {
        &self.talk_socket
    }

    pub fn human_talk_socket(&self) -> &Path {
        &self.human_talk_socket
    }

    /// Commit a legal human-seat action on the live table and wake waiting choice clients.
    pub fn commit_human(&self, action: Action) -> Result<u64, String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(ServerMsg::HumanCommit { action, reply: rtx })
            .map_err(|_| "ManagerServer stopped before human commit.".to_owned())?;
        rrx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "Timed out waiting for human commit.".to_owned())?
    }

    /// Observe the live table from `seat` without modifying game state.
    #[allow(dead_code)]
    pub fn observe(&self, seat: Seat) -> Result<Observation, String> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .send(ServerMsg::Observe { seat, reply: rtx })
            .map_err(|_| "ManagerServer stopped before observe.".to_owned())?;
        rrx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "Timed out waiting for observe.".to_owned())
    }

    /// Cleanly stop the server and remove its socket files.
    pub fn shutdown(self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.tx.send(ServerMsg::Stop);
        for handle in self.handles {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.choice_socket);
        let _ = fs::remove_file(&self.talk_socket);
        let _ = fs::remove_file(&self.human_talk_socket);
    }
}

fn handle_conn(stream: UnixStream, channel: Channel, tx: mpsc::Sender<ServerMsg>) {
    stream.set_nonblocking(false).unwrap();
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        let trimmed = line.trim().to_owned();
        line.clear();
        if trimmed.is_empty() {
            continue;
        }
        let (rtx, rrx) = mpsc::channel();
        if tx
            .send(ServerMsg::Request {
                channel,
                line: trimmed,
                reply: rtx,
            })
            .is_err()
        {
            break;
        }
        if let Ok(answer) = rrx.recv_timeout(Duration::from_secs(10)) {
            let _ = writeln!(writer, "{answer}");
            let _ = writer.flush();
        } else {
            break;
        }
    }
}

/// CLI seat flag (`"sf"` or `"ny"`) for `baseball-manager-choice join` and launcher `--seat`.
pub fn seat_cli_flag(seat: Seat) -> &'static str {
    match seat {
        Seat::SanFrancisco => "sf",
        Seat::NewYork => "ny",
    }
}

/// Spawn `baseball-manager-talk wait` in a background thread and pause briefly so the
/// listener is registered before the caller triggers the event expected to wake it.
pub fn spawn_talk_wait(
    talk_bin: &Path,
    talk_socket: &str,
    session: &str,
    timeout_secs: u64,
) -> thread::JoinHandle<(i32, Value)> {
    let bin = talk_bin.to_path_buf();
    let sock = talk_socket.to_owned();
    let sess = session.to_owned();
    let timeout = timeout_secs.to_string();
    let handle = thread::spawn(move || {
        run_json_cli(
            &bin,
            &["--socket", &sock, "wait", &sess, "--timeout", &timeout],
            None,
        )
    });
    thread::sleep(Duration::from_millis(80));
    handle
}

/// Run one manager client binary and parse its JSON stdout line.
pub fn run_json_cli(bin: &Path, args: &[&str], env_pair: Option<(&str, &str)>) -> (i32, Value) {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    if let Some((key, val)) = env_pair {
        cmd.env(key, val);
    }
    let out = cmd.output().unwrap_or_else(|error| {
        panic!("Failed to execute {} {args:?}: {error}", bin.display());
    });
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8(out.stdout).unwrap();
    let parsed: Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|error| {
        panic!(
            "{} {args:?} exit={code} non-JSON stdout={stdout:?} stderr={:?}: {error}",
            bin.display(),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (code, parsed)
}
