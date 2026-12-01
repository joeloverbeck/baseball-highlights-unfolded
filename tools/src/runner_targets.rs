//! `scripts/native-buy-round --runner-targets`: both runner decisions from genuine
//! Expert deals, through the manager seats and desktop clicks, and the seed-7 Double
//! Play keyboard commitment.
//!
//! Ported from `scripts/native_runner_targets.py`, which defines what is checked. Its
//! points are the 1920 × 1080 match study's, as `design_point` scales them.
use crate::{
    buy_round::{Run, Team, at, list, quit_all},
    checks::{Bounds, GOLD, Part, design_point, design_rect, pixel, same_within},
    desktop::{self, Desktop},
    game_one::{STARTUP_TIMEOUT, TITLE, activate, names, read_piles},
    glove::OUTCOME_PAPER as PAPER,
    seat::{self, ManagerSeat, Target, Transcript, truthy},
    source::{Executable, evidence_directory},
    stadium::SIZES,
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use unfolded_dev_tools::digest;

const LAUNCHER: &str = "scripts/native-buy-round --runner-targets";

#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    assets: Option<PathBuf>,
    #[arg(long)]
    executable: Option<PathBuf>,
    /// Run just the default-size Double Play keyboard commitment
    #[arg(long)]
    keyboard_only: bool,
}

