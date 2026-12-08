//! `--long-extra-inning`: the 7–7 refill, a later blind pinch hit and the 16–14
//! finish.
use super::*;
use std::time::Instant;

/// `--long-extra-inning`'s cases: the 7–7 refill, a later blind pinch hit and the
/// 16–14 finish.
#[derive(Clone, Copy, PartialEq, clap::ValueEnum)]
pub(super) enum Late {
    Recycle,
    PinchHit,
    Finish,
}

impl Late {
    /// The case's argument, as its evidence directory and success line name it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Recycle => "recycle",
            Self::PinchHit => "pinch-hit",
            Self::Finish => "finish",
        }
    }
}

/// The finish's pairs after the 10–10 tie, SF's card then NY's.
const FINISH_PAIRS: [[Extra; 2]; 7] = [
    [extra!("ST-012"), extra!("ST-058")],
    [extra!("ST-014"), extra!("ST-060")],
    [extra!("ST-013"), extra!("ST-049")],
    [extra!("ST-009"), extra!("ST-057")],
    [extra!("ST-008"), extra!("ST-046")],
    [extra!("ST-001"), extra!("ST-060")],
    [extra!("ST-015"), extra!("ST-058")],
];
/// The finish's save digest after each manager choice, in a checkpoint.
pub(super) const CHOICES: &str = "choices.json";
/// The deciding pair (`[ST-015, ST-058]`) plays 8.83 s of base-running and ball flight
/// before the final Scorebook settles; give software rendering headroom beyond `TIMEOUT`.
const FINAL_SETTLE_TIMEOUT: Duration = Duration::from_secs(25);
/// Saved pre-reveal checkpoint at SF 13 - NY 13 right before the deciding extra pair.
pub(super) const PRE_REVEAL_DECIDING: &str = "pre-reveal-13-13.json";

/// How soon after a moment before the commit was saved the blind pinch hit's
/// recycle could end by itself, in wall time. The route checks that the commit
/// recycles SF's two Dugout cards and then reveals the pair, so the game's
/// `extra_draws` opens with `recycle_beats` for two cards: the collection to the
/// Lineup (`COLLECT`, 0.72 s), their full shuffle (`card_shuffle::duration` of two
/// cards, 1.3 s), its settle (`SETTLE`, 0.24 s) and the first deal (`COLLECT` again,
/// 0.72 s), 2.98 s of game time before any later deals. Bevy clamps each frame's step
/// to 0.25 s and the game sets no speed, so game time never runs ahead of wall time,
/// except that the motion's first step can count up to one clamped frame from before
/// the save was written. That leaves 2.73 s. Space settled the desk within 1.02 s at
/// 1080 × 720 and 1.35 s at 3840 × 2160, a margin of about 1.4 s; without Space it
/// settled after 3.58 s.
const RECYCLE_AT_LEAST: Duration = Duration::from_millis(720 + 1300 + 240 + 720 - 250);

/// How soon after a moment before NY's blind pinch hit was saved the 7–7 refill could
/// end by itself, in wall time. The managers' route checks that the pinch hit recycles
/// nothing and that the refill recycles SF's one Dugout card after one draw, SF's six
/// played extras after two and NY's two Dugout cards after one. So the game's
/// `extra_draws` plays, for SF, one deal (`DEAL`, 0.2 s), the Dugout's collection
/// (`COLLECT`, 0.72 s), its one-card shuffle (`card_shuffle::duration`, 0.3 s) and
/// settle (`SETTLE`, 0.24 s), one deal, the played extras' collection, their full
/// shuffle (1.3 s) and settle, and one deal to `EXTRA_HAND_SIZE` (three). For NY it
/// plays one deal, the Dugout's collection, a full shuffle and settle, and two deals.
/// That is 6.98 s of game time; less one clamped frame, as for [`RECYCLE_AT_LEAST`],
/// it leaves 6.73 s. Selecting ST-059 settled the desk within 1.65–1.86 s at
/// 1080 × 720 and 2.09–2.14 s at 3840 × 2160; when the hand selection did not skip
/// the motion, it settled after 7.60–7.67 s.
const REFILL_AT_LEAST: Duration = Duration::from_millis(
    200 + (720 + 300 + 240 + 200) + (720 + 1300 + 240 + 200) + 200 + (720 + 1300 + 240 + 2 * 200)
        - 250,
);

