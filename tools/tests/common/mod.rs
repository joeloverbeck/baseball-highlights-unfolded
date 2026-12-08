//! What the harness tests share: evidence directories traced to a commit,
//! `baseball-tools frame-check` itself, and the lock around tests that write
//! executables and run them.
// Each test crate uses only some of these.
#![allow(dead_code)]
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{Mutex, MutexGuard},
};

/// Hold this from writing an executable until it has run, and while starting any
/// other process in the same test binary (docs/foundation/engineering.md). A process
/// forked by another test thread while a script is still open for writing would make
/// running it fail with "Text file busy".
pub fn scripts() -> MutexGuard<'static, ()> {
    static SCRIPTS: Mutex<()> = Mutex::new(());
    SCRIPTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The commit a synthetic evidence directory was built from.
pub const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// Create the evidence directory `root`, with `source` as its `source.txt` line when
/// given, and return it.
pub fn traced(source: Option<&str>, root: &Path) -> PathBuf {
    fs::create_dir_all(root).unwrap();
    if let Some(text) = source {
        fs::write(root.join("source.txt"), format!("{text}\n")).unwrap();
    }
    root.to_owned()
}

/// A fresh evidence directory built from [`COMMIT`].
pub fn built() -> tempfile::TempDir {
    let scratch = tempfile::tempdir().unwrap();
    traced(Some(&format!("commit {COMMIT}")), scratch.path());
    scratch
}

/// Save `image` as `name` in the evidence directory `root` and return its path.
pub fn save(root: &Path, name: &str, image: &image::RgbImage) -> String {
    let path = root.join(name);
    image.save(&path).unwrap();
    path.display().to_string()
}

