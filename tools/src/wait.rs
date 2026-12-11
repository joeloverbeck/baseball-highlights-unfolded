//! Polling waits. With `BASEBALL_NATIVE_TIMINGS=1` each reports how long it took,
//! including a wait that timed out, as `Waited 2.203 s for …`.
use crate::checks::{Bounds, Part, first_failure};
use anyhow::{Context, Result, anyhow, bail};
use image::{RgbImage, imageops};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use unfolded_dev_tools::process::{check_interrupt, pause};

/// The default wait, which the Python harness defined (`scripts/native_*.py`,
/// readable at commit `ca9a65f`).
pub const TIMEOUT: Duration = Duration::from_secs(12);
const POLL: Duration = Duration::from_millis(150);

/// Run `wait`, then report its elapsed time when timings are on, whatever it returned.
pub fn timed<T>(description: &str, wait: impl FnOnce() -> Result<T>) -> Result<T> {
    let started = Instant::now();
    let result = wait();
    if std::env::var("BASEBALL_NATIVE_TIMINGS").as_deref() == Ok("1") {
        println!(
            "Waited {:.3} s for {description}",
            started.elapsed().as_secs_f64()
        );
    }
    result
}

/// Poll `probe` until it finds something or `timeout` passes. An interrupt ends it.
pub fn wait_for<T>(
    description: &str,
    timeout: Duration,
    probe: impl FnMut() -> Result<Option<T>>,
) -> Result<T> {
    wait_for_optional(description, timeout, probe)?
        .with_context(|| format!("Timed out waiting for {description}"))
}

/// Like [`wait_for`], with a deadline expiry reported separately from a probe error.
pub(crate) fn wait_for_optional<T>(
    description: &str,
    timeout: Duration,
    mut probe: impl FnMut() -> Result<Option<T>>,
) -> Result<Option<T>> {
    timed(description, || {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            check_interrupt()?;
            if let Some(found) = probe()? {
                return Ok(Some(found));
            }
            pause(POLL)?;
        }
        Ok(None)
    })
}

/// [`wait_for`] for a probe made of named parts: `probe` returns what it found, or
/// the name of the part that did not hold. Any failure, a timeout included, names
/// the part that last failed: `Timed out waiting for … (last frame failed: help)`.
pub fn wait_checked<T>(
    description: &str,
    timeout: Duration,
    mut probe: impl FnMut() -> Result<Result<T, &'static str>>,
) -> Result<T> {
    let mut failed = None;
    wait_for(description, timeout, || {
        Ok(probe()?.map_err(|part| failed = Some(part)).ok())
    })
    .map_err(|error| anyhow!("{error} (last frame failed: {})", failed.unwrap_or("None")))
}

/// [`wait_for`] after an input, for a local pixel wait: `probe` reads each grabbed
/// frame. It fails at once when `probe` already finds its reading on `before`, the
/// frame grabbed just before the input, since a stale frame could then pass.
pub fn found_after<T>(
    description: &str,
    before: &RgbImage,
    timeout: Duration,
    mut grab: impl FnMut() -> Result<RgbImage>,
    mut probe: impl FnMut(&RgbImage) -> Option<T>,
) -> Result<T> {
    refuse_before(description, probe(before).is_some())?;
    wait_for(description, timeout, || Ok(probe(&grab()?)))
}

/// [`found_after`] for a probe made of named parts, as [`wait_checked`]'s.
pub fn checked_after<T>(
    description: &str,
    before: &RgbImage,
    timeout: Duration,
    mut grab: impl FnMut() -> Result<RgbImage>,
    mut probe: impl FnMut(&RgbImage) -> Result<T, &'static str>,
) -> Result<T> {
    refuse_before(description, probe(before).is_ok())?;
    wait_checked(description, timeout, || Ok(probe(&grab()?)))
}

fn refuse_before(description: &str, found: bool) -> Result<()> {
    if found {
        bail!("Found {description} before the input, so it cannot show it");
    }
    Ok(())
}

fn refuse_before_capture(path: &Path, held: bool) -> Result<()> {
    if held {
        bail!(
            "The checks for {} already held before the input, so they cannot show it",
            path.display()
        );
    }
    Ok(())
}

