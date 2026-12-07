//! The ordinary desktop game on the isolated X11 display: launch, find the window
//! by process, xdotool input, capture through the shared client-window reader and
//! close through the window manager's close request.
use crate::{
    checks::Part,
    wait::{self, TIMEOUT, wait_for},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use image::RgbImage;
use std::{
    ffi::OsStr,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};
use unfolded_dev_tools::{
    process::{Completion, OwnedChild, check_interrupt, interrupted, pause},
    window_capture,
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        damage::{ConnectionExt as _, ReportLevel},
        xproto::{ClientMessageEvent, ConfigureWindowAux, ConnectionExt, EventMask, Window},
    },
    rust_connection::RustConnection,
    wrapper::GrabServer,
};

/// `window`'s client pixels from its origin, `width × height`.
fn grab(
    connection: &RustConnection,
    window: Window,
    (width, height): (u32, u32),
) -> Result<RgbImage> {
    let frame = window_capture::capture(
        connection,
        window,
        u16::try_from(width)?,
        u16::try_from(height)?,
    )?;
    RgbImage::from_raw(width, height, frame.into_rgb()).context("Incomplete X11 capture")
}

/// The window every launch opens before a route resizes it.
pub const GAME_SIZE: (u32, u32) = (1280, 800);

/// Run xdotool, refusing a call that takes over five seconds. The Python harness
/// defined this (`scripts/native_*.py`, readable at commit `ca9a65f`).
pub fn xdotool(args: &[&str]) -> Result<String> {
    let output = run(Command::new("xdotool").args(args), Duration::from_secs(5))?;
    if !output.status.success() {
        bail!(
            "xdotool {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

/// Run `command` to completion with its output captured, refusing a run that takes
/// longer than `timeout`, as Python's `subprocess.run(…, timeout=…)`. Both pipes are
/// read while it runs, so a command that writes more than a pipe holds still ends.
pub fn run(command: &mut Command, timeout: Duration) -> Result<Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Cannot run {command:?}"))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    thread::scope(|scope| {
        let stdout = scope.spawn(|| drain(stdout));
        let stderr = scope.spawn(|| drain(stderr));
        let deadline = Instant::now() + timeout;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("{command:?} timed out after {} s", timeout.as_secs());
            }
            thread::sleep(Duration::from_millis(5));
        };
        let read = |reader: thread::ScopedJoinHandle<'_, std::io::Result<Vec<u8>>>| {
            reader
                .join()
                .map_err(|_| anyhow!("Reading {command:?}'s output panicked"))?
                .with_context(|| format!("Cannot read {command:?}'s output"))
        };
        Ok(Output {
            status,
            stdout: read(stdout)?,
            stderr: read(stderr)?,
        })
    })
}

/// Everything `pipe` holds until it closes.
fn drain(pipe: Option<impl Read>) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        pipe.read_to_end(&mut bytes)?;
    }
    Ok(bytes)
}

/// A client drawable's geometry on its root window.
pub struct Geometry {
    window: Window,
    screen: usize,
    /// Root-relative position of client pixel `(0, 0)`.
    pub origin: (i32, i32),
    /// Drawable width and height in pixels.
    pub size: (u32, u32),
}

impl Geometry {
    /// Write the six fields retained in Start Game evidence.
    pub fn write_report(&self, path: &Path) -> Result<()> {
        let Self {
            window,
            screen,
            origin: (x, y),
            size: (width, height),
        } = self;
        std::fs::write(
            path,
            format!(
                "WINDOW={window}\nX={x}\nY={y}\nWIDTH={width}\nHEIGHT={height}\nSCREEN={screen}\n"
            ),
        )?;
        Ok(())
    }
}

/// Refuse to run without the isolated display, or on one smaller than `minimum`.
pub fn check_display(launcher: &str, minimum: (u32, u32)) -> Result<()> {
    let display = std::env::var("DISPLAY")
        .ok()
        .filter(|display| !display.is_empty())
        .ok_or_else(|| anyhow!("Launch through {launcher} to start the isolated display."))?;
    let reach = || -> Result<(RustConnection, (u32, u32))> {
        let (connection, screen) = RustConnection::connect(Some(&display))?;
        let root = &connection.setup().roots[screen];
        let size = (
            u32::from(root.width_in_pixels),
            u32::from(root.height_in_pixels),
        );
        window_capture::capture(&connection, root.root, 1, 1)?;
        Ok((connection, size))
    };
    let (_, (width, height)) = reach().map_err(|error| {
        anyhow!("Could not capture the X11 display for {launcher} ({display}): {error:#}")
    })?;
    ensure!(
        width >= minimum.0 && height >= minimum.1,
        "{launcher} requires a display of at least {}x{}, found {width}x{height} on {display}.",
        minimum.0,
        minimum.1
    );
    Ok(())
}