/// Click Commit from hand at `point`, then wait until `save` holds `committed`.
/// Returns when the last read of the earlier save began, or the moment before the
/// click when the first read already found the commit. The game writes the save
/// before its revision changes and only then starts the motion, so this moment comes
/// before the save was written; see [`RECYCLE_AT_LEAST`].
fn commit_from_hand(
    window: &Window,
    save: &Path,
    committed: &[u8],
    point: (i64, i64),
) -> Result<Instant> {
    let mut before_save = Instant::now();
    window.desktop.click(point, 1)?;
    wait::wait_for("recycle matches manager save", TIMEOUT, || {
        let read = Instant::now();
        let saved = fs::read(save)? == committed;
        if !saved {
            before_save = read;
        }
        Ok(saved.then_some(()))
    })?;
    Ok(before_save)
}

/// Press Space during the blind pinch hit's recycle, then capture `settled`. The
/// frame grabbed just before Space must still show the recycle in progress. The
/// settled frame must be grabbed within [`RECYCLE_AT_LEAST`] of `before_save`,
/// because only Space could end the recycle that soon.
fn skip_recycle(window: &Window, before_save: Instant) -> Result<()> {
    let path = window.path("settled");
    let before = window.desktop.frame(window.size)?;
    if let Some(part) = first_failure(RECYCLE_IN_PROGRESS, &before) {
        before.save(wait::before_path(&path))?;
        bail!(
            "The recycle was no longer in progress just before Space (failed: {part}). See {}",
            wait::before_path(&path).display()
        );
    }
    let id = window.desktop.window.to_string();
    window.desktop.key(&["--window", &id, "space"])?;
    let pressed = Instant::now();
    let grabbed = settle_within(
        window,
        PINCH_HIT_SETTLED,
        Some(&before),
        before_save,
        RECYCLE_AT_LEAST,
        "Space",
    )?;
    println!(
        "Space settled the recycle {:.3} s after Space and within {:.3} s of the commit; \
         left alone it cannot settle before {:.3} s",
        (grabbed - pressed).as_secs_f64(),
        (grabbed - before_save).as_secs_f64(),
        RECYCLE_AT_LEAST.as_secs_f64()
    );
    Ok(())
}

/// Capture `settled` with `parts`, then require its frame grabbed within `limit` of
/// `before_save`: left alone, the motion could not have ended that soon, so `cause`
/// ended it. `before`, when given, is the frame grabbed just before the input; it must
/// fail `parts` and is kept as `settled-before.png`. Returns when the settled frame
/// was grabbed.
fn settle_within(
    window: &Window,
    parts: &[Part],
    before: Option<&RgbImage>,
    before_save: Instant,
    limit: Duration,
    cause: &str,
) -> Result<Instant> {
    let path = window.path("settled");
    let mut grabbed = Instant::now();
    let settled = wait::capture_when(&path, parts, before, false, TIMEOUT, || {
        let frame = window.desktop.frame(window.size);
        grabbed = Instant::now();
        frame
    });
    // Kept for `scripts/frame-check` to reject, after the wait so that saving a large
    // frame does not count against the motion. A failed wait is reported first.
    let kept = before.map_or(Ok(()), |before| before.save(wait::before_path(&path)));
    settled?;
    kept?;
    let elapsed = grabbed - before_save;
    ensure!(
        elapsed < limit,
        "The desk settled {:.3} s after the commit, too late to show that {cause} ended the \
         motion",
        elapsed.as_secs_f64()
    );
    Ok(grabbed)
}