/// Grab frames until one passes every part of `parts`, and keep the last frame
/// grabbed at `path`, whether or not the wait succeeded. A timeout names the first
/// part the last frame failed.
///
/// After an input, pass `before`, a frame grabbed just before it. The parts must fail
/// on that frame, or a stale frame could pass them without showing the input.
///
/// With `settled`, Python's `settled=True`, a frame passes only when it is identical
/// to the frame grabbed before it, so a frame still being drawn cannot. The first grab
/// then never passes, and a frame that differs from the one before it fails as
/// `settled` before its parts are checked.
pub fn capture_when(
    path: &Path,
    parts: &[Part],
    before: Option<&RgbImage>,
    settled: bool,
    timeout: Duration,
    grab: impl FnMut() -> Result<RgbImage>,
) -> Result<RgbImage> {
    capture_until(path, before, settled, timeout, grab, |image| {
        first_failure(parts, image)
    })
}

/// [`capture_when`] that settles only `region` between consecutive grabs rather than
/// the whole frame. When `before` is given, `parts` are evaluated directly on `before`
/// first so a frame where they already hold is refused at once instead of failing as
/// `"settled"`.
pub fn capture_settled_within(
    path: &Path,
    (left, top, right, bottom): Bounds,
    parts: &[Part],
    before: Option<&RgbImage>,
    timeout: Duration,
    grab: impl FnMut() -> Result<RgbImage>,
) -> Result<RgbImage> {
    if let Some(before) = before {
        refuse_before_capture(path, first_failure(parts, before).is_none())?;
    }
    let mut previous: Option<RgbImage> = None;
    capture_until(path, None, false, timeout, grab, |image| {
        let slice = imageops::crop_imm(image, left, top, right - left, bottom - top).to_image();
        let steady = previous.as_ref() == Some(&slice);
        previous = Some(slice);
        if steady {
            first_failure(parts, image)
        } else {
            Some("settled")
        }
    })
}

/// Where the frame grabbed before the input captured at `path` is kept:
/// `sf-dugout.png`'s is `sf-dugout-before.png`.
pub fn before_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{stem}-before.png"))
}

/// [`capture_when`] for a check that is not a named frame check, such as a reading
/// beside a face measured on an earlier frame: `check` returns the name of the part
/// a frame fails, or nothing when the frame passes.
pub fn capture_until(
    path: &Path,
    before: Option<&RgbImage>,
    settled: bool,
    timeout: Duration,
    grab: impl FnMut() -> Result<RgbImage>,
    mut check: impl FnMut(&RgbImage) -> Option<&'static str>,
) -> Result<RgbImage> {
    try_capture_until(path, before, settled, timeout, grab, |image| {
        Ok(check(image))
    })
}

/// [`capture_until`] for a check that can fail, as a Python check that raised did: the
/// error ends the wait at once, and the frame it was raised on is kept.
pub fn try_capture_until(
    path: &Path,
    before: Option<&RgbImage>,
    settled: bool,
    timeout: Duration,
    mut grab: impl FnMut() -> Result<RgbImage>,
    mut check: impl FnMut(&RgbImage) -> Result<Option<&'static str>>,
) -> Result<RgbImage> {
    if let Some(before) = before {
        refuse_before_capture(path, check(before)?.is_none())?;
    }
    let mut latest: Option<RgbImage> = None;
    let description = format!("the expected frame. See {}", path.display());
    let result = wait_checked(&description, timeout, || {
        let frame = grab()?;
        let failed = if settled && latest.as_ref() != Some(&frame) {
            Ok(Some("settled"))
        } else {
            check(&frame)
        };
        let found = failed.map(|failed| failed.map_or_else(|| Ok(frame.clone()), Err));
        latest = Some(frame);
        found
    });
    if let Some(frame) = &latest {
        frame.save(path)?;
    }
    result
}

/// Wait, as `description`, until `save` holds exactly `expected`.
pub fn for_save(save: &Path, expected: &[u8], description: &str) -> Result<()> {
    wait_for(description, TIMEOUT, || {
        Ok((std::fs::read(save)? == expected).then_some(()))
    })
}

/// Wait, as `description`, until `save`'s digest is `expected`.
pub fn for_digest(save: &Path, expected: &str, description: &str) -> Result<()> {
    wait_for(description, TIMEOUT, || {
        Ok((unfolded_dev_tools::digest(save)? == expected).then_some(()))
    })
}