/// The name of the Vulkan adapter the game's log reports, checked against
/// `WGPU_ADAPTER_NAME` when that is set.
fn vulkan_adapter(log: &Path) -> Result<String> {
    let text = std::fs::read_to_string(log)?;
    let marker = "AdapterInfo { name: \"";
    let name = text
        .lines()
        .flat_map(|line| {
            line.match_indices(marker)
                .map(move |(at, _)| &line[at + marker.len()..])
        })
        .find_map(|rest| {
            let (name, after) = rest.split_once('"')?;
            (!name.is_empty() && after.contains("backend: Vulkan")).then_some(name)
        })
        .ok_or_else(|| {
            anyhow!(
                "Game did not report a Vulkan adapter. See {}",
                log.display()
            )
        })?;
    if let Ok(requested) = std::env::var("WGPU_ADAPTER_NAME")
        && !requested.is_empty()
        && !name.to_lowercase().contains(&requested.to_lowercase())
    {
        bail!(
            "Requested {requested}, game used {name}. See {}",
            log.display()
        );
    }
    Ok(name.to_owned())
}

struct Opponent<'a> {
    provider: &'a str,
    manager_name: Option<&'a str>,
    socket_dir: Option<&'a Path>,
    manager_dir: Option<&'a Path>,
}

/// How a route launches the desktop game: Python's `launch()` and its defaults. The
/// default Buy Round route launches with no seat and no window move, so both stay
/// optional.
pub struct Launch<'a> {
    /// `scripts/play-two-seats` on the caller's own display; see [`Launch::caller_display`].
    caller: bool,
    executable: &'a Path,
    save: &'a Path,
    log: &'a Path,
    title: &'a str,
    mode: &'a [&'a str],
    seat: Option<&'a str>,
    assets: Option<&'a Path>,
    opponent: Option<Opponent<'a>>,
    origin: Option<(i32, i32)>,
    startup: Duration,
}

impl<'a> Launch<'a> {
    /// `executable --save save`, its output in `log`, found by the exact window
    /// `title` (an xdotool name pattern without its anchors) within Python's 12 s.
    pub fn new(executable: &'a Path, save: &'a Path, log: &'a Path, title: &'a str) -> Self {
        Self {
            caller: false,
            executable,
            save,
            log,
            title,
            mode: &[],
            seat: None,
            assets: None,
            opponent: None,
            origin: None,
            startup: TIMEOUT,
        }
    }

