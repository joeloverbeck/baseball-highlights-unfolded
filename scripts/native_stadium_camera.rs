//! Focused X11 replay of the Harbor Arcade framing accepted in #80.
use baseball_highlights_unfolded::{Action, Decision, Game, Seat};
use image::{Rgb, RgbImage, imageops};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::Builder;
use x11rb::{
    connection::Connection,
    protocol::xproto::{ConnectionExt, ImageFormat, ImageOrder},
    rust_connection::RustConnection,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const COMPACT: (u16, u16) = (1080, 720);
const WIDE: (u16, u16) = (3756, 2074);
const SKY: [u8; 3] = [42, 74, 83];

fn output(command: &mut Command) -> Result<String> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(format!("{command:?}: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn xdotool(args: &[&str]) -> Result<String> {
    output(Command::new("xdotool").args(args))
}

fn wait_for<T>(description: &str, mut probe: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    let start = Instant::now();
    let result = loop {
        match probe() {
            Ok(Some(value)) => break Ok(value),
            Ok(None) if start.elapsed() < Duration::from_secs(15) => {
                thread::sleep(Duration::from_millis(150));
            }
            Ok(None) => break Err(format!("Timed out waiting for {description}").into()),
            Err(error) => break Err(error),
        }
    };
    if env::var("BASEBALL_NATIVE_TIMINGS").as_deref() == Ok("1") {
        println!(
            "Waited {:.3} s for {description}",
            start.elapsed().as_secs_f32()
        );
    }
    result
}

struct Desktop(Child);

impl Drop for Desktop {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

impl Desktop {
    fn open(binary: &Path, assets: Option<&Path>, save: &Path, log: &Path) -> Result<(Self, u32)> {
        let mut command = Command::new(binary);
        command.args(["--seat", "sf", "--save"]).arg(save);
        if let Some(assets) = assets {
            command.arg("--assets").arg(assets);
        }
        let stdout = fs::File::create(log)?;
        let mut desktop = Self(
            command
                .env_remove("WAYLAND_DISPLAY")
                .stdout(Stdio::from(stdout.try_clone()?))
                .stderr(Stdio::from(stdout))
                .spawn()?,
        );
        let pid = desktop.0.id().to_string();
        let window: u32 = wait_for(&format!("game window. See {}", log.display()), || {
            if let Some(status) = desktop.0.try_wait()? {
                return Err(format!("Game exited with {status}. See {}", log.display()).into());
            }
            let result = Command::new("xdotool")
                .args(["search", "--onlyvisible", "--all", "--pid", &pid])
                .args(["--name", "^Baseball Highlights / Expert Game 1$"])
                .output()?;
            if result.status.success() {
                Ok(Some(String::from_utf8(result.stdout)?.trim().parse()?))
            } else {
                Ok(None)
            }
        })?;
        xdotool(&["windowfocus", "--sync", &window.to_string()])?;
        Ok((desktop, window))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl Bounds {
    fn width(self) -> u32 {
        self.right - self.left
    }

    fn height(self) -> u32 {
        self.bottom - self.top
    }

    fn crop(self, frame: &RgbImage) -> RgbImage {
        imageops::crop_imm(frame, self.left, self.top, self.width(), self.height()).to_image()
    }
}

fn clear(pixel: &Rgb<u8>, tolerance: u8) -> bool {
    pixel
        .0
        .iter()
        .zip(SKY)
        .all(|(actual, expected)| actual.abs_diff(expected) <= tolerance)
}

fn viewport(frame: &RgbImage) -> Option<Bounds> {
    // Home leaves clear sky across the viewport and down both edges. Locate the
    // longest run so the check can follow layout changes without copying UI coordinates.
    let (mut left, mut right, mut row) = (0, 0, 0);
    for (y, pixels) in frame.rows().enumerate() {
        let mut start = 0;
        for (x, pixel) in pixels.enumerate() {
            let x = x as u32;
            if !clear(pixel, 2) {
                start = x + 1;
            } else if x + 1 - start > right - left {
                (left, right, row) = (start, x + 1, y as u32);
            }
        }
    }
    if right - left < 200 {
        return None;
    }
    let clear_edges =
        |y| clear(frame.get_pixel(left + 1, y), 2) && clear(frame.get_pixel(right - 2, y), 2);
    let top = (0..row)
        .rev()
        .take_while(|y| clear_edges(*y))
        .last()
        .unwrap_or(row);
    let bottom = (row..frame.height())
        .take_while(|y| clear_edges(*y))
        .last()?
        + 1;
    (bottom - top >= 120).then_some(Bounds {
        left,
        top,
        right,
        bottom,
    })
}

fn outline(frame: &RgbImage) -> Option<Bounds> {
    let mut bounds = Bounds {
        left: frame.width(),
        top: frame.height(),
        right: 0,
        bottom: 0,
    };
    for (x, y, pixel) in frame.enumerate_pixels() {
        if !clear(pixel, 8) {
            bounds.left = bounds.left.min(x);
            bounds.top = bounds.top.min(y);
            bounds.right = bounds.right.max(x + 1);
            bounds.bottom = bounds.bottom.max(y + 1);
        }
    }
    (bounds.left < bounds.right && bounds.top < bounds.bottom).then_some(bounds)
}

struct View<'a> {
    display: &'a RustConnection,
    window: u32,
    size: (u16, u16),
    evidence: &'a Path,
}

impl View<'_> {
    fn frame(&self) -> Result<RgbImage> {
        let (width, height) = self.size;
        let reply = self
            .display
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.window,
                0,
                0,
                width,
                height,
                u32::MAX,
            )?
            .reply()?;
        if reply.depth != 24 || reply.data.len() != usize::from(width) * usize::from(height) * 4 {
            return Err("Expected a 24-bit Xvfb view with 32-bit pixels".into());
        }
        let pixels = reply
            .data
            .chunks_exact(4)
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0]]);
        RgbImage::from_raw(u32::from(width), u32::from(height), pixels.collect())
            .ok_or_else(|| "Incomplete X11 window capture".into())
    }

    fn capture(&self, name: &str, park: Bounds) -> Result<Bounds> {
        thread::sleep(Duration::from_millis(400));
        let frame = park.crop(&self.frame()?);
        let path = self.evidence.join(format!("{name}.png"));
        frame.save(&path)?;
        let shape = outline(&frame).ok_or("No stadium outline")?;
        let margins = [
            shape.left,
            shape.top,
            frame.width() - shape.right,
            frame.height() - shape.bottom,
        ];
        println!(
            "{} {} px wide, L/T/R/B {margins:?}",
            path.display(),
            shape.width()
        );
        if shape.width() < frame.width() / 2
            || margins
                .into_iter()
                .any(|margin| margin < (frame.height() / 100).max(2))
        {
            return Err(format!(
                "The park must fill the view with clearance at every edge. See {}",
                path.display()
            )
            .into());
        }
        Ok(shape)
    }
}

