//! Grade a smoke's frame check against retained captures before rerunning the smoke.
//!
//! A changed check must accept the frames it targets and reject neighbouring frames.
//! Each capture is attributed to the commit that built its evidence through that
//! evidence's `source.txt`. A capture from an older layout can mislead, so pass
//! `--since` with the last commit that changed the layout. The lines and the exit
//! status are those of `scripts/frame_check.py`, from which this is ported (deleted
//! in #131).
use crate::{checks, source};
use anyhow::{Context, Result};
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(clap::Args)]
pub struct Args {
    /// The check's name, e.g. order.chooser_ready
    check: String,
    /// Captures the check must accept; repeat for more
    #[arg(long, value_name = "GLOB")]
    accept: Vec<String>,
    /// Neighbouring captures the check must reject; repeat for more
    #[arg(long, value_name = "GLOB")]
    reject: Vec<String>,
    /// Skip captures built before this commit
    #[arg(long, value_name = "COMMIT")]
    since: Option<String>,
    /// Name each skipped capture and the commit it was built from, instead of
    /// counting them
    #[arg(long)]
    list_skipped: bool,
}

fn refuse(message: &str) -> Result<ExitCode> {
    eprintln!("error: {message}\n\nUsage: baseball-tools frame-check [OPTIONS] <CHECK>");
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

fn matches(pattern: &str) -> Result<Vec<PathBuf>> {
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

fn first_failure(check: &checks::FrameCheck, path: &Path) -> Result<Option<&'static str>> {
    let image = image::open(path)
        .with_context(|| format!("Cannot read {}", path.display()))?
        .to_rgb8();
    Ok(checks::first_failure(check.parts, &image))
}

pub fn run(args: Args) -> Result<ExitCode> {
    if args.accept.is_empty() && args.reject.is_empty() {
        return refuse("give at least one --accept or --reject glob");
    }
    // Python's grader fails to import an unknown check: exit status 1, not a usage error.
    let Some(check) = checks::find(&args.check) else {
        let known: Vec<_> = checks::REGISTRY.iter().map(|check| check.name).collect();
        eprintln!(
            "Unknown frame check {}; the known checks are {}",
            args.check,
            known.join(", ")
        );
        return Ok(ExitCode::FAILURE);
    };
    // A capture in both sets would grade WRONG in one of them though the check holds:
    // `*-dugout*.png` also matches `sf-dugout-before.png`.
    let mut accepted = std::collections::BTreeSet::new();
    for pattern in &args.accept {
        accepted.extend(matches(pattern)?);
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
    // Captures skipped because their evidence has no traceable commit, and because
    // it was built before `--since`.
    let mut skipped = [0usize; 2];
    for (expected, patterns) in [("accept", &args.accept), ("reject", &args.reject)] {
        let mut graded = 0;
        for pattern in patterns {
            for path in matches(pattern)? {
                let commit = source::built_from(&path);
                let since = args.since.as_deref();
                match &commit {
                    Some(commit) if since.is_none_or(|since| source::descends(commit, since)) => {}
                    _ => {
                        skipped[usize::from(commit.is_some())] += 1;
                        if args.list_skipped {
                            let source = commit.as_deref().unwrap_or("an unknown source");
                            println!("skip     {} (built from {source})", path.display());
                        }
                        continue;
                    }
                }
                let failed = first_failure(check, &path)?;
                let verdict = if failed.is_none() { "accept" } else { "reject" };
                let label = if verdict == expected { "ok" } else { "WRONG" };
                wrong += usize::from(verdict != expected);
                graded += 1;
                let reason = failed.map_or(String::new(), |part| format!(" (failed: {part})"));
                println!("{label:<8} {verdict} {}{reason}", path.display());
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
    if !args.list_skipped {
        let before = format!("built before {}", args.since.as_deref().unwrap_or_default());
        for (count, reason) in skipped
            .into_iter()
            .zip(["built from an unknown source", &before])
        {
            if count > 0 {
                let captures = if count == 1 { "capture" } else { "captures" };
                println!("skip     {count} {captures} {reason} (--list-skipped names them)");
            }
        }
    }
    if wrong == 0 {
        println!("Frame check holds for {}.", args.check);
        Ok(ExitCode::SUCCESS)
    } else {
        println!("{wrong} wrong verdicts for {}.", args.check);
        Ok(ExitCode::FAILURE)
    }
}