    /// The launch mode, such as `--review-buy-round`.
    pub fn mode(self, mode: &'a [&'a str]) -> Self {
        Self { mode, ..self }
    }

    /// The manager the window plays for, `--seat`.
    pub fn seat(self, seat: &'a str) -> Self {
        Self {
            seat: Some(seat),
            ..self
        }
    }

    /// The owner-local art collection, `--assets`, when one is given.
    pub fn assets(self, assets: Option<&'a Path>) -> Self {
        Self { assets, ..self }
    }

    /// Launch with an opt-in opposing manager (`--opponent` plus optional `--manager-name`,
    /// `--socket-dir`, and `--manager-dir`).
    pub fn opponent(
        self,
        provider: &'a str,
        manager_name: Option<&'a str>,
        socket_dir: Option<&'a Path>,
        manager_dir: Option<&'a Path>,
    ) -> Self {
        Self {
            opponent: Some(Opponent {
                provider,
                manager_name,
                socket_dir,
                manager_dir,
            }),
            ..self
        }
    }

    /// Move the window here and require it to be there.
    pub fn origin(self, origin: (i32, i32)) -> Self {
        Self {
            origin: Some(origin),
            ..self
        }
    }

    /// How long the window may take to appear.
    pub fn startup(self, startup: Duration) -> Self {
        Self { startup, ..self }
    }

    /// Launch as Python's `scripts/play-two-seats` did on the caller's own display:
    /// the game keeps the caller's environment and standard input, and its window is
    /// the first visible one whose title starts with `title`.
    pub fn caller_display(self) -> Self {
        Self {
            caller: true,
            ..self
        }
    }

    fn build_command(&self) -> Command {
        let mut command = Command::new(self.executable);
        command.arg("--save").arg(self.save).args(self.mode);
        if let Some(seat) = self.seat {
            command.args(["--seat", seat]);
        }
        if let Some(assets) = self.assets {
            command.arg("--assets").arg(assets);
        }
        if let Some(opponent) = &self.opponent {
            command.args(["--opponent", opponent.provider]);
            if let Some(name) = opponent.manager_name {
                command.args(["--manager-name", name]);
            }
            if let Some(socket_dir) = opponent.socket_dir {
                command.arg("--socket-dir").arg(socket_dir);
            }
            if let Some(manager_dir) = opponent.manager_dir {
                command.arg("--manager-dir").arg(manager_dir);
            }
        }
        command
    }

    /// Start the game, its output in the log, and wait for its window by process.
    /// Return the running game and its window. A game that exits first fails the wait.
    pub fn open(&self) -> Result<(OwnedChild, String)> {
        let mut command = self.build_command();
        let output = File::create(self.log)?;
        if !self.caller {
            command
                .env_remove("WAYLAND_DISPLAY")
                .env("RUST_LOG", "info")
                .stdin(Stdio::null());
        }
        command.stdout(output.try_clone()?).stderr(output);
        let mut game = OwnedChild::spawn(&mut command).context("Cannot start the game")?;
        drop(command);
        let log = self.log.display();
        let pid = game.id().to_string();
        let mut search = vec!["search", "--onlyvisible", "--all"];
        let title = if self.caller {
            search.extend(["--limit", "1"]);
            format!("^{}", self.title)
        } else {
            format!("^{}$", self.title)
        };
        search.extend(["--pid", &pid, "--name", &title]);
        let window = wait_for(&format!("the game window. See {log}"), self.startup, || {
            if let Completion::Exited(status) = game.wait(Duration::ZERO)? {
                bail!("Game exited with {status}. See {log}");
            }
            let found = run(
                Command::new("xdotool").args(&search),
                Duration::from_secs(5),
            )?;
            Ok(found
                .status
                .success()
                .then(|| String::from_utf8_lossy(&found.stdout).trim().to_owned())
                .filter(|window| !window.is_empty()))
        })?;
        Ok((game, window))
    }
}

/// Connect to `display`, or to `$DISPLAY`, retrying for up to [`TIMEOUT`]. Xvfb
/// resets when its last client leaves, as when the previous window closed. During
/// the reset it refuses a connection, or drops one it has just accepted, so a
/// connection counts only once the server has answered a first request on it. An
/// interrupt ends the retry as the interrupt.
pub fn connect(display: Option<&str>) -> Result<RustConnection> {
    let attempt = || -> Result<RustConnection> {
        let (connection, _) = RustConnection::connect(display)?;
        connection.get_input_focus()?.reply()?;
        Ok(connection)
    };
    let mut refused = None;
    wait_for("the isolated X11 display", TIMEOUT, || {
        Ok(attempt().map_err(|error| refused = Some(error)).ok())
    })
    .map_err(|error| match refused.take() {
        Some(cause) if !interrupted() => {
            anyhow!("Could not connect to the isolated X11 display: {cause:#}")
        }
        _ => error,
    })
}

/// A running desktop game and its verified window. Dropping it ends the game's
/// process group.
pub struct Desktop {
    connection: RustConnection,
    pub window: Window,
    log: PathBuf,
    game: OwnedChild,
}

/// The whole frames [`Desktop::press_directly`] waits for after the pointer arrives.
/// The first may have been simulated before the arrival, and with pipelined
/// rendering so may the second; a frame queued for presentation could delay the
/// count once more. Four held where the old press lost every time, in a game stopped
/// for 250 ms at a time at 3840 × 2160 (#167).
const FRAMES_AFTER_ARRIVAL: usize = 4;