fn hold(keys: &[&str]) -> Result<()> {
    let mut args = Vec::new();
    for key in keys {
        args.extend(["keydown", key]);
    }
    args.extend(["sleep", "1.2"]);
    for key in keys {
        args.extend(["keyup", key]);
    }
    xdotool(&args)?;
    Ok(())
}

fn home() -> Result<()> {
    xdotool(&["key", "Home", "sleep", ".25"])?;
    Ok(())
}

fn close_zoom() -> Result<()> {
    xdotool(&["click", "--repeat", "14", "--delay", "26", "4"])?;
    Ok(())
}

fn closest(keys: &[&str]) -> Result<()> {
    home()?;
    hold(keys)?;
    close_zoom()
}

fn check_view(view: &View<'_>) -> Result<()> {
    let (width, height) = view.size;
    let window = view.window.to_string();
    xdotool(&[
        "windowsize",
        "--sync",
        &window,
        &width.to_string(),
        &height.to_string(),
    ])?;
    let geometry = view.display.get_geometry(view.window)?.reply()?;
    if (geometry.width, geometry.height) != view.size {
        return Err(format!("Expected a {width} × {height} X11 client").into());
    }
    home()?;
    // A resize can expose a partly drawn frame, so accept the viewport only
    // when two consecutive frames agree on it.
    let mut previous = None;
    let park = wait_for("rendered Home stadium", || {
        let frame = view.frame()?;
        let found = viewport(&frame).filter(|park| {
            outline(&park.crop(&frame)).is_some_and(|shape| {
                shape.width() >= park.width() / 2 && shape.height() < park.height()
            })
        });
        let stable = found.filter(|park| previous == Some(*park));
        previous = found;
        Ok(stable)
    })?;
    let x = ((park.left + park.right) / 2).to_string();
    let y = ((park.top + park.bottom) / 2).to_string();
    xdotool(&["mousemove", "--window", &window, &x, &y])?;
    let initial = view.capture("home", park)?;
    let check_limit = |pitch, label, must_center| -> Result<Bounds> {
        closest(&[pitch])?;
        let centered = view.capture(label, park)?;
        if must_center {
            check_center(park, centered, view.evidence)?;
        }
        for (key, suffix, direction) in [("Right", "left", -1), ("Left", "right", 1)] {
            closest(&[pitch, key])?;
            let bounds = view.capture(&format!("{label}-{suffix}"), park)?;
            let shift =
                i64::from(bounds.left + bounds.right) - i64::from(centered.left + centered.right);
            if direction * shift * 100 < i64::from(park.width()) * 7 {
                return Err(format!(
                    "The {suffix} orbit must move the {label} framing. See {}",
                    view.evidence.display()
                )
                .into());
            }
            if must_center {
                check_center(park, bounds, view.evidence)?;
            }
        }
        Ok(centered)
    };
    let shallow = check_limit("Down", "shallow", true)?;
    let steep = check_limit("Up", "steep", false)?;
    if shallow.width() * 100 < initial.width() * 110 || steep.width() * 100 > shallow.width() * 95 {
        return Err(format!(
            "Closest shallow zoom must enlarge Home and pull back as tilt rises. See {}",
            view.evidence.display()
        )
        .into());
    }

    closest(&["Down"])?;
    for (key, label, expected) in [
        ("Up", "tilt-steep", steep),
        ("Down", "tilt-shallow", shallow),
        ("Home", "reset", initial),
    ] {
        if key == "Home" {
            home()?;
        } else {
            hold(&[key])?;
        }
        let actual = view.capture(label, park)?;
        let max_edge_shift = [
            actual.left.abs_diff(expected.left),
            actual.top.abs_diff(expected.top),
            actual.right.abs_diff(expected.right),
            actual.bottom.abs_diff(expected.bottom),
        ]
        .into_iter()
        .max()
        .unwrap();
        if max_edge_shift > (park.height() / 100).max(2) {
            return Err(format!(
                "{label} must reproduce its reference framing. See {}",
                view.evidence.display()
            )
            .into());
        }
    }
    Ok(())
}

