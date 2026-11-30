//! Polling waits. With `BASEBALL_NATIVE_TIMINGS=1` each reports how long it took,
//! including a wait that timed out, as `Waited 2.203 s for …`.
use crate::checks::{Part, first_failure};
use anyhow::{Result, anyhow, bail};
use image::RgbImage;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use unfolded_dev_tools::process::{check_interrupt, pause};

/// The Python harness's default wait.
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
    mut probe: impl FnMut() -> Result<Option<T>>,
) -> Result<T> {
    timed(description, || {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            check_interrupt()?;
            if let Some(found) = probe()? {
                return Ok(found);
            }
            pause(POLL)?;
        }
        bail!("Timed out waiting for {description}")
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

/// Grab frames until one passes every part of `parts`, and keep the last frame
/// grabbed at `path`, whether or not the wait succeeded. A timeout names the first
/// part the last frame failed.
///
/// After an input, pass `before`, a frame grabbed just before it. The parts must fail
/// on that frame, or a stale frame could pass them without showing the input.
pub fn capture_when(
    path: &Path,
    parts: &[Part],
    before: Option<&RgbImage>,
    timeout: Duration,
    mut grab: impl FnMut() -> Result<RgbImage>,
) -> Result<RgbImage> {
    if before.is_some_and(|before| first_failure(parts, before).is_none()) {
        bail!(
            "The checks for {} already held before the input, so they cannot show it",
            path.display()
        );
    }
    let mut latest = None;
    let description = format!("the expected frame. See {}", path.display());
    let result = wait_checked(&description, timeout, || {
        let frame = grab()?;
        let found = match first_failure(parts, &frame) {
            Some(part) => Err(part),
            None => Ok(frame.clone()),
        };
        latest = Some(frame);
        Ok(found)
    });
    if let Some(frame) = &latest {
        frame.save(path)?;
    }
    result
}

/// [`capture_when`] with Python's `settled=True`: a frame passes only when it is
/// identical to the frame grabbed before it, so a frame still being drawn cannot.
/// The first grab therefore never passes, and a frame that differs from the one
/// before it fails as `settled` before its parts are checked.
pub fn capture_settled(
    path: &Path,
    parts: &[Part],
    timeout: Duration,
    mut grab: impl FnMut() -> Result<RgbImage>,
) -> Result<RgbImage> {
    let mut latest: Option<RgbImage> = None;
    let description = format!("the expected frame. See {}", path.display());
    let result = wait_checked(&description, timeout, || {
        let frame = grab()?;
        let steady = latest.as_ref() == Some(&frame);
        let found = if !steady {
            Err("settled")
        } else {
            match first_failure(parts, &frame) {
                Some(part) => Err(part),
                None => Ok(frame.clone()),
            }
        };
        latest = Some(frame);
        Ok(found)
    });
    if let Some(frame) = &latest {
        frame.save(path)?;
    }
    result
}