impl Desktop {
    pub fn launch(launch: Launch<'_>) -> Result<Self> {
        // Connecting before the game starts keeps the server up for the game.
        let connection = connect(None)?;
        let (game, window) = launch.open()?;
        let log = launch.log.display();
        let adapter = vulkan_adapter(launch.log)?;
        report_vulkan_adapter(launch.log.file_stem().unwrap_or_default(), &adapter);
        if let Some((x, y)) = launch.origin {
            xdotool(&[
                "windowmove",
                "--sync",
                &window,
                &x.to_string(),
                &y.to_string(),
            ])?;
        }
        connection
            .damage_query_version(1, 1)?
            .reply()
            .context("The isolated X11 display has no Damage extension")?;
        let desktop = Self {
            connection,
            window: window.parse().context("xdotool named an invalid window")?,
            log: launch.log.to_owned(),
            game,
        };
        desktop.raise()?;
        let Geometry { origin, size, .. } = desktop.geometry()?;
        ensure!(
            size == GAME_SIZE,
            "Expected the default 1280x800 window, found {}x{}",
            size.0,
            size.1
        );
        if let Some(expected) = launch.origin {
            ensure!(
                origin == expected,
                "Expected window {window} at {expected:?}, found {origin:?}. See {log}"
            );
        }
        Ok(desktop)
    }

    /// Read the current client geometry on the open X11 connection.
    pub fn geometry(&self) -> Result<Geometry> {
        let geometry = window_capture::geometry(&self.connection, self.window)?;
        let (x, y) = geometry.origin;
        let (width, height) = geometry.size;
        Ok(Geometry {
            window: self.window,
            screen: geometry.screen,
            origin: (x.into(), y.into()),
            size: (width.into(), height.into()),
        })
    }

    /// Resize the client and wait until it reports the new size.
    pub fn resize(&self, (width, height): (u32, u32)) -> Result<()> {
        self.resize_to(
            (width, height),
            None,
            &format!("an actual {width} × {height} client"),
        )
    }

    /// Resize the client and wait for the game's redraw to reach its new bottom edge.
    pub fn resize_sync(&self, (width, height): (u32, u32)) -> Result<()> {
        self.wait_for_damage(
            1,
            &format!("a complete {width} × {height} redraw after resize"),
            Some((width, height)),
        )
    }

    /// Resize the client to `size`, then wait, as `description`, until the client has
    /// that size and, when `origin` is given, that position: Python's wait on
    /// `client_bounds(window)`. A timeout names the part that last failed.
    pub fn resize_to(
        &self,
        (width, height): (u32, u32),
        origin: Option<(i32, i32)>,
        description: &str,
    ) -> Result<()> {
        self.resize_sync((width, height))?;
        wait::wait_checked(description, TIMEOUT, || {
            let geometry = self.geometry()?;
            Ok(if geometry.size != (width, height) {
                Err("size")
            } else if origin.is_some_and(|origin| geometry.origin != origin) {
                Err("position")
            } else {
                Ok(())
            })
        })
    }

    /// Raise and focus the window, as every launch does: the Python routes'
    /// `xdotool("windowraise", window, "windowfocus", "--sync", window)`.
    ///
    /// In Xvfb without a compositor, raising a window that overlaps another does not
    /// replace the covered window's pixels on screen until the raised window presents
    /// fresh frames; follow with [`wait_for_n_frames`](Self::wait_for_n_frames) before
    /// reading pixels from a newly raised overlapping window.
    pub fn raise(&self) -> Result<()> {
        let window = self.window.to_string();
        xdotool(&["windowraise", &window, "windowfocus", "--sync", &window]).map(drop)
    }

    /// Raise and focus the window, and rest the pointer in its top-left corner:
    /// Python's `native_glove.focus`. A launch only raises and focuses, as Python's
    /// `launch` did, so the pointer stays where it was.
    pub fn focus(&self) -> Result<()> {
        self.raise()?;
        let window = self.window.to_string();
        xdotool(&["mousemove", "--window", &window, "5", "4"]).map(drop)
    }

    /// The client's pixels from its origin, `width × height`.
    pub fn frame(&self, size: (u32, u32)) -> Result<RgbImage> {
        grab(&self.connection, self.window, size)
    }

