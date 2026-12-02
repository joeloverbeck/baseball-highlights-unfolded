//! Grade a smoke's frame check against retained captures before rerunning the smoke.
//!
//! A changed check must accept the frames it targets and reject neighbouring frames.
//! Each capture is attributed to the commit that built its evidence through that
//! evidence's `source.txt`. A capture from an older layout can mislead, so pass
//! `--since` with the last commit that changed the layout. By default, report
//! wrong verdicts and counts by glob. `--verbose` shows every verdict.
//!
//! With `--baseline COMMIT`, it instead grades `--captures` with the check as built
//! now and as built at `COMMIT`, and prints only the verdicts that changed.
mod baseline;

use crate::{checks, source, wait};
use anyhow::{Context, Result};
use baseline::{Baseline, Verdict};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(clap::Args)]
pub struct Args {
    /// One check's name, e.g. order.chooser_ready, or several with --baseline
    #[arg(value_name = "CHECK", required = true)]
    checks: Vec<String>,
    /// Captures the check must accept; repeat for more
    #[arg(long, value_name = "GLOB")]
    accept: Vec<String>,
    /// Neighbouring captures the check must reject; repeat for more
    #[arg(long, value_name = "GLOB")]
    reject: Vec<String>,
    /// Fail if any accept or reject input matches nothing or a capture is skipped
    #[arg(long, conflicts_with_all = ["baseline", "baseline_harness"])]
    require_all: bool,
    /// Show per-capture success lines instead of counts by glob
    #[arg(long)]
    verbose: bool,
    /// Pair each accepted capture with its `…-before.png` sibling to reject, ignoring
    /// `*-before.png` matches in `--accept` globs
    #[arg(long, conflicts_with_all = ["baseline", "baseline_harness"])]
    with_before: bool,
    /// Skip captures built before this commit
    #[arg(long, value_name = "COMMIT")]
    since: Option<String>,
    /// Name each skipped capture and the commit it was built from, instead of
    /// counting them
    #[arg(long)]
    list_skipped: bool,
    /// Grade --captures with this check and with the check as built at COMMIT, and
    /// print only the verdicts that changed
    #[arg(long, value_name = "COMMIT", requires = "captures", conflicts_with_all = ["accept", "reject"])]
    baseline: Option<String>,
    /// An already built harness to compare with, in place of building --baseline
    #[arg(long, value_name = "PATH", hide = true, requires = "captures", conflicts_with_all = ["accept", "reject", "baseline"])]
    baseline_harness: Option<PathBuf>,
    /// The captures --baseline compares; repeat for more
    #[arg(long, value_name = "GLOB")]
    captures: Vec<String>,
}

fn refuse(message: &str) -> Result<ExitCode> {
    eprintln!("error: {message}\n\nUsage: baseball-tools frame-check [OPTIONS] <CHECK>...");
    Ok(ExitCode::from(2))
}

/// `~` and `~/…` name the home directory, as Python's `expanduser` reads them.
/// `~user/…` is left as written.
fn expand(pattern: &str) -> String {
    match (pattern.strip_prefix('~'), std::env::var("HOME")) {
        (Some(rest), Ok(home)) if rest.is_empty() || rest.starts_with('/') => home + rest,
        _ => pattern.to_owned(),
    }
}

/// The files `pattern` matches, sorted, with `~` expanded.
pub(crate) fn matches(pattern: &str) -> Result<Vec<PathBuf>> {
    let options = glob::MatchOptions {
        require_literal_leading_dot: true,
        ..Default::default()
    };
    let mut paths = glob::glob_with(&expand(pattern), options)
        .with_context(|| format!("Invalid glob {pattern}"))?
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    paths.sort();
    Ok(paths)
}

/// Why a retained capture is left out: its evidence has no traceable commit, it was
/// built before `--since`'s commit, or a sidecar marks it stale.
pub(crate) enum Skip {
    Unknown,
    Before(String),
    Stale(String),
}

impl Skip {
    /// The capture's place in [`Skip::counts`]' lines.
    pub(crate) fn index(&self) -> usize {
        match self {
            Self::Unknown => 0,
            Self::Before(_) => 1,
            Self::Stale(_) => 2,
        }
    }

    /// Why `path` cannot be graded.
    fn line(&self, label: &str, path: &Path) -> String {
        let reason = match self {
            Self::Unknown => "built from an unknown source".to_owned(),
            Self::Before(commit) => format!("built from {commit}"),
            Self::Stale(reason) => format!("marked stale: {reason}"),
        };
        format!("{label:<8} {} ({reason})", path.display())
    }

    /// `path`'s reason to be left out, if any, with `since` the oldest commit to read.
    pub(crate) fn of(path: &Path, since: Option<&str>) -> Result<Option<Self>> {
        if let Some(reason) = stale(path)? {
            return Ok(Some(Self::Stale(reason)));
        }
        Ok(match source::built_from(path) {
            None => Some(Self::Unknown),
            Some(commit) if since.is_some_and(|since| !source::descends(&commit, since)) => {
                Some(Self::Before(commit))
            }
            Some(_) => None,
        })
    }