/// `--long-extra-inning case`: its manager checkpoint, fresh or copied from
/// `earlier`, then the desktop at `size`.
pub(super) fn long_extra(
    run: &Run,
    earlier: Option<&Path>,
    case: Late,
    size: (u32, u32),
) -> Result<()> {
    let name = format!("long-extra-{}", case.name());
    let checkpoint = run.evidence.join(&name);
    if let Some(earlier) = earlier {
        let finish = case == Late::Finish;
        restore_save_checkpoint(&earlier.join(&name), &checkpoint, false, finish)?;
    } else {
        fs::create_dir(&checkpoint)?;
        late_extra_managers(run, &checkpoint, case)?;
    }
    late_extra_desktop(run, &client(&run.evidence, size), size, &checkpoint, case)
}

/// `seat` commits `card`, from its hand or as a pinch hit from `source`. Returns
/// the seat's reply after the commitment.
pub(super) fn extra_play(
    seat: &mut ManagerSeat,
    card: &str,
    source: Option<&str>,
) -> Result<Value> {
    activate(seat, Target::Component(&format!("inspect-{card}")))?;
    let Some(source) = source else {
        return activate(seat, Target::Choice(&format!("commit-extra-{card}")));
    };
    activate(seat, Target::Component("pinch-hit-options"))?;
    activate(seat, Target::Choice(&format!("pinch-hit-{source}")))
}

/// The observation of `seat`'s reply to `card`'s [`extra_play`].
fn extra_view(seat: &mut ManagerSeat, card: &str, source: Option<&str>) -> Result<Value> {
    Ok(at(&extra_play(seat, card, source)?, "/observation")?.clone())
}