    /// Capture the client until every part of `parts` holds; see [`wait::capture_when`].
    pub fn capture_when(
        &self,
        size: (u32, u32),
        path: &Path,
        parts: &[Part],
        before: Option<&RgbImage>,
    ) -> Result<RgbImage> {
        wait::capture_when(path, parts, before, false, TIMEOUT, || self.frame(size))
    }

    /// Grab the frame, run `input`, then [`capture_from`](Self::capture_from) that
    /// frame: checks that already held before the input cannot show it.
    pub fn capture_after(
        &self,
        size: (u32, u32),
        path: &Path,
        parts: &[Part],
        input: impl FnOnce() -> Result<()>,
    ) -> Result<RgbImage> {
        let before = self.frame(size)?;
        input()?;
        self.capture_from(size, path, parts, &before)
    }

    /// [`capture_after`](Self::capture_after) for a check that is not a named frame
    /// check; see [`wait::capture_until`].
    pub fn capture_until_after(
        &self,
        size: (u32, u32),
        path: &Path,
        input: impl FnOnce() -> Result<()>,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        let before = self.frame(size)?;
        input()?;
        self.capture_until_from(size, path, &before, check)
    }

    /// [`capture_when`](Self::capture_when) after an input, `before` the frame
    /// grabbed just before it. That frame is kept beside the capture as
    /// `…-before.png`, for `scripts/frame-check` to reject.
    pub fn capture_from(
        &self,
        size: (u32, u32),
        path: &Path,
        parts: &[Part],
        before: &RgbImage,
    ) -> Result<RgbImage> {
        before.save(wait::before_path(path))?;
        self.capture_when(size, path, parts, Some(before))
    }

    /// [`capture_from`](Self::capture_from) for a check that is not a named frame
    /// check; see [`wait::capture_until`].
    pub fn capture_until_from(
        &self,
        size: (u32, u32),
        path: &Path,
        before: &RgbImage,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        before.save(wait::before_path(path))?;
        let grab = || self.frame(size);
        wait::capture_until(path, Some(before), false, TIMEOUT, grab, check)
    }

    /// [`capture_when`](Self::capture_when) that fails at once once the game has
    /// exited, as game one's `opening_rendered` polled the game with every frame.
    pub fn capture_running(
        &mut self,
        size: (u32, u32),
        path: &Path,
        parts: &[Part],
    ) -> Result<RgbImage> {
        use std::os::unix::process::ExitStatusExt;
        // Python grabbed the frame, then polled the game in its check. Its root-window
        // grab could not fail once the game had gone; a window grab can, so the poll
        // decides first whatever the grab returned.
        let grab = || {
            let frame = grab(&self.connection, self.window, size);
            if let Completion::Exited(status) = self.game.wait(Duration::ZERO)? {
                // Python's `poll()`: the exit code, or minus the signal.
                let code = status.code().or(status.signal().map(|signal| -signal));
                bail!(
                    "Game exited with status {}. See {}",
                    code.unwrap_or_default(),
                    self.log.display()
                );
            }
            frame
        };
        wait::capture_when(path, parts, None, false, TIMEOUT, grab)
    }

    /// Capture the client until it is settled and every part of `parts` holds; see
    /// [`wait::capture_when`].
    pub fn capture_settled(
        &self,
        size: (u32, u32),
        path: &Path,
        parts: &[Part],
    ) -> Result<RgbImage> {
        wait::capture_when(path, parts, None, true, TIMEOUT, || self.frame(size))
    }

    /// Capture the client until `check` finds no failing part; see
    /// [`wait::capture_until`].
    pub fn capture_until(
        &self,
        size: (u32, u32),
        path: &Path,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        wait::capture_until(path, None, false, TIMEOUT, || self.frame(size), check)
    }

    /// Click at client pixel `(x, y)`. A new board ignores the pointer until it moves,
    /// so arrive from beside the target.
    pub fn click(&self, (x, y): (i64, i64), button: u8) -> Result<()> {
        let window = self.window.to_string();
        let (near_x, near_y, x, y, button) = (
            (x - 3).to_string(),
            (y - 3).to_string(),
            x.to_string(),
            y.to_string(),
            button.to_string(),
        );
        xdotool(&[
            "mousemove",
            "--window",
            &window,
            &near_x,
            &near_y,
            "sleep",
            "0.1",
            "mousemove",
            "--window",
            &window,
            &x,
            &y,
            "sleep",
            "0.15",
            "mousedown",
            &button,
            "sleep",
            "0.2",
            "mouseup",
            &button,
        ])?;
        pause(Duration::from_millis(350))
    }

