//! Count the colours retained captures show at match-study, raw or fractional client
//! points, to choose a frame check's points before writing it (#157 retro, #189 retro,
//! #197 retro). Captures are grouped by file name, so `visitor-final.png` from every
//! run and size counts together. By default each point is in the selected 1920 × 1080
//! match study; pass `--space raw` for literal client pixels or `--space fraction` for
//! fractions of client width and height. Pass `--verbose` to print each capture's
//! path and reading before the counts.
//!
//! `--line X0,Y0:X1,Y1` instead lists, for each capture, every run of one colour along
//! a horizontal or vertical line, to measure a border or a row of chips (#329, from the
//! #322 retro). Each run's ends are printed in `--space` and in window pixels, and
//! every window pixel between the line's ends is read once.
use crate::{
    checks,
    frame_check::{self, Skip},
};
use anyhow::{Context, Result, bail};
use std::{collections::BTreeMap, process::ExitCode};

#[derive(Clone, Copy, clap::ValueEnum)]
enum Space {
    /// 1920 × 1080 match-study coordinates, scaled and centred on each capture
    Study,
    /// Literal client pixels from the capture's top-left corner
    Raw,
    /// Fractions of client width and height (`0.0..=1.0`), as `checks::point` reads them
    Fraction,
}

#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("reading").required(true).args(["at", "line"])))]
pub struct Args {
    /// A point `X,Y` in `--space`; repeat for more
    #[arg(long, value_name = "X,Y", value_parser = point)]
    at: Vec<(f64, f64)>,
    /// A horizontal or vertical line `X0,Y0:X1,Y1` in `--space`: print each run of one
    /// colour along it, per capture; repeat for more
    #[arg(long, value_name = "X0,Y0:X1,Y1", value_parser = line)]
    line: Vec<Line>,
    /// Coordinate space for `--at` points and `--line` ends (default `study`)
    #[arg(long, value_enum, default_value_t = Space::Study)]
    space: Space,
    /// With `--at`, print each capture's path and readings before the summary counts
    #[arg(long)]
    verbose: bool,
    /// Skip captures built before this commit, as `frame-check --since` does
    #[arg(long, value_name = "COMMIT")]
    since: Option<String>,
    /// Captures to read; repeat for more
    #[arg(value_name = "GLOB", required = true)]
    captures: Vec<String>,
}

fn point(text: &str) -> Result<(f64, f64)> {
    let Some((x, y)) = text.split_once(',') else {
        bail!("expected X,Y, such as 1142,363");
    };
    Ok((x.trim().parse()?, y.trim().parse()?))
}

impl Space {
    /// The client pixel a point in this space names on a capture of `size`.
    fn to_window(self, size: (u32, u32), (x, y): (f64, f64)) -> (i64, i64) {
        match self {
            Space::Study => checks::design_point(size, x, y),
            Space::Raw => (checks::round(x), checks::round(y)),
            Space::Fraction => checks::point(size, x, y),
        }
    }

    /// Client pixel `at` back in this space, with the space's name and the decimal
    /// places that tell neighbouring pixels apart: a tenth of a match-study unit, five
    /// places of a fraction. Raw space returns nothing to add to the window pixel.
    fn back_from_window(
        self,
        size: (u32, u32),
        (x, y): (i64, i64),
    ) -> Option<(&'static str, usize, (f64, f64))> {
        match self {
            Space::Study => Some(("study", 1, checks::design_point_inverse(size, x, y))),
            Space::Raw => None,
            Space::Fraction => Some((
                "fraction",
                5,
                (x as f64 / f64::from(size.0), y as f64 / f64::from(size.1)),
            )),
        }
    }
}

/// Two ends in `--space`, which share an `x` or a `y`.
#[derive(Clone, Copy)]
struct Line {
    from: (f64, f64),
    to: (f64, f64),
}

fn line(text: &str) -> Result<Line> {
    let Some((from, to)) = text.split_once(':') else {
        bail!("expected X0,Y0:X1,Y1, such as 0,363:1919,363");
    };
    let (from, to) = (point(from)?, point(to)?);
    // Each space maps x and y alike, so a line straight here is straight in every
    // window. Judged here, it gets the same verdict on captures of every size.
    if from.0 != to.0 && from.1 != to.1 {
        bail!("{text} is neither horizontal nor vertical: its ends share no x or y");
    }
    Ok(Line { from, to })
}

/// A colour as `r,g,b`, or `outside` for a point beyond the capture.
fn colour(image: &image::RgbImage, space: Space, point: (f64, f64)) -> String {
    pixel(image, space.to_window(image.dimensions(), point))
}