/// Seed 61's tie through the seats under `root`, then SF declines the Save and the
/// extra pairs run. The two seed-61 routes start from the same legal regulation tie.
/// The long route supplies the earned final position. The other route exercises a
/// blind PH against an empty Lineup after one manager has already sealed their
/// choice. The checkpoint's pending save is the desktop's start.
pub(super) fn late_extra_managers(run: &Run, root: &Path, case: Late) -> Result<()> {
    let table = Table::within(
        run,
        root,
        &tied_regulation(run, &root.join("regulation"), false)?,
    )?;
    let save = &table.save;
    let mut seats = table.both()?;
    let [sf, ny] = &mut seats;
    activate(sf, Target::Choice("decline-visitor-save"))?;
    let pinch = case == Late::PinchHit;
    if pinch {
        extra_play(sf, "ST-013", None)?;
        extra_play(ny, "ST-051", None)?;
    }
    extra_play(sf, "ST-015", None)?;
    extra_play(ny, "ST-059", Some("lineup"))?;
    for base in if pinch { &[1, 2][..] } else { &[2] } {
        activate(ny, Target::Component(&format!("runner-base-{base}")))?;
    }
    activate(ny, Target::Choice("commit-runner-targets"))?;
    let lineup = Some("lineup");
    let mut pending = Vec::new();
    if pinch {
        for (sf_card, ny_card, source) in [
            ("ST-009", "ST-057", None),
            ("ST-001", "ST-058", None),
            ("ST-008", "ST-055", None),
            ("ST-014", "ST-049", lineup),
            ("ST-008", "ST-060", None),
            ("ST-006", "ST-046", lineup),
            ("ST-014", "ST-059", lineup),
        ] {
            extra_play(sf, sf_card, source)?;
            extra_play(ny, ny_card, None)?;
            if sf_card == "ST-006" {
                activate(ny, Target::Component("glove-hit-box-1"))?;
                activate(ny, Target::Choice("commit-glove-target"))?;
            }
        }
        extra_play(ny, "ST-046", None)?;
        let before = at(&sf.observe()?, "/observation")?.clone();
        let club = at(&before, "/rosters/0")?;
        ensure!(
            *at(club, "/lineup")? == 0 && list(club, "/dugout")?.len() == 2,
            "SF must start the blind PH with a two-card Dugout and empty Lineup"
        );
        pending = fs::read(save)?;
        let after = extra_view(sf, "ST-012", lineup)?;
        let seen = list(&before, "/events")?.len();
        let events = list(&after, "/events")?.get(seen..).unwrap_or_default();
        // Python's `events[i]`: a missing event fails.
        let event = |index: usize| events.get(index).context("list index out of range");
        ensure!(
            *at(event(0)?, "/event")? == "pinch_hit"
                && *at(event(0)?, "/recycled")? == 2
                && *at(event(1)?, "/event")? == "extra_pair_revealed",
            "The sealed SF pinch hitter must recycle the Dugout and reveal with NY"
        );
    } else {
        let mut after = Value::Null;
        for (sf_card, ny_card) in [
            ("ST-009", "ST-057"),
            ("ST-013", "ST-051"),
            ("ST-008", "ST-055"),
            ("ST-014", "ST-049"),
            ("ST-001", "ST-058"),
        ] {
            extra_play(sf, sf_card, (sf_card == "ST-014").then_some("lineup"))?;
            pending = fs::read(save)?;
            after = extra_view(ny, ny_card, (ny_card == "ST-058").then_some("lineup"))?;
        }
        ensure!(
            each(&after, "/field/diamonds", "/score")? == json!([7, 7]),
            "The first late recycle must follow the 7–7 pair"
        );
        let events = list(&after, "/events")?;
        let recent = &events[events.len().saturating_sub(3)..];
        ensure!(
            each(&Value::Array(recent.to_vec()), "", "/from")?
                == json!(["dugout", "played_extra_cards", "dugout"]),
            "The 7–7 draw must use both SF recycle pools and the NY Dugout"
        );
        let recycles = Value::Array(recent.to_vec());
        let blind = events
            .iter()
            .rev()
            .find(|event| event["event"] == "pinch_hit");
        ensure!(
            blind.is_some_and(|event| event["seat"] == "new_york" && event["recycled"] == 0)
                && each(&recycles, "", "/seat")?
                    == json!(["san_francisco", "san_francisco", "new_york"])
                && each(&recycles, "", "/count")? == json!([1, 6, 2])
                && each(&recycles, "", "/drawn")? == json!([1, 2, 1]),
            "The 7–7 refill must follow a blind pinch hit that recycles nothing and recycle \
             1, 6 and 2 cards after drawing 1, 2 and 1, as REFILL_AT_LEAST assumes"
        );
        if case == Late::Finish {
            extra_play(sf, "ST-006", Some("on-deck"))?;
            extra_play(ny, "ST-059", None)?;
            pending = fs::read(save)?;
            let mut digests = Vec::new();
            for cards in FINISH_PAIRS {
                if cards.map(|(card, ..)| card) == ["ST-015", "ST-058"] {
                    fs::write(root.join(PRE_REVEAL_DECIDING), fs::read(save)?)?;
                }
                for (seat, (card, ..)) in [&mut *sf, &mut *ny].into_iter().zip(cards) {
                    after = extra_view(seat, card, None)?;
                    digests.push(format!("\"{}\"", digest(save)?));
                }
            }
            ensure!(
                each(&after, "/field/diamonds", "/score")? == json!([16, 14])
                    && each(&after, "/revenue", "/total")? == json!([18, 19]),
                "The long route must finish SF 16–14 with $18 and $19 in revenue"
            );
            // Python's `json.dumps(digests)` on one line.
            fs::write(root.join(CHOICES), format!("[{}]\n", digests.join(", ")))?;
        }
    }
    quit_all(seats.into())?;
    write_save_checkpoint(root, &pending, None)
}