fn check_center(park: Bounds, shape: Bounds, evidence: &Path) -> Result<()> {
    if shape.top.abs_diff(park.height() - shape.bottom) * 100 > park.height() * 4 {
        return Err(format!(
            "Shallow close zoom must stay vertically centered. See {}",
            evidence.display()
        )
        .into());
    }
    Ok(())
}

fn review(binary: &Path, assets: Option<&Path>) -> Result<()> {
    let (display, screen) = RustConnection::connect(None)?;
    let config = display.setup();
    let screen = &config.roots[screen];
    if config.image_byte_order != ImageOrder::LSB_FIRST
        || screen.root_depth != 24
        || screen.width_in_pixels < WIDE.0
        || screen.height_in_pixels < WIDE.1
    {
        return Err(
            "Run through scripts/native-stadium --camera for the isolated Xvfb display".into(),
        );
    }
    let evidence = Builder::new()
        .prefix("baseball-native-camera.")
        .tempdir()?
        .keep();
    println!("Camera evidence in {}", evidence.display());
    let digest = || output(Command::new("sha256sum").arg(binary));
    let expected_build = digest()?;
    fs::write(
        evidence.join("inputs.sha256"),
        format!("{expected_build}\n"),
    )?;

    let opening = evidence.join("on-deck.json");
    let regulation = evidence.join("regulation.json");
    Game::open_game_one(&opening, Some(0))?;
    let mut game = Game::open_game_one(&regulation, Some(0))?;
    for seat in [Seat::SanFrancisco, Seat::NewYork] {
        game.submit(game.observe(seat).submission(Action::KeepSix))?;
    }
    let visitor = game.observe(Seat::SanFrancisco);
    let Some(Decision::PlayCard { hand, .. }) = &visitor.decision else {
        return Err("Expected SF to open the seeded Expert match".into());
    };
    let card = hand
        .first()
        .ok_or("The Visitor must have an opening hand")?
        .card;
    game.submit(visitor.submission(Action::PlayCard { card }))?;
    for (label, save, sizes) in [
        ("on-deck", opening, &[COMPACT, WIDE][..]),
        ("regulation", regulation, &[COMPACT, WIDE][..]),
    ] {
        let before = fs::read(&save)?;
        let (_desktop, window) = Desktop::open(
            binary,
            assets,
            &save,
            &evidence.join(format!("{label}.log")),
        )?;
        for &size in sizes {
            let directory = evidence.join(format!("{label}-{}x{}", size.0, size.1));
            fs::create_dir(&directory)?;
            check_view(&View {
                display: &display,
                window,
                size,
                evidence: &directory,
            })?;
        }
        if fs::read(&save)? != before {
            return Err(format!("Camera controls changed the {label} save").into());
        }
    }
    if digest()? != expected_build {
        return Err("The executable changed during verification".into());
    }
    println!("Harbor Arcade framing passed on the On Deck desk and in regulation.");
    Ok(())
}

fn main() -> Result<()> {
    let (mut binary, mut assets) = (None, None);
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let path = match arg.to_str() {
            Some("--binary") => &mut binary,
            Some("--assets") => &mut assets,
            Some("--help" | "-h") => {
                println!(
                    "Usage: scripts/native-stadium --camera [--binary PATH] [--assets DIRECTORY]"
                );
                return Ok(());
            }
            _ => return Err(format!("Unknown argument {arg:?}. Use --help.").into()),
        };
        *path = Some(PathBuf::from(args.next().ok_or("Expected a path")?));
    }
    let binary = match binary {
        Some(path) => path.canonicalize()?,
        None => PathBuf::from(output(Command::new("python3").args([
            "-B",
            "-c",
            "import sys; sys.path.insert(0, 'scripts'); from build_game import build; print(build())",
        ]))?),
    };
    review(&binary, assets.as_deref())
}