    /// Move the pointer to client pixel `(x, y)` without pressing, as Python's `move`.
    pub fn move_pointer(&self, (x, y): (i64, i64)) -> Result<()> {
        let window = self.window.to_string();
        xdotool(&[
            "mousemove",
            "--window",
            &window,
            &x.to_string(),
            &y.to_string(),
        ])
        .map(drop)
    }

    /// Python's `native_signing.press`: jump straight to client pixel `(x, y)`, then
    /// press and release the primary button there and return at once. Unlike
    /// [`click`](Self::click), it neither arrives from beside the target nor pauses
    /// after the release, so it suits a board that already follows the pointer.
    ///
    /// Bevy clicks only what the pointer hovered in the frame before the release, so
    /// a press whose arrival and release fall in one long frame is lost, as one in a
    /// fresh window or a loaded machine was (#167). The press therefore waits until
    /// the game has drawn [`FRAMES_AFTER_ARRIVAL`] whole frames since the arrival.
    /// Because it returns immediately after `mouseup` without waiting for Bevy to
    /// process the release, do not move the pointer off the control on the very next
    /// call: at 3840 × 2160 the move can land in the same frame as `mouseup` and
    /// drop the click (#174).
    pub fn press_directly(&self, point: (i64, i64)) -> Result<()> {
        self.move_pointer(point)?;
        self.wait_for_frames()?;
        xdotool(&["mousedown", "1", "sleep", "0.09", "mouseup", "1"]).map(drop)
    }

    /// Block until the game has presented [`FRAMES_AFTER_ARRIVAL`] whole frames to the
    /// window since the call.
    fn wait_for_frames(&self) -> Result<()> {
        self.wait_for_n_frames(
            FRAMES_AFTER_ARRIVAL,
            &format!("{FRAMES_AFTER_ARRIVAL} whole frames after the pointer arrived"),
        )
    }

    /// Block until the game has presented `count` whole frames to the window since the
    /// call. The game draws a large frame as several strips from the top, each its own
    /// Damage rectangle (eight at 3840 × 2160), so a frame counts when a rectangle
    /// reaches the window's bottom edge. The Damage object lives only for the wait, so
    /// no reports queue up between calls. It polls every 2 ms, not at [`wait_for`]'s
    /// pace, since a press or overlapping window raise waits on it.
    pub fn wait_for_n_frames(&self, count: usize, description: &str) -> Result<()> {
        self.wait_for_damage(count, description, None)
    }

    fn wait_for_damage(
        &self,
        count: usize,
        description: &str,
        target_size: Option<(u32, u32)>,
    ) -> Result<()> {
        let damage = self.connection.generate_id()?;
        self.connection
            .damage_create(damage, self.window, ReportLevel::RAW_RECTANGLES)?
            .check()?;
        let counted = wait::timed(description, || {
            let deadline = Instant::now() + TIMEOUT;
            let first_sequence = if let Some((width, height)) = target_size {
                // Configure on the Damage connection. Hold the isolated server only
                // for this request so the game can first draw at UngrabServer:
                // subscription and resize damage carry an earlier request sequence.
                let server = GrabServer::grab(&self.connection)?;
                let resize = self.connection.configure_window(
                    self.window,
                    &ConfigureWindowAux::new().width(width).height(height),
                )?;
                let sequence = resize.sequence_number();
                resize.check()?;
                drop(server);
                self.connection.flush()?;
                sequence + 1
            } else {
                0
            };
            let mut frames = 0;
            while frames < count {
                if Instant::now() > deadline {
                    bail!(
                        "Timed out waiting for {description} ({frames} drawn). See {}",
                        self.log.display()
                    );
                }
                match self.connection.poll_for_event_with_sequence()? {
                    Some((Event::DamageNotify(notify), sequence))
                        if notify.damage == damage && sequence >= first_sequence =>
                    {
                        let bottom = i32::from(notify.area.y) + i32::from(notify.area.height);
                        let size = (
                            u32::from(notify.geometry.width),
                            u32::from(notify.geometry.height),
                        );
                        if target_size.is_none_or(|target| target == size)
                            && bottom >= i32::from(notify.geometry.height)
                        {
                            frames += 1;
                        }
                    }
                    Some(_) => {}
                    None => pause(Duration::from_millis(2))?,
                }
            }
            Ok(())
        });
        self.connection.damage_destroy(damage)?;
        self.connection.flush()?;
        counted
    }

