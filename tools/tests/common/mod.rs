//! What the harness tests share: evidence directories traced to a commit,
//! `baseball-tools frame-check` itself, and the lock around tests that write
//! executables and run them.
// Each test crate uses only some of these.
#![allow(dead_code)]
use baseball_tools::market::FaceBox;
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

/// A reading's point as Python prints it, `(x, y)` or `None`.
pub fn point(found: Option<(i64, i64)>) -> String {
    found.map_or("None".to_owned(), |(x, y)| format!("({x}, {y})"))
}

/// `baseball-tools frame-check check --accept accept --reject reject`: its exit
/// status and output.
pub fn verdicts(check: &str, accept: &str, reject: &str) -> (i32, String) {
    let (status, stdout, _) = grade(&[check, "--accept", accept, "--reject", reject]);
    (status, stdout)
}

/// A retained capture, as RGB.
pub fn open(path: &Path) -> image::RgbImage {
    image::open(path).unwrap().to_rgb8()
}

/// Each face's `left`, `top`, `right` and `bottom`, joined by `within`.
fn sides(faces: &[FaceBox], within: &str) -> Vec<String> {
    faces
        .iter()
        .map(|f| {
            [f.left, f.top, f.right, f.bottom]
                .map(|side| side.to_string())
                .join(within)
        })
        .collect()
}

/// Faces as Python prints a list of boxes, `[(left, top, right, bottom), …]`, or
/// `None`.
pub fn faces(found: Option<&[FaceBox]>) -> String {
    found.map_or("None".to_owned(), |faces| {
        let faces: Vec<_> = sides(faces, ", ")
            .iter()
            .map(|f| format!("({f})"))
            .collect();
        format!("[{}]", faces.join(", "))
    })
}

/// Faces as the game-two readings print them, `left,top,right,bottom;…`, or `-`.
pub fn boxes(found: Option<&[FaceBox]>) -> String {
    found.map_or("-".to_owned(), |faces| sides(faces, ",").join(";"))
}

/// A `size` frame in a colour no check reads, with `colour` at each of `points`.
pub fn painted(size: (u32, u32), points: &[((u32, u32), [u8; 3])]) -> image::RgbImage {
    painted_on(size, image::Rgb([1, 2, 3]), points)
}

/// A `size` frame of `background`, with `colour` at each of `points`.
pub fn painted_on<C: Copy + Into<image::Rgb<u8>>>(
    size: (u32, u32),
    background: image::Rgb<u8>,
    points: &[((u32, u32), C)],
) -> image::RgbImage {
    let mut image = image::RgbImage::from_pixel(size.0, size.1, background);
    for &((x, y), colour) in points {
        image.put_pixel(x, y, colour.into());
    }
    image
}

/// The client directories, those holding `marker`, under each of the `:`-separated
/// evidence `roots`, depth first in sorted order.
pub fn clients(roots: &str, marker: &str) -> Vec<PathBuf> {
    fn walk(root: &Path, marker: &str, found: &mut Vec<PathBuf>) {
        if root.join(marker).is_file() {
            found.push(root.to_owned());
        }
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        children.sort();
        for child in children.into_iter().filter(|child| child.is_dir()) {
            walk(&child, marker, found);
        }
    }
    let mut found = Vec::new();
    for root in roots.split(':').filter(|root| !root.is_empty()) {
        walk(Path::new(root), marker, &mut found);
    }
    found
}

/// A reading's result as its message, or `ok`.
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
/// Game one's desk colours: a disabled control, its gold and the help paper.
pub const DISABLED: image::Rgb<u8> = image::Rgb([38, 58, 61]);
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
/// (10, 636), both face borders at (78, 510) and (548, 510) and a rendered park
/// (22, 143)–(604, 483).
pub fn desk() -> image::RgbImage {
    let mut image = image::RgbImage::from_pixel(1080, 720, BOARD);
    for x in [78, 548] {
        image.put_pixel(x, 510, FRAME);
    }
    noise(&mut image, (22, 143), (604, 483));
    image
}

/// [`desk`] with both Glove targets on paper at (641, 257) and (862, 257), stroked
/// at (737, 252) and (957, 252), and their actions on the panel at client row
/// `action`: 470 for Python's `action_y=736`, 508 for `action_y=803`.
pub fn targets(action: u32) -> image::RgbImage {
    let mut image = desk();
    for (x, stroke) in [(641, 737), (862, 957)] {
        image.put_pixel(x, 257, PAPER);
        image.put_pixel(stroke, 252, PAPER);
        image.put_pixel(x, action, PANEL);
    }
    image
}

/// Grade `image` against `check` with `verdict` and require it, naming the part
/// that `failed` for a rejection.
pub fn expect(check: &str, image: &image::RgbImage, verdict: &str, failed: Option<&str>) {
    let scratch = built();
    let capture = save(scratch.path(), "capture.png", image);
    let (status, stdout, _) = grade(&[check, &format!("--{verdict}"), &capture]);
    let reason = failed.map_or(String::new(), |part| format!(" (failed: {part})"));
    assert_eq!(
        stdout,
        format!("ok       {verdict} {capture}{reason}\nFrame check holds for {check}.\n"),
        "{check}"
    );
    assert_eq!(status, 0, "{check}");
}