/// Run `baseball-tools frame-check` with `args`: its exit status, output and errors.
pub fn grade(args: &[&str]) -> (i32, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_baseball-tools"))
        .arg("frame-check")
        .args(args)
        .output()
        .unwrap();
    (
        status.code().unwrap(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

/// The ordinary 1280 × 800 client the default Buy Round route captures, filled with
/// a board colour that no check reads.
pub fn window() -> image::RgbImage {
    image::RgbImage::from_pixel(1280, 800, image::Rgb([12, 32, 36]))
}

/// Paint row `y` of `image` with `colour` across the columns `xs`.
pub fn paint(image: &mut image::RgbImage, y: u32, xs: std::ops::Range<u32>, colour: [u8; 3]) {
    for x in xs {
        image.put_pixel(x, y, image::Rgb(colour));
    }
}

/// Grade with per-capture details and return the exit status and output.
pub fn verdicts(check: &str, accept: &str, reject: &str) -> (i32, String) {
    let (status, stdout, _) = grade(&[check, "--verbose", "--accept", accept, "--reject", reject]);
    (status, stdout)
}

/// A `size` frame in a colour no check reads, with `colour` at each of `points`.
pub fn painted<P>(size: (u32, u32), points: &[((P, P), [u8; 3])]) -> image::RgbImage
where
    P: Copy + TryInto<u32, Error: std::fmt::Debug>,
{
    painted_on(size, image::Rgb([1, 2, 3]), points)
}

/// A `size` frame of `background`, with `colour` at each of `points`.
pub fn painted_on<P, C>(
    size: (u32, u32),
    background: image::Rgb<u8>,
    points: &[((P, P), C)],
) -> image::RgbImage
where
    P: Copy + TryInto<u32, Error: std::fmt::Debug>,
    C: Copy + Into<image::Rgb<u8>>,
{
    let mut image = image::RgbImage::from_pixel(size.0, size.1, background);
    for &((x, y), colour) in points {
        image.put_pixel(x.try_into().unwrap(), y.try_into().unwrap(), colour.into());
    }
    image
}

pub fn verdict(result: anyhow::Result<()>) -> String {
    result.map_or_else(|error| error.to_string(), |()| "ok".to_owned())
}

/// Paint `(left, top)..(right, bottom)` of `image` with `colour`.
pub fn fill(
    image: &mut image::RgbImage,
    (left, top): (u32, u32),
    (right, bottom): (u32, u32),
    colour: image::Rgb<u8>,
) {
    for y in top..bottom {
        for x in left..right {
            image.put_pixel(x, y, colour);
        }
    }
}

/// Match-study colours that the regulation, Save and extra-inning desk checks read.
pub const BOARD: image::Rgb<u8> = image::Rgb([21, 40, 47]);
pub const PAPER: image::Rgb<u8> = image::Rgb([235, 214, 176]);
pub const GOLD: image::Rgb<u8> = image::Rgb([245, 199, 122]);
pub const PANEL: image::Rgb<u8> = image::Rgb([32, 56, 62]);
pub const FRAME: image::Rgb<u8> = image::Rgb([81, 107, 101]);
/// The Dugout page's Close Dugout paper, also the closed panel's Inspect Dugout paper.
pub const DUGOUT_PAPER: image::Rgb<u8> = image::Rgb([247, 232, 204]);
/// Game one's desk colours: a disabled control, its gold and the help paper.
pub const DISABLED: image::Rgb<u8> = image::Rgb([38, 58, 61]);
pub const GLOVE_DISABLED: image::Rgb<u8> = image::Rgb([54, 78, 82]);
pub const DESK_GOLD: image::Rgb<u8> = image::Rgb([255, 197, 125]);
pub const HELP_PAPER: image::Rgb<u8> = image::Rgb([248, 238, 217]);

/// Paint `(left, top)..(right, bottom)` with more than 50 colours.
pub fn noise(image: &mut image::RgbImage, (left, top): (u32, u32), (right, bottom): (u32, u32)) {
    for y in top..bottom {
        for x in left..right {
            image.put_pixel(
                x,
                y,
                image::Rgb([(x * 7 % 251) as u8, (y * 5 % 241) as u8, 90]),
            );
        }
    }
}

/// A 1080 × 720 regulation desk as `capture_review` waits for it: the lower board at
/// (10, 636), both face borders at (78, 529) and (548, 529) and a rendered park
/// (22, 143)–(604, 483).
pub fn desk() -> image::RgbImage {
    let mut image = image::RgbImage::from_pixel(1080, 720, BOARD);
    for x in [78, 548] {
        image.put_pixel(x, 529, FRAME);
    }
    noise(&mut image, (22, 143), (604, 483));
    image
}

/// [`desk`] with both Glove outcome tickets on paper at (709, 259) and (894, 259),
/// stroked at (786, 252) and (971, 252), and the single unarmed Use Glove action at
/// (889, `action`), row 463 for `action_y=723`.
pub fn targets(action: u32) -> image::RgbImage {
    let mut image = desk();
    for (x, stroke) in [(709, 786), (894, 971)] {
        image.put_pixel(x, 259, PAPER);
        image.put_pixel(stroke, 252, PAPER);
    }
    image.put_pixel(889, action, GLOVE_DISABLED);
    image
}

/// The final Scorebook's paper points: the San Francisco row at match-study
/// (1142, 363), the same row at (1506, 363) where the two Glove targets part, and
/// the In Play revenue box at (1140, 803), where the Glove desks show their action
/// row or recent plays.
pub const SCOREBOOK_POINTS: [(u32, u32); 3] = [(642, 260), (847, 260), (641, 508)];

/// Paint the final Scorebook's [`SCOREBOOK_POINTS`] on paper.
pub fn paint_scorebook(image: &mut image::RgbImage) {
    for (x, y) in SCOREBOOK_POINTS {
        image.put_pixel(x, y, PAPER);
    }
}

/// Grade `image` against `check` with `verdict` and require it, naming the part
/// that `failed` for a rejection.
pub fn expect(check: &str, image: &image::RgbImage, verdict: &str, failed: Option<&str>) {
    let scratch = built();
    let capture = save(scratch.path(), "capture.png", image);
    grades(check, &capture, verdict, failed);
}

/// `check` gives `verdict`, `accept` or `reject`, on the capture at `capture`, with
/// `failed` as the first part a rejected frame failed.
pub fn grades(check: &str, capture: &str, verdict: &str, failed: Option<&str>) {
    let (status, stdout, _) = grade(&[check, "--verbose", &format!("--{verdict}"), capture]);
    let reason = failed.map_or(String::new(), |part| format!(" (failed: {part})"));
    assert_eq!(
        stdout,
        format!("ok       {verdict} {capture}{reason}\nFrame check holds for {check}.\n"),
        "{check} on {capture}"
    );
    assert_eq!(status, 0, "{check}");
}

/// `check` accepts `root/accept` and rejects `root/reject` at its part `failed`.
pub fn holds(root: &Path, check: &str, accept: &str, reject: &str, failed: &str) {
    let base = root.display();
    let (status, stdout) = verdicts(
        check,
        &format!("{base}/{accept}"),
        &format!("{base}/{reject}"),
    );
    assert_eq!(
        stdout,
        format!(
            "ok       accept {base}/{accept}\n\
             ok       reject {base}/{reject} (failed: {failed})\n\
             Frame check holds for {check}.\n"
        ),
        "{check}"
    );
    assert_eq!(status, 0, "{check}");
}