    /// Press keys on the focused window, as `xdotool key` names them.
    pub fn key(&self, keys: &[&str]) -> Result<()> {
        let mut args = vec!["key"];
        args.extend(keys);
        xdotool(&args).map(drop)
    }

    /// Ask the game to close as a window manager would, with `WM_DELETE_WINDOW`, and
    /// require it to exit successfully within eight seconds.
    pub fn close(mut self) -> Result<()> {
        let atom = |name: &[u8]| -> Result<u32> {
            Ok(self.connection.intern_atom(false, name)?.reply()?.atom)
        };
        let (protocols, delete) = (atom(b"WM_PROTOCOLS")?, atom(b"WM_DELETE_WINDOW")?);
        let message = ClientMessageEvent::new(32, self.window, protocols, [delete, 0, 0, 0, 0]);
        self.connection
            .send_event(false, self.window, EventMask::NO_EVENT, message)
            .map_err(anyhow::Error::from)
            .and_then(|cookie| Ok(cookie.check()?))
            .context("Could not send the window close message")?;
        self.connection.flush()?;
        match self.game.wait(Duration::from_secs(8))? {
            Completion::Exited(status) if status.success() => Ok(()),
            Completion::Exited(_) => bail!("Game did not exit successfully after the window close"),
            Completion::TimedOut => bail!(
                "Game did not exit within 8 s of the window close. See {}",
                self.log.display()
            ),
            Completion::Interrupted => check_interrupt(),
        }
    }
}

fn record_adapter_change(last: &mut Option<String>, adapter: &str) -> bool {
    if last.as_deref() == Some(adapter) {
        return false;
    }
    *last = Some(adapter.to_owned());
    true
}

fn report_vulkan_adapter(label: &OsStr, adapter: &str) {
    static LAST_ADAPTER: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    let mut last = LAST_ADAPTER
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("vulkan adapter lock");
    if record_adapter_change(&mut last, adapter) {
        println!("Vulkan adapter ({}) {adapter}", label.display());
    }
}

#[cfg(test)]
mod resize_tests;

#[cfg(test)]
mod adapter_tests {
    use super::record_adapter_change;

    #[test]
    fn reports_first_adapter_and_changes_without_repeating_identical_lines() {
        let mut last = None;
        assert!(record_adapter_change(
            &mut last,
            "NVIDIA GeForce RTX 2080 Ti"
        ));
        assert!(!record_adapter_change(
            &mut last,
            "NVIDIA GeForce RTX 2080 Ti"
        ));
        assert!(record_adapter_change(&mut last, "llvmpipe"));
        assert!(!record_adapter_change(&mut last, "llvmpipe"));
    }

    #[test]
    fn launch_opponent_builder_is_opt_in_and_forwards_manager_flags() {
        use super::Launch;
        use std::path::Path;

        let exe = Path::new("/tmp/game");
        let save = Path::new("/tmp/series.json");
        let log = Path::new("/tmp/game.log");

        let plain = Launch::new(exe, save, log, "Title").seat("sf");
        let plain_args: Vec<String> = plain
            .build_command()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(plain_args, ["--save", "/tmp/series.json", "--seat", "sf"]);

        let sock_dir = Path::new("/tmp/socks");
        let mgr_dir = Path::new("/tmp/mgrs");
        let with_opp = Launch::new(exe, save, log, "Title").seat("sf").opponent(
            "codex",
            Some("Casey Stengel"),
            Some(sock_dir),
            Some(mgr_dir),
        );
        let opp_args: Vec<String> = with_opp
            .build_command()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            opp_args,
            [
                "--save",
                "/tmp/series.json",
                "--seat",
                "sf",
                "--opponent",
                "codex",
                "--manager-name",
                "Casey Stengel",
                "--socket-dir",
                "/tmp/socks",
                "--manager-dir",
                "/tmp/mgrs",
            ]
        );
    }
}