/// The checkpoint's pending save on the desktop at `size` under `root`. The finish
/// replays each manager choice in SF's and NY's windows side by side, reading SF's
/// Dugout at 10–10 and the previous pair's help at 13–13. The other cases blindly
/// pinch hit in one window, check the recycle in progress and settle it.
fn late_extra_desktop(
    run: &Run,
    root: &Path,
    size: (u32, u32),
    checkpoint: &Path,
    case: Late,
) -> Result<()> {
    let Checkpoint {
        pending, committed, ..
    } = read_save_checkpoint(checkpoint, false)?;
    let save = desktop_save(root, &pending)?;
    let desk = ExtraDesk::new(size);
    let open = |team: Team, x: u32| {
        let description = format!("actual {} × {} {} client", size.0, size.1, team.name());
        let at = (size, i32::try_from(x)?);
        Window::open(
            run,
            root,
            (&save, &[]),
            team.name(),
            team.name(),
            at,
            &description,
        )
    };
    if case == Late::Finish {
        let digests: Vec<Value> =
            serde_json::from_str(&fs::read_to_string(checkpoint.join(CHOICES))?)?;
        ensure!(
            digests.len() == 2 * FINISH_PAIRS.len(),
            "Incomplete final continuation trace"
        );
        let windows = [open(Team::Sf, 0)?, open(Team::Ny, size.0 + 32)?];
        check_reading_header(&save, &windows[0])?;
        let mut before: [Option<RgbImage>; 2] = [None, None];
        let mut step = 0;
        for cards in FINISH_PAIRS {
            if cards.map(|(card, ..)| card) == ["ST-001", "ST-060"] {
                let prior = before[Team::Ny.index()]
                    .take()
                    .context("Missing pre-input frame for 13-13-ny-idle")?;
                check_previous_pair_help(&save, &windows[1], &prior)?;
            }
            for ((team, window), card) in TEAMS.into_iter().zip(&windows).zip(cards) {
                window.desktop.raise()?;
                let prefix = format!("{step:02}-{}-", team.name());
                match before[team.index()].take() {
                    Some(prior) => {
                        window.capture_from(&format!("{prefix}hand"), EXTRA_TICKET_READY, &prior)?
                    }
                    // Exempt: 00-sf-hand immediately follows after-sf-dugout-10-10, 01-ny-hand
                    // is NY's first render, and 11-ny-hand follows check_previous_pair_help
                    // with no NY transition after SF seals ST-001.
                    None => window.capture(&format!("{prefix}hand"), EXTRA_TICKET_READY)?,
                };
                select_extra(window, &save, team, card, &prefix, &[])?;
                if team == Team::Ny {
                    // NY's commit settles the pair for both side-by-side windows,
                    // transitioning both to the next hand or the final Scorebook.
                    before = [
                        Some(windows[0].desktop.frame(size)?),
                        Some(windows[1].desktop.frame(size)?),
                    ];
                }
                window
                    .desktop
                    .click(desk.at(desk.width - 130.0, 678.0), 1)?;
                let seat = team.name().to_uppercase();
                let description = format!("{seat} {} matches manager choice {}", card.0, step + 1);
                let expected = digests[step].as_str().unwrap_or_default();
                wait::for_digest(&save, expected, &description)?;
                step += 1;
            }
        }
        for (team, window) in TEAMS.into_iter().zip(windows) {
            let prior = before[team.index()]
                .as_ref()
                .context("Missing pre-input frame for final Scorebook")?;
            let path = window.path(&format!("{}-final", team.name()));
            prior.save(wait::before_path(&path))?;
            wait::capture_when(
                &path,
                FINAL_TICKETS,
                Some(prior),
                false,
                FINAL_SETTLE_TIMEOUT,
                || window.desktop.frame(size),
            )?;
            window.desktop.close()?;
        }
    } else {
        let recycle = case == Late::Recycle;
        let (team, card) = if recycle {
            (Team::Ny, extra!("ST-058"))
        } else {
            (Team::Sf, extra!("ST-012"))
        };
        let window = open(team, 0)?;
        // Exempt: first render of a fresh window.
        window.capture("before-recycle", EXTRA_TICKET_READY)?;
        select_extra(&window, &save, team, card, "", &[])?;
        window.capture_after("blind-pinch-hit", BLIND_PINCH_HIT, || {
            window.desktop.click(desk.at(desk.width - 338.0, 678.0), 1)
        })?;
        let before_commit = window.desktop.frame(size)?;
        let before_save = commit_from_hand(
            &window,
            &save,
            &committed,
            design_point(size, 1753.0, 741.0),
        )?;
        let in_progress = window.path("in-progress");
        let wait_in_progress = wait::capture_when(
            &in_progress,
            RECYCLE_IN_PROGRESS,
            Some(&before_commit),
            false,
            TIMEOUT,
            || window.desktop.frame(size),
        );
        if wait_in_progress.is_err() {
            let _ = before_commit.save(wait::before_path(&in_progress));
        }
        wait_in_progress?;
        if recycle {
            // The legal ticket works while the face-down packets are moving, and
            // selecting it ends the motion.
            let (moving, _) = select_extra(
                &window,
                &save,
                team,
                extra!("ST-059"),
                "in-motion-",
                RECYCLE_IN_PROGRESS,
            )?;
            let grabbed = settle_within(
                &window,
                RECYCLE_SETTLED,
                Some(&moving),
                before_save,
                REFILL_AT_LEAST,
                "selecting ST-059",
            )?;
            println!(
                "Selecting ST-059 settled the refill within {:.3} s of the commit; \
                 left alone it cannot settle before {:.3} s",
                (grabbed - before_save).as_secs_f64(),
                REFILL_AT_LEAST.as_secs_f64()
            );
        } else {
            skip_recycle(&window, before_save)?;
        }
        // Kept after motion settles so encoding a large frame does not count against
        // RECYCLE_AT_LEAST or REFILL_AT_LEAST.
        before_commit.save(wait::before_path(&in_progress))?;
        window.desktop.close()?;
    }
    ensure!(
        fs::read(&save)? == committed,
        "Native final position differs from the manager checkpoint"
    );
    Ok(())
}

