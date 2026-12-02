//! Count the colours retained captures show at match-study or raw client points, to
//! choose a frame check's points before writing it (#157 retro, #197 retro). Captures
//! are grouped by file name, so `visitor-final.png` from every run and size counts
//! together. By default each point is in the selected 1920 × 1080 match study; pass
//! `--space raw` for literal client pixels.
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
}

#[derive(clap::Args)]
pub struct Args {
    /// A point `X,Y` in `--space`; repeat for more
    #[arg(long, value_name = "X,Y", value_parser = point, required = true)]
    at: Vec<(f64, f64)>,
    /// Coordinate space for `--at` points (default `study`)
    #[arg(long, value_enum, default_value_t = Space::Study)]
    space: Space,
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

/// A colour as `r,g,b`, or `outside` for a point beyond the capture.
fn colour(image: &image::RgbImage, space: Space, (x, y): (f64, f64)) -> String {
    let (x, y) = match space {
        Space::Study => checks::design_point(image.dimensions(), x, y),
        Space::Raw => (checks::round(x), checks::round(y)),
    };
    match (u32::try_from(x), u32::try_from(y)) {
        (Ok(x), Ok(y)) if x < image.width() && y < image.height() => {
            let [red, green, blue] = image.get_pixel(x, y).0;
            format!("{red},{green},{blue}")
        }
        _ => "outside".to_owned(),
    }
}

pub fn run(args: Args) -> Result<ExitCode> {
    // Per capture name, per point, the count of each colour.
    let mut counts: BTreeMap<String, Vec<BTreeMap<String, usize>>> = BTreeMap::new();
    // Captures left out as `frame-check` leaves them out, counted by reason.
    let mut skipped = [0usize; 3];
    let since = args.since.as_deref();
    for pattern in &args.captures {
        let paths = frame_check::matches(pattern)?;
        if paths.is_empty() {
            println!("no capture matched {pattern}");
            return Ok(ExitCode::FAILURE);
        }
        for path in paths {
            if let Some(skip) = Skip::of(&path, since)? {
                skipped[skip.index()] += 1;
                continue;
            }
            let image = image::open(&path)
                .with_context(|| format!("Cannot read {}", path.display()))?
                .to_rgb8();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let points = counts
                .entry(name.into_owned())
                .or_insert_with(|| vec![BTreeMap::new(); args.at.len()]);
            for (tally, &at) in points.iter_mut().zip(&args.at) {
                *tally.entry(colour(&image, args.space, at)).or_default() += 1;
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