    /// One line per nonzero count of skipped captures, by reason, after `since`.
    pub(crate) fn counts(skipped: [usize; 3], since: Option<&str>) -> Vec<String> {
        let before = format!("built before {}", since.unwrap_or_default());
        let reasons = ["built from an unknown source", &before, "marked stale"];
        skipped
            .into_iter()
            .zip(reasons)
            .filter(|(count, _)| *count > 0)
            .map(|(count, reason)| {
                let captures = if count == 1 { "capture" } else { "captures" };
                format!("skip     {count} {captures} {reason}")
            })
            .collect()
    }
}

/// The reason in `path`'s `<capture>.stale` sidecar, which marks a retained capture
/// that shows the wrong frame for its name: a stale frame an older check let through.
fn stale(path: &Path) -> Result<Option<String>> {
    let mut sidecar = path.as_os_str().to_owned();
    sidecar.push(".stale");
    match std::fs::read_to_string(&sidecar) {
        Ok(reason) => Ok(Some(reason.trim().to_owned())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => {
            Err(error).with_context(|| format!("Cannot read {}", Path::new(&sidecar).display()))
        }
    }
}

fn first_failure(check: &checks::FrameCheck, path: &Path) -> Result<Option<&'static str>> {
    let image = image::open(path)
        .with_context(|| format!("Cannot read {}", path.display()))?
        .to_rgb8();
    Ok(checks::first_failure(check.parts, &image))
}

#[derive(Default)]
struct VerdictCounts {
    ok: usize,
    wrong: usize,
}

pub fn run(args: Args) -> Result<ExitCode> {
    let comparing = args.baseline.is_some() || args.baseline_harness.is_some();
    if !comparing && args.checks.len() > 1 {
        return refuse("multiple checks need --baseline");
    }
    if !comparing && !args.captures.is_empty() {
        return refuse("--captures needs --baseline");
    }
    if !comparing && args.accept.is_empty() && args.reject.is_empty() {
        return refuse("give at least one --accept or --reject glob");
    }
    if args.with_before && args.accept.is_empty() {
        return refuse("--with-before needs at least one --accept glob");
    }
    // Python's grader fails to import an unknown check: exit status 1, not a usage error.
    let mut resolved = Vec::with_capacity(args.checks.len());
    for name in &args.checks {
        let Some(check) = checks::find(name) else {
            let known: Vec<_> = checks::REGISTRY.iter().map(|check| check.name).collect();
            eprintln!(
                "Unknown frame check {name}; the known checks are {}",
                known.join(", ")
            );
            return Ok(ExitCode::FAILURE);
        };
        resolved.push(check);
    }
    if let Some(harness) = &args.baseline_harness {
        return compare(&resolved, &args, &Baseline::supplied(harness));
    }
    if let Some(commit) = &args.baseline {
        return compare(&resolved, &args, &Baseline::build(commit)?);
    }
    let check = resolved[0];
    let is_before = |path: &Path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with("-before.png"))
    };
    // A capture in both sets would grade WRONG in one of them though the check holds:
    // `*-dugout*.png` also matches `sf-dugout-before.png`.
    let mut accepted = BTreeSet::new();
    for pattern in &args.accept {
        for path in matches(pattern)? {
            if args.with_before && is_before(&path) {
                continue;
            }
            accepted.insert(path);
        }
    }
    for pattern in &args.reject {
        if let Some(both) = matches(pattern)?
            .into_iter()
            .find(|path| accepted.contains(path))
        {
            let both = both.display();
            return refuse(&format!(
                "{both} matches both an --accept and a --reject glob; narrow one of them"
            ));
        }
    }
    let mut wrong = 0;
    let since = args.since.as_deref();
    // Skipped captures, counted by [`Skip`] reason.
    let mut skipped = [0usize; 3];
    let mut grade_one = |expected: &str, path: &Path, counts: &mut VerdictCounts| -> Result<()> {
        if let Some(skip) = Skip::of(path, since)? {
            if args.require_all {
                counts.wrong += 1;
                println!("{}", skip.line("WRONG", path));
            } else {
                skipped[skip.index()] += 1;
                if args.list_skipped {
                    println!("{}", skip.line("skip", path));
                }
            }
            return Ok(());
        }
        let failed = first_failure(check, path)?;
        let verdict = if failed.is_none() { "accept" } else { "reject" };
        let label = if verdict == expected {
            counts.ok += 1;
            "ok"
        } else {
            counts.wrong += 1;
            "WRONG"
        };
        if args.verbose || verdict != expected {
            let reason = failed.map_or(String::new(), |part| format!(" (failed: {part})"));
            println!("{label:<8} {verdict} {}{reason}", path.display());
        }
        Ok(())
    };
    let mut summaries = Vec::new();
    let mut before_siblings = BTreeSet::new();
    for (expected, patterns) in [("accept", &args.accept), ("reject", &args.reject)] {
        let mut graded = 0;
        for pattern in patterns {
            let mut counts = VerdictCounts::default();
            for path in matches(pattern)? {
                if expected == "accept" && args.with_before && is_before(&path) {
                    continue;
                }
                if expected == "accept" && args.with_before {
                    before_siblings.insert(wait::before_path(&path));
                }
                grade_one(expected, &path, &mut counts)?;
            }
            if args.require_all && counts.ok + counts.wrong == 0 {
                println!("WRONG    missing capture to {expected}: {pattern}");
                counts.wrong += 1;
            }
            graded += counts.ok + counts.wrong;
            wrong += counts.wrong;
            if !args.verbose {
                summaries.push(format!(
                    "ok {} / WRONG {}  {expected} {pattern}",
                    counts.ok, counts.wrong
                ));
            }
        }
        if !patterns.is_empty() && graded == 0 {
            println!(
                "WRONG    no capture to {expected} matched {}",
                patterns.join(", ")
            );
            wrong += 1;
        }
    }
    if args.with_before {
        let mut counts = VerdictCounts::default();
        for sibling in before_siblings {
            if !sibling.is_file() {
                println!("WRONG    missing before frame {}", sibling.display());
                wrong += 1;
                continue;
            }
            grade_one("reject", &sibling, &mut counts)?;
        }
        wrong += counts.wrong;
    }
    for line in summaries {
        println!("{line}");
    }
    if !args.list_skipped {
        for line in Skip::counts(skipped, since) {
            println!("{line} (--list-skipped names them)");
        }
    }
    if wrong == 0 {
        println!("Frame check holds for {}.", check.name);
        Ok(ExitCode::SUCCESS)
    } else {
        println!("{wrong} wrong verdicts for {}.", check.name);
        Ok(ExitCode::FAILURE)
    }
}