/// At 10–10, SF's Dugout inspection draws the opening header with two-digit runs (#97).
fn check_reading_header(save: &Path, window: &Window) -> Result<()> {
    let before = digest(save)?;
    let desk = ExtraDesk::new(window.size);
    let hand_left = 30.0 + desk.field + 26.0;
    let nav = ((desk.width - hand_left - 46.0) / 4.0).floor().min(149.0);
    window.desktop.raise()?;
    // Exempt: first render of a fresh window.
    window.capture("sf-10-10", EXTRA_TICKET_READY)?;
    let dugout = desk.at(hand_left + 2.0 * (nav + 8.0) + nav / 2.0, 166.0);
    let inspection = window.capture_after("sf-dugout-10-10", DUGOUT_HEADER, || {
        window.desktop.click(dugout, 1)
    })?;
    check_home_marker(&inspection, Team::Ny, "SF Dugout at 10–10")?;
    window.capture_after("after-sf-dugout-10-10", EXTRA_TICKET_READY, || {
        window
            .desktop
            .click(OpeningDesk::new(window.size).footer(971, 682), 1)
    })?;
    ensure!(
        digest(save)? == before,
        "Reading SF's Dugout changed the 10–10 save"
    );
    Ok(())
}

/// At 13–13 in NY's window, hovering each public thumbnail of the previous pair
/// shows the same Average runner help as NY's private ST-056, and a private hover
/// does not pass for a thumbnail's.
fn check_previous_pair_help(save: &Path, window: &Window, before_pair: &RgbImage) -> Result<()> {
    let (desk, help) = (ExtraDesk::new(window.size), PairHelp::new(window.size));
    let before = fs::read(save)?;
    window.desktop.raise()?;
    let move_and_capture = |label: &str, point: (i64, i64), parts| {
        window.capture_after(&format!("13-13-ny-{label}"), parts, || {
            window.desktop.move_pointer(point)
        })
    };
    window.desktop.move_pointer((8, 10))?;
    window.capture_from("13-13-ny-idle", HELP_CLEARED, before_pair)?;
    let private = move_and_capture("private-help", desk.face_point(1), PRIVATE_HELP)?;
    move_and_capture("before-average-help", (8, 10), HELP_CLEARED)?;
    // The third private card ST-056 has the same sole Average symbol as the public pair.
    let average = pillow::crop(
        &move_and_capture("average-help", desk.face_point(2), AVERAGE_HELP)?,
        help.help_box,
    );
    for (index, team) in TEAMS.into_iter().enumerate() {
        let showing = THUMBNAIL_HELP[index];
        ensure!(
            first_failure(showing, &private).is_some(),
            "Private hand hover must fail the public-thumbnail check"
        );
        let seat = team.name();
        move_and_capture(&format!("before-{seat}-thumbnail"), (8, 10), HELP_CLEARED)?;
        let public = move_and_capture(
            &format!("{seat}-thumbnail-help"),
            help.thumbnails[index],
            showing,
        )?;
        ensure!(
            pillow::crop(&public, help.help_box) == average,
            "The {} public card must show the same Average runner help as ST-056",
            seat.to_uppercase()
        );
    }
    ensure!(
        fs::read(save)? == before,
        "Reading a public thumbnail changed the save"
    );
    Ok(())
}

