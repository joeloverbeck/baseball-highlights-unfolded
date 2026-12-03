//! `scripts/native-stadium --camera`: focused X11 replay of the Harbor Arcade framing
//! accepted in #80. It sets up its two positions with the rules library and finds the
//! park in each frame by its clear sky, never from the game's layout code.
use crate::{
    desktop::{Desktop, Launch, xdotool},
    source::{self, Executable, evidence_directory},
    wait,
};
use anyhow::{Result, anyhow, bail};
use baseball_highlights_unfolded::{Action, Decision, Game, Seat};
use image::{Rgb, RgbImage, imageops};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use unfolded_dev_tools::{digest, process::pause};
use x11rb::{
    connection::Connection, protocol::xproto::ImageOrder, rust_connection::RustConnection,
};

const TITLE: &str = "Baseball Highlights / Expert Game 1";
const COMPACT: (u32, u32) = (1080, 720);
const WIDE: (u32, u32) = (3756, 2074);
const SKY: [u8; 3] = [42, 74, 83];
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(clap::Args)]
pub struct Args {
    /// An already built desktop binary to test instead of building one
    #[arg(long)]
    binary: Option<PathBuf>,
    /// The audited owner-local art collection
    #[arg(long)]
    assets: Option<PathBuf>,
}

pub fn run(args: Args) -> Result<ExitCode> {
    let executable = Executable::select(args.binary.as_deref(), None)?;
    review(&executable, args.assets.as_deref())?;
    Ok(ExitCode::SUCCESS)
}

fn wait_for<T>(description: &str, probe: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    wait::wait_for(description, TIMEOUT, probe)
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
    outline_above(frame, frame.height())
}

fn outline_above(frame: &RgbImage, max_y: u32) -> Option<Bounds> {
    let mut bounds = Bounds {
        left: frame.width(),
        top: frame.height(),
        right: 0,
        bottom: 0,
    };
    for (x, y, pixel) in frame.enumerate_pixels() {
        if y < max_y && !clear(pixel, 8) {
            bounds.left = bounds.left.min(x);
            bounds.top = bounds.top.min(y);
            bounds.right = bounds.right.max(x + 1);
            bounds.bottom = bounds.bottom.max(y + 1);
        }
    }
    (bounds.left < bounds.right && bounds.top < bounds.bottom).then_some(bounds)
}

struct View<'a> {
    desktop: &'a Desktop,
    size: (u32, u32),
    evidence: &'a Path,
}

impl View<'_> {
    fn frame(&self) -> Result<RgbImage> {
        self.desktop.frame(self.size)
    }

    fn capture(&self, name: &str, park: Bounds) -> Result<(Bounds, i64)> {
        pause(Duration::from_millis(400))?;
        let frame = park.crop(&self.frame()?);
        let path = self.evidence.join(format!("{name}.png"));
        frame.save(&path)?;
        let shape = outline(&frame).ok_or_else(|| anyhow!("No stadium outline"))?;
        let upper = outline_above(&frame, frame.height() / 2).unwrap_or(shape);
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
            bail!(
                "The park must fill the view with clearance at every edge. See {}",
                path.display()
            );
        }
        Ok((shape, i64::from(upper.left + upper.right)))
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

fn check_view(view: &View<'_>, centered: bool) -> Result<()> {
    let window = view.desktop.window.to_string();
    view.desktop.resize(view.size)?;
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
    let (initial, _) = view.capture("home", park)?;
    let check_limit = |pitch, label, must_center| -> Result<Bounds> {
        closest(&[pitch])?;
        let (centered_bounds, centered_x) = view.capture(label, park)?;
        if must_center {
            check_center(park, centered_bounds, view.evidence)?;
        }
        for (key, suffix, direction) in [("Right", "left", -1), ("Left", "right", 1)] {
            closest(&[pitch, key])?;
            let (bounds, orbited_x) = view.capture(&format!("{label}-{suffix}"), park)?;
            let shift = orbited_x - centered_x;
            if direction * shift * 100 < i64::from(park.width()) * 7 {
                bail!(
                    "The {suffix} orbit must move the {label} framing. See {}",
                    view.evidence.display()
                );
            }
            if must_center {
                check_center(park, bounds, view.evidence)?;
            }
        }
        Ok(centered_bounds)
    };
    let shallow = check_limit("Down", "shallow", centered)?;
    let steep = check_limit("Up", "steep", false)?;
    if shallow.width() * 100 < initial.width() * 110 || steep.width() * 100 > shallow.width() * 95 {
        bail!(
            "Closest shallow zoom must enlarge Home and pull back as tilt rises. See {}",
            view.evidence.display()
        );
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
        let (actual, _) = view.capture(label, park)?;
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
            bail!(
                "{label} must reproduce its reference framing. See {}",
                view.evidence.display()
            );
        }
    }
    Ok(())
}

fn check_center(park: Bounds, shape: Bounds, evidence: &Path) -> Result<()> {
    if shape.top.abs_diff(park.height() - shape.bottom) * 100 > park.height() * 4 {
        bail!(
            "Shallow close zoom must stay vertically centered. See {}",
            evidence.display()
        );
    }
    Ok(())
}

fn review(executable: &Executable, assets: Option<&Path>) -> Result<()> {
    let binary = executable.path.as_path();
    let (display, screen) = RustConnection::connect(None)?;
    let config = display.setup();
    let screen = &config.roots[screen];
    if config.image_byte_order != ImageOrder::LSB_FIRST
        || screen.root_depth != 24
        || u32::from(screen.width_in_pixels) < WIDE.0
        || u32::from(screen.height_in_pixels) < WIDE.1
    {
        bail!("Run through scripts/native-stadium --camera for the isolated Xvfb display");
    }
    let evidence = evidence_directory("baseball-native-camera.")?;
    println!("Camera evidence in {}", evidence.display());
    executable.record(&evidence)?;
    let digest = || digest(binary).map(|hash| format!("{hash}  {}", binary.display()));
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
        bail!("Expected SF to open the seeded Expert match");
    };
    let card = hand
        .first()
        .ok_or_else(|| anyhow!("The Visitor must have an opening hand"))?
        .card;
    game.submit(visitor.submission(Action::PlayCard { card }))?;
    // On Deck has no home-gate threat shelf, so the park outline stays vertically
    // centered at shallow close zoom. In regulation the active SF shelf sits outside
    // the home gate (#82), so check_view verifies edge clearance on the full park+shelf
    // silhouette across every orbit and pitch limit without requiring vertical symmetry.
    let assets = source::game_collection(assets);
    for (label, save, sizes, centered) in [
        ("on-deck", opening, &[COMPACT, WIDE][..], true),
        ("regulation", regulation, &[COMPACT, WIDE][..], false),
    ] {
        let before = fs::read(&save)?;
        let log = evidence.join(format!("{label}.log"));
        let desktop = Desktop::launch(
            Launch::new(binary, &save, &log, TITLE)
                .seat("sf")
                .assets(assets.as_deref())
                .startup(TIMEOUT),
        )?;
        for &size in sizes {
            let directory = evidence.join(format!("{label}-{}x{}", size.0, size.1));
            fs::create_dir(&directory)?;
            check_view(
                &View {
                    desktop: &desktop,
                    size,
                    evidence: &directory,
                },
                centered,
            )?;
        }
        if fs::read(&save)? != before {
            bail!("Camera controls changed the {label} save");
        }
    }
    if digest()? != expected_build {
        bail!("The executable changed during verification");
    }
    println!("Harbor Arcade framing passed on the On Deck desk and in regulation.");
    Ok(())
}