/// `--baseline`: grade every capture `--captures` matches with each check and with
/// the baseline's check, and print each capture whose verdict changed. Holds, with
/// exit status 0, when no check's verdict changed. Captures only one build grades
/// are counted.
fn compare(checks: &[&checks::FrameCheck], args: &Args, baseline: &Baseline) -> Result<ExitCode> {
    let since = args.since.as_deref();
    let mut captures = BTreeSet::new();
    for pattern in &args.captures {
        captures.extend(matches(pattern)?);
    }
    let (before, now) = std::thread::scope(|scope| {
        let before = scope.spawn(|| {
            checks
                .iter()
                .map(|check| baseline.verdicts(check.name, &args.captures, since))
                .collect::<Result<Vec<_>>>()
        });
        let now = grade_all(checks, &captures, args.list_skipped, since);
        let before = before.join().expect("the baseline grading thread panicked");
        Ok::<_, anyhow::Error>((before?, now?))
    })?;
    let name = &baseline.name;
    let mut all_hold = true;
    for ((check, before), now) in checks.iter().zip(&before).zip(&now) {
        let mut changed = 0;
        let mut both = 0;
        for (path, verdict) in now {
            let Some(was) = before.get(path) else {
                continue;
            };
            both += 1;
            let path = path.display();
            match (was, verdict) {
                (None, Some(part)) => println!("changed  accept -> reject {path} (failed: {part})"),
                (Some(part), None) => println!("changed  reject -> accept {path} (failed: {part})"),
                _ => continue,
            }
            changed += 1;
        }
        let one = now.len() + before.len() - 2 * both;
        if one > 0 {
            let captures = if one == 1 { "capture" } else { "captures" };
            println!("note     {one} {captures} graded by only one build");
        }
        if both == 0 {
            println!("No capture was graded by both builds of {}.", check.name);
            all_hold = false;
        } else if changed == 0 {
            println!(
                "No verdict changed for {} since {name}: {both} graded.",
                check.name
            );
        } else {
            println!(
                "{changed} of {both} verdicts changed for {} since {name}.",
                check.name
            );
            all_hold = false;
        }
    }
    Ok(if all_hold {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Each check's verdict on every capture in `captures` it does not skip, decoding
/// each PNG once and printing the skips as grading does.
fn grade_all(
    checks: &[&checks::FrameCheck],
    captures: &BTreeSet<PathBuf>,
    list_skipped: bool,
    since: Option<&str>,
) -> Result<Vec<BTreeMap<PathBuf, Verdict>>> {
    let mut skipped = [0usize; 3];
    let mut verdicts = vec![BTreeMap::new(); checks.len()];
    for path in captures {
        if let Some(skip) = Skip::of(path, since)? {
            skipped[skip.index()] += 1;
            if list_skipped {
                println!("{}", skip.line("skip", path));
            }
            continue;
        }
        let image = image::open(path)
            .with_context(|| format!("Cannot read {}", path.display()))?
            .to_rgb8();
        for (check, table) in checks.iter().zip(&mut verdicts) {
            let failed = checks::first_failure(check.parts, &image).map(str::to_owned);
            table.insert(path.clone(), failed);
        }
    }
    if !list_skipped {
        for line in Skip::counts(skipped, since) {
            println!("{line} (--list-skipped names them)");
        }
    }
    Ok(verdicts)
}