/// Where NY's 13–13 desk shows hand help and the previous pair's thumbnails:
/// Python's `check_previous_pair_help` points, in window pixels.
struct PairHelp {
    /// The help's first symbol row.
    first: (i64, i64),
    /// The help's second symbol row, on the second paper only when two rows show.
    second: (i64, i64),
    /// SF's and NY's thumbnail outlines, and the thumbnails themselves.
    outlines: [(i64, i64); 2],
    thumbnails: [(i64, i64); 2],
    help_box: (i64, i64, i64, i64),
}

impl PairHelp {
    fn new(size: (u32, u32)) -> Self {
        let desk = ExtraDesk::new(size);
        let left = desk.field + 56.0;
        let face = ((desk.width - left - 46.0) / 3.0).floor();
        let top = 220.0 + round(face * 1.393) as f64;
        let thumbnail_top = 174.0 + round(desk.field * 7.0 / 12.0) as f64;
        let ((help_left, help_top), (right, bottom)) =
            (desk.at(left, top), desk.at(desk.width - 22.0, top + 60.0));
        let rows = |x, ys: [f64; 2]| ys.map(|y| desk.at(x, thumbnail_top + y));
        Self {
            first: desk.at(left + 4.0, top + 12.0),
            second: desk.at(left + 4.0, top + 42.0),
            outlines: rows(26.0, [56.0, 111.0]),
            thumbnails: rows(44.0, [53.0, 108.0]),
            help_box: (help_left, help_top, right, bottom),
        }
    }
}

/// The pixel at `place` on the frame's [`PairHelp`].
fn help_pixel(image: &RgbImage, place: fn(&PairHelp) -> (i64, i64)) -> Option<[u8; 3]> {
    pixel(image, place(&PairHelp::new(image.dimensions())))
}

/// Whether a pixel `found` on the frame is not `colour`: a point off the frame
/// fails, as Pillow's `IndexError` did.
fn differs(found: Option<[u8; 3]>, colour: [u8; 3]) -> bool {
    found.is_some_and(|found| found != colour)
}

/// The help's first row on paper, its second row not the second paper: one row of
/// help, as ST-056's sole Average symbol shows.
fn average_help(image: &RgbImage) -> bool {
    help_pixel(image, |help| help.first) == Some(PAPER)
        && differs(help_pixel(image, |help| help.second), HELP_ROWS[1])
}

