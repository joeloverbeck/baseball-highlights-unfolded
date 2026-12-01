//! The runner-targets route's frame checks and caption comparison, against points
//! that `scripts/native_runner_targets.py`'s `design_point` and `design_rect` give.
mod common;

use baseball_tools::runner_targets::caption_kept;
use image::{Rgb, RgbImage};

const PAPER: [u8; 3] = [235, 214, 176];
const GOLD: [u8; 3] = [245, 199, 122];

/// A `size` client with `colour` at each of `points`.
fn painted(size: (u32, u32), points: &[((u32, u32), [u8; 3])]) -> RgbImage {
    let mut image = RgbImage::from_pixel(size.0, size.1, Rgb([1, 2, 3]));
    for &((x, y), colour) in points {
        image.put_pixel(x, y, Rgb(colour));
    }
    image
}

/// Each `runner_targets.*` check accepts the frame Python's `visible` accepts and
/// rejects a neighbour, naming the part that failed. Python's points at 1080 × 720:
/// the first-base row (1035, 382) and the second-base row (1035, 309) with two
/// occupied bases, the one row (1035, 309) with one, and the commit action
/// (647, 544); at 3840 × 2160 the rows are (3680, 1160) and (3680, 900) and the
/// action (2300, 1736).
#[test]
fn each_runner_check_accepts_its_frame_and_names_the_failed_part() {
    const MIN: (u32, u32) = (1080, 720);
    const MAX: (u32, u32) = (3840, 2160);
    const COMMIT: ((u32, u32), [u8; 3]) = ((647, 544), GOLD);
    let one = |row| painted(MIN, &[((1035, 309), row), COMMIT]);
    let two = |first, second| painted(MIN, &[((1035, 382), first), ((1035, 309), second), COMMIT]);
    let cases = [
        (
            "runner_targets.one_clear",
            one(PAPER),
            one(GOLD),
            "runner rows",
        ),
        (
            "runner_targets.one_first",
            one(GOLD),
            one(PAPER),
            "runner rows",
        ),
        (
            "runner_targets.one_first",
            one(GOLD),
            painted(MIN, &[((1035, 309), GOLD)]),
            "commit action",
        ),
        (
            "runner_targets.two_clear",
            two(PAPER, PAPER),
            two(GOLD, PAPER),
            "runner rows",
        ),
        (
            "runner_targets.two_first",
            two(GOLD, PAPER),
            two(PAPER, GOLD),
            "runner rows",
        ),
        (
            "runner_targets.two_second",
            two(PAPER, GOLD),
            two(GOLD, GOLD),
            "runner rows",
        ),
        (
            "runner_targets.two_both",
            two(GOLD, GOLD),
            two(GOLD, PAPER),
            "runner rows",
        ),
        (
            "runner_targets.two_both",
            painted(
                MAX,
                &[
                    ((3680, 1160), GOLD),
                    ((3680, 900), GOLD),
                    ((2300, 1736), GOLD),
                ],
            ),
            painted(
                MAX,
                &[
                    ((3680, 1160), GOLD),
                    ((3680, 900), GOLD),
                    ((2300, 1737), GOLD),
                ],
            ),
            "commit action",
        ),
    ];
    for (check, accept, reject, failed) in cases {
        let scratch = common::built();
        let accept = common::save(scratch.path(), "accept.png", &accept);
        let reject = common::save(scratch.path(), "reject.png", &reject);
        let (status, stdout) = common::verdicts(check, &accept, &reject);
        assert_eq!(
            stdout,
            format!(
                "ok       accept {accept}\nok       reject {reject} (failed: {failed})\n\
                 Frame check holds for {check}.\n"
            ),
            "{check}"
        );
        assert_eq!(status, 0, "{check}");
    }
}

/// Python compares the second-base caption's crop exactly: at 1080 × 720 its box
/// is (698, 302, 1050, 327), so one changed pixel inside it rejects and one just
/// outside it does not.
#[test]
fn the_caption_comparison_rejects_any_changed_pixel_in_its_box() {
    let initial = painted((1080, 720), &[]);
    assert!(caption_kept(&initial, &initial));
    for (point, kept) in [
        ((698, 302), false),
        ((1049, 326), false),
        ((697, 302), true),
        ((698, 301), true),
        ((1050, 326), true),
        ((1049, 327), true),
    ] {
        let frame = painted((1080, 720), &[(point, GOLD)]);
        assert_eq!(caption_kept(&frame, &initial), kept, "{point:?}");
    }
    let wide = painted((3840, 2160), &[]);
    let changed = painted((3840, 2160), &[((3731, 963), GOLD)]);
    assert!(!caption_kept(&changed, &wide));
    let outside = painted((3840, 2160), &[((3732, 963), GOLD)]);
    assert!(caption_kept(&outside, &wide));
}