/// The colour at client pixel `(x, y)`, as `colour` writes it.
fn pixel(image: &image::RgbImage, (x, y): (i64, i64)) -> String {
    match (u32::try_from(x), u32::try_from(y)) {
        (Ok(x), Ok(y)) if x < image.width() && y < image.height() => {
            let [red, green, blue] = image.get_pixel(x, y).0;
            format!("{red},{green},{blue}")
        }
        _ => "outside".to_owned(),
    }
}

/// One run of a colour along a line, by the client pixels it starts and ends at.
struct Run {
    start: (i64, i64),
    end: (i64, i64),
    colour: String,
}

/// Each run of one colour along `line`, from its first end to its second. Every client
/// pixel between the ends is read once, whatever the capture's scale.
fn runs(image: &image::RgbImage, space: Space, line: Line) -> Vec<Run> {
    let size = image.dimensions();
    let (from, to) = (
        space.to_window(size, line.from),
        space.to_window(size, line.to),
    );
    let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs());
    let step = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    let mut runs: Vec<Run> = Vec::new();
    for index in 0..=steps {
        let at = (from.0 + step.0 * index, from.1 + step.1 * index);
        let colour = pixel(image, at);
        match runs.last_mut() {
            Some(run) if run.colour == colour => run.end = at,
            _ => runs.push(Run {
                start: at,
                end: at,
                colour,
            }),
        }
    }
    runs
}

/// `value` to `places` decimal places, without trailing zeros: `148.5`, `150`, `0.255`.
fn decimal(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

/// Print `line`'s runs on one capture: each run's ends in `space`, unless it is raw,
/// then in window pixels, then its colour.
fn print_runs(path: &std::path::Path, image: &image::RgbImage, space: Space, line: Line) {
    let Line {
        from: (x0, y0),
        to: (x1, y1),
    } = line;
    println!("{} ({x0}, {y0})–({x1}, {y1}):", path.display());
    let size = image.dimensions();
    let pair = |(x, y): (i64, i64)| format!("({x}, {y})");
    for Run { start, end, colour } in runs(image, space, line) {
        let in_space = match (
            space.back_from_window(size, start),
            space.back_from_window(size, end),
        ) {
            (Some((name, places, (x0, y0))), Some((_, _, (x1, y1)))) => format!(
                "{name} ({}, {})–({}, {}), ",
                decimal(x0, places),
                decimal(y0, places),
                decimal(x1, places),
                decimal(y1, places),
            ),
            _ => String::new(),
        };
        println!("  {in_space}window {}–{}: {colour}", pair(start), pair(end));
    }
}

pub fn run(args: Args) -> Result<ExitCode> {
    // Per capture name, per point, the count of each colour.
    let mut counts: BTreeMap<String, Vec<BTreeMap<String, usize>>> = BTreeMap::new();
    // Captures left out as `frame-check` leaves them out, counted by reason.
    let mut skipped = [0usize; 3];
    let since = args.since.as_deref();
    let mut matched = Vec::with_capacity(args.captures.len());
    for pattern in &args.captures {
        let paths = frame_check::matches(pattern)?;
        if paths.is_empty() {
            println!("no capture matched {pattern}");
            return Ok(ExitCode::FAILURE);
        }
        matched.push(paths);
    }
    for paths in matched {
        for path in paths {
            if let Some(skip) = Skip::of(&path, since)? {
                skipped[skip.index()] += 1;
                continue;
            }
            let image = image::open(&path)
                .with_context(|| format!("Cannot read {}", path.display()))?
                .to_rgb8();
            if !args.line.is_empty() {
                for &line in &args.line {
                    print_runs(&path, &image, args.space, line);
                }
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let points = counts
                .entry(name.into_owned())
                .or_insert_with(|| vec![BTreeMap::new(); args.at.len()]);
            for (tally, &(x, y)) in points.iter_mut().zip(&args.at) {
                let reading = colour(&image, args.space, (x, y));
                if args.verbose {
                    println!("{} ({x}, {y}): {reading}", path.display());
                }
                *tally.entry(reading).or_default() += 1;
            }
        }
    }
    for (name, points) in &counts {
        for (tally, (x, y)) in points.iter().zip(&args.at) {
            let mut colours: Vec<_> = tally.iter().collect();
            colours.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            let colours: Vec<_> = colours
                .into_iter()
                .map(|(colour, count)| format!("{colour} ×{count}"))
                .collect();
            println!("{name} ({x}, {y}): {}", colours.join("; "));
        }
    }
    for line in Skip::counts(skipped, since) {
        println!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}