/// [`average_help`] with thumbnail `INDEX`'s outline gold and the other's not.
fn showing_target<const INDEX: usize>(image: &RgbImage) -> bool {
    let help = PairHelp::new(image.dimensions());
    let outline = help.outlines.map(|point| pixel(image, point));
    average_help(image)
        && outline[INDEX] == Some(SKIP_GOLD)
        && differs(outline[1 - INDEX], SKIP_GOLD)
}

/// Python's `extra_skip_color`.
fn skip_colour(image: &RgbImage) -> Option<[u8; 3]> {
    let desk = ExtraDesk::new(image.dimensions());
    pixel(image, desk.at(30.0 + desk.field - 91.0, 77.0))
}

/// `extra_ticket_ready`: Commit from hand disabled.
fn ticket_ready(image: &RgbImage) -> bool {
    extra_shows(image, ExtraDesk::commit, DISABLED)
}

/// After the recycle: no skip gold, and Commit from hand gold when `SELECTED`, else
/// disabled.
fn recycle_settled<const SELECTED: bool>(image: &RgbImage) -> bool {
    let commit = if SELECTED { DESK_GOLD } else { DISABLED };
    differs(skip_colour(image), SKIP_GOLD) && extra_shows(image, ExtraDesk::commit, commit)
}

/// `extra_ticket_ready`, as the late extra-inning desk waits for each ticket.
pub const EXTRA_TICKET_READY: &[Part] = &[("ready", ticket_ready)];
/// `blind-pinch-hit`: the Scorebook's gold border at match-study (1142, 345).
pub const BLIND_PINCH_HIT: &[Part] = &[("ready", |image| {
    glove::border_at(image, 1142.0, 345.0, &[SKIP_GOLD])
})];
/// `in-progress`: the ticket ready while the skip gold marks the recycle.
pub const RECYCLE_IN_PROGRESS: &[Part] = &[("ready", |image| {
    ticket_ready(image) && skip_colour(image) == Some(SKIP_GOLD)
})];
/// The recycle's `settled`: ST-059 selected.
pub const RECYCLE_SETTLED: &[Part] = &[("ready", recycle_settled::<true>)];
/// The blind pinch hit's `settled`, after Space.
pub const PINCH_HIT_SETTLED: &[Part] = &[("ready", recycle_settled::<false>)];
/// `sf-dugout-10-10`: the opening header bar at the desk's (10, 30).
pub const DUGOUT_HEADER: &[Part] = &[("ready", |image| {
    pixel(image, OpeningDesk::new(image.dimensions()).at(10.0, 30.0)) == Some(OPENING_HEADER)
})];
/// `*-final`: Scorebook paper at match-study (1142, 363) and (1142, 458), and not at
/// (1142, 575).
pub const FINAL_TICKETS: &[Part] = &[("ready", |image| {
    let ticket = |y| glove::study_pixel(image, 1142.0, y);
    ticket(363.0) == Some(SCOREBOOK_PAPER)
        && ticket(458.0) == Some(SCOREBOOK_PAPER)
        && differs(ticket(575.0), SCOREBOOK_PAPER)
})];
/// The 13–13 `clear`: the ticket ready and no help on the first row.
pub const HELP_CLEARED: &[Part] = &[("ready", |image| {
    ticket_ready(image) && differs(help_pixel(image, |help| help.first), PAPER)
})];
/// `private-help`: two help rows.
pub const PRIVATE_HELP: &[Part] = &[("ready", |image| {
    help_pixel(image, |help| help.first) == Some(PAPER)
        && help_pixel(image, |help| help.second) == Some(HELP_ROWS[1])
})];
/// `average-help`: ST-056's one row.
pub const AVERAGE_HELP: &[Part] = &[("ready", average_help)];
/// `sf-thumbnail-help` and `ny-thumbnail-help`: one row with that thumbnail outlined.
pub const THUMBNAIL_HELP: [&[Part]; 2] = [
    &[("ready", showing_target::<0>)],
    &[("ready", showing_target::<1>)],
];