/// A case: the client size and the bases chosen, 1 first and 2 second.
type Case = ((u32, u32), &'static [u8]);

pub fn run(args: Args) -> Result<ExitCode> {
    let [minimum, default, maximized] = SIZES;
    let display = if args.keyboard_only {
        default
    } else {
        maximized
    };
    desktop::check_display(LAUNCHER, display)?;
    let executable = Executable::select(args.executable.as_deref(), None)?;
    let root = evidence_directory("baseball-native-runner-targets-")?;
    println!("Runner target evidence {}", root.display());
    executable.record(&root)?;
    let assets = args.assets.as_deref();
    let manifest = assets
        .unwrap_or(Path::new("local/issue-43/assets"))
        .join("SHA256SUMS");
    let inputs = [executable.path.as_path(), &manifest]
        .iter()
        .map(|path| Ok(format!("{}  {}\n", digest(path)?, path.display())))
        .collect::<Result<String>>()?;
    fs::write(root.join("inputs.sha256"), inputs)?;
    let keyboard: Case = (default, &[1]);
    let routes: Vec<(u64, Team, Vec<Case>)> = if args.keyboard_only {
        vec![(7, Team::Ny, vec![keyboard])]
    } else {
        vec![
            (
                2,
                Team::Sf,
                vec![(minimum, &[1]), (default, &[]), (maximized, &[1])],
            ),
            (
                7,
                Team::Ny,
                vec![(minimum, &[1, 2]), keyboard, (maximized, &[])],
            ),
            (11, Team::Ny, vec![(minimum, &[2])]),
        ]
    };
    let run = Run {
        executable: &executable.path,
        assets,
        evidence: root.clone(),
    };
    for (seed, seat, cases) in routes {
        let route = root.join(format!("seed-{seed}"));
        fs::create_dir(&route)?;
        let transcript = Transcript::create(&route.join("seats.jsonl"))?;
        let pending = reach_decision(&run, &route, seed, &transcript)?;
        let decision = Decision {
            seed,
            seat,
            pending,
        };
        for (size, chosen) in cases {
            let case = route.join(format!("{}x{}", size.0, size.1));
            fs::create_dir(&case)?;
            let expected = decision.manager_result(&run, &case, chosen, &transcript)?;
            decision.desktop_result(&run, &case, size, chosen, &expected)?;
        }
    }
    if args.keyboard_only {
        println!("Default-size Double Play keyboard commitment matched the manager save.");
    } else {
        println!("All runner-target replays passed, including the minimum-size Pick Off limit.");
    }
    Ok(ExitCode::SUCCESS)
}

/// Python's `play`: inspect `identity`, then play it.
fn play(seat: &mut ManagerSeat, identity: &str) -> Result<Value> {
    activate(seat, Target::Component(&format!("inspect-{identity}")))?;
    activate(seat, Target::Choice(&format!("play-{identity}")))
}

/// Deal `seed` under `root`, keep six on both seats and play to the runner decision:
/// the save's bytes, with the waiting seat shown no runner target.
fn reach_decision(run: &Run, root: &Path, seed: u64, transcript: &Transcript) -> Result<Vec<u8>> {
    let save = root.join("dealt.json");
    let seeded = seed.to_string();
    let sf = run.open_seat_in(&["--seed", &seeded], transcript, root, &save, "sf")?;
    let ny = run.open_seat_in(&[], transcript, root, &save, "ny")?;
    let mut seats = vec![sf, ny];
    for seat in &mut seats {
        activate(seat, Target::Choice("keep-six"))?;
    }
    let [sf, ny] = seats.as_mut_slice() else {
        unreachable!("two seats")
    };
    let waiting = if seed == 2 {
        play(ny, "ST-055")?;
        play(sf, "ST-013")?;
        activate(sf, Target::Component("glove-hit-box-1"))?;
        activate(sf, Target::Choice("commit-glove-target"))?;
        play(ny, "ST-053")?;
        play(sf, "ST-002")?;
        ny
    } else {
        let cards = match seed {
            7 => [10, 60, 4, 56],
            11 => [15, 52, 14, 47],
            _ => bail!("No runner-target cards for seed {seed}"),
        };
        for (turn, serial) in cards.into_iter().enumerate() {
            let seat = if turn % 2 == 0 { &mut *sf } else { &mut *ny };
            play(seat, &format!("ST-{serial:03}"))?;
        }
        sf
    };
    let observer = waiting.observe()?;
    let view = at(&observer, "/observation")?;
    ensure!(
        at(view, "/decision")?.is_null()
            && names(&observer, "choice")?.is_empty()
            && !names(&observer, "component")?
                .iter()
                .any(|key| key.starts_with("runner-base")),
        "Observer has a runner target or commitment"
    );
    read_piles(waiting, &save, view, None)?;
    quit_all(seats)?;
    Ok(fs::read(&save)?)
}

/// A dealt runner decision: its seed, the seat that decides and the pending save.
struct Decision {
    seed: u64,
    seat: Team,
    pending: Vec<u8>,
}

impl Decision {
    /// Seed 2 leaves one opposing runner, on first; the others two.
    fn base_count(&self) -> u8 {
        if self.seed == 2 { 1 } else { 2 }
    }

    /// Select and clear first base, then `chosen`, through the manager seat, and
    /// commit: the save's bytes once the other seat sees the same settlement.
    fn manager_result(
        &self,
        run: &Run,
        root: &Path,
        chosen: &[u8],
        transcript: &Transcript,
    ) -> Result<Vec<u8>> {
        let save = root.join("manager.json");
        fs::write(&save, &self.pending)?;
        let name = self.seat.name();
        let mut seat = run.open_seat_in(&[], transcript, root, &save, name)?;
        let before = at(&seat.observe()?, "/observation")?.clone();
        let eligible: Vec<bool> = (0..3).map(|base| base < self.base_count()).collect();
        ensure!(
            *at(&before, "/decision/eligible")? == json!(eligible),
            "Reopen lost the occupied opposing bases"
        );
        for (step, base) in [1, 1].iter().chain(chosen).enumerate() {
            let row = format!("runner-base-{base}");
            let preview = activate(&mut seat, Target::Component(&row))?;
            ensure!(
                *at(&preview, "/observation")? == before && fs::read(&save)? == self.pending,
                "Selecting or clearing a row changed live play"
            );
            if self.seed == 11 {
                let mut rows = names(&preview, "component")?;
                rows.retain(|key| key.starts_with("runner-base-"));
                let expected: BTreeSet<String> = if step == 1 {
                    ["runner-base-1".into(), "runner-base-2".into()].into()
                } else {
                    [row].into()
                };
                ensure!(
                    rows == expected,
                    "Pick Off must enforce its limit and re-enable both cleared rows"
                );
            }
        }
        read_piles(&mut seat, &save, &before, None)?;
        let observed = seat.observe()?;
        let commit = seat::first(&observed, "commit-runner-targets", &["choice"])?
            .context("The seat lists no commit-runner-targets control")?;
        let label = ["Keep all runners", "Remove one runner", "Remove 2 runners"][chosen.len()];
        ensure!(
            *at(commit, "/label")? == label,
            "Inspection lost the selected runners"
        );
        let committed = activate(&mut seat, Target::Choice("commit-runner-targets"))?;
        let after = at(&committed, "/observation")?.clone();
        let events = list(&after, "/events")?;
        let events = events
            .get(list(&before, "/events")?.len()..)
            .unwrap_or_default();
        let kinds = events
            .iter()
            .map(|event| at(event, "/event").cloned())
            .collect::<Result<Vec<_>>>()?;
        let removed = || -> Result<Vec<u8>> {
            let runners = list(&events[0], "/removed")?.iter();
            let bases = (1..).zip(runners).filter(|(_, runner)| truthy(runner));
            Ok(bases.map(|(base, _)| base).collect())
        };
        ensure!(
            kinds == ["runners_chosen", "hit_resolved", "threats_placed"] && removed()? == chosen,
            "The selected bases must be removed before the pending hit"
        );
        seat.quit()?;
        let other = self.seat.other().name();
        let mut seat = run.open_seat_in(&[], transcript, root, &save, other)?;
        let observer = at(&seat.observe()?, "/observation")?.clone();
        ensure!(
            at(&observer, "/field")? == at(&after, "/field")?
                && at(&observer, "/events")? == at(&after, "/events")?,
            "Returning opponent sees different runner removals or hit settlement"
        );
        seat.quit()?;
        Ok(fs::read(&save)?)
    }

    /// The same decision in the ordinary window at `size`: each row's preview, then
    /// the Remove action, or the default-size Double Play keyboard burst, must save
    /// exactly `expected`.
    fn desktop_result(
        &self,
        run: &Run,
        root: &Path,
        size: (u32, u32),
        chosen: &[u8],
        expected: &[u8],
    ) -> Result<()> {
        let base_count = self.base_count();
        let save = root.join("desktop.json");
        fs::write(&save, &self.pending)?;
        let log = root.join("desktop.log");
        let launch = run.game(&[], TITLE, &save, &log).seat(self.seat.name());
        let desktop = Desktop::launch(launch.origin((0, 0)).startup(STARTUP_TIMEOUT))?;
        desktop.resize_to(size, Some((0, 0)), "runner decision client size")?;
        desktop.focus()?;
        let check_rows = |selected: u8, label: &str| -> Result<RgbImage> {
            let path = root.join(format!("{label}.png"));
            let frame = desktop.capture_when(size, &path, rows(base_count, selected), None)?;
            ensure!(
                fs::read(&save)? == self.pending,
                "Desktop preview committed an action"
            );
            Ok(frame)
        };
        let settled = |description: &str| {
            wait_for(description, TIMEOUT, || {
                Ok((fs::read(&save)? == expected).then_some(()))
            })
        };

        let initial = check_rows(0, "pending")?;
        // In the default Double Play client, focus the bottom (first-base) row, then
        // select it, tab to the footer and commit in one key burst. The submission
        // must reflect the toggle even before the next redraw.
        if size == SIZES[1] && self.seed == 7 {
            ensure!(chosen == [1], "Keyboard route targets first base");
            for _ in 0..2 {
                desktop.key(&["--clearmodifiers", "shift+Tab", "sleep", "0.15"])?;
            }
            desktop.key(&[
                "--clearmodifiers",
                "--delay",
                "1",
                "Return",
                "Tab",
                "Return",
            ])?;
            return settled("keyboard selection and commitment");
        }
        let mut selected = 0;
        for (step, &base) in [1, 1].iter().chain(chosen).enumerate() {
            let y = 480.0 + 130.0 * f64::from(base_count - base);
            desktop.click(design_point(size, 1510.0, y), 1)?;
            selected ^= 1 << (base - 1);
            let frame = check_rows(selected, &format!("preview-{step}"))?;
            if self.seed == 11 && step < 2 {
                // Only the second-base caption changes when first is selected.
                // The Rust board test checks its exact wording.
                ensure!(
                    caption_kept(&frame, &initial) == (step == 1),
                    "Second-base limit caption must change and restore"
                );
                if step == 0 {
                    desktop.click(design_point(size, 1510.0, 480.0), 1)?;
                    check_rows(selected, "disabled-second-base")?;
                }
            }
        }
        desktop.click(design_point(size, 1500.0, 880.0), 1)?;
        settled("desktop removal and hit settlement")
    }
}

/// The second-base row's caption, `design_rect(size, 1240, 437, 1866, 482)`.
fn caption(size: (u32, u32)) -> Bounds {
    design_rect(size, 1240.0, 437.0, 1866.0, 482.0)
}

/// Whether `frame` shows exactly `initial`'s second-base caption: Python's
/// `frame.crop(caption).tobytes() == initial.crop(caption).tobytes()`.
pub fn caption_kept(frame: &RgbImage, initial: &RgbImage) -> bool {
    same_within(frame, initial, caption(frame.dimensions()))
}

/// Python's `check_rows` `visible` with `BASES` occupied bases, those in the mask
/// `SELECTED` (1 first, 2 second) gold and the others paper: each row's pixel at
/// study x 1840, first base lowest, 130 apart from y 450 at the top.
fn runner_rows<const BASES: u8, const SELECTED: u8>(image: &RgbImage) -> bool {
    (1..=BASES).all(|base| {
        let y = 450.0 + 130.0 * f64::from(BASES - base);
        let colour = if SELECTED & (1 << (base - 1)) != 0 {
            GOLD
        } else {
            PAPER
        };
        pixel(image, design_point(image.dimensions(), 1840.0, y)) == Some(colour)
    })
}

/// The rest of `visible`: the commit action's gold at study (1150, 868).
fn commit_lit(image: &RgbImage) -> bool {
    pixel(image, design_point(image.dimensions(), 1150.0, 868.0)) == Some(GOLD)
}

macro_rules! rows {
    ($bases:literal, $selected:literal) => {
        &[
            ("runner rows", runner_rows::<$bases, $selected>),
            ("commit action", commit_lit),
        ]
    };
}

pub const ONE_CLEAR: &[Part] = rows!(1, 0);
pub const ONE_FIRST: &[Part] = rows!(1, 1);
pub const TWO_CLEAR: &[Part] = rows!(2, 0);
pub const TWO_FIRST: &[Part] = rows!(2, 1);
pub const TWO_SECOND: &[Part] = rows!(2, 2);
pub const TWO_BOTH: &[Part] = rows!(2, 3);

/// The check for `base_count` occupied bases with the mask `selected` chosen.
fn rows(base_count: u8, selected: u8) -> &'static [Part] {
    if base_count == 1 {
        [ONE_CLEAR, ONE_FIRST][usize::from(selected)]
    } else {
        [TWO_CLEAR, TWO_FIRST, TWO_SECOND, TWO_BOTH][usize::from(selected)]
    }
}
