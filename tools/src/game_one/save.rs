//! The regulation inning, the Visitor Save cases and their checkpoint, and the Glove
//! steps that the Save and the first extra pair share.
use super::*;

/// The prompts both seats can see once the Visitor Save settles.
const GAME_FINAL: &str = "Game one final";
pub(super) const EXTRA_INNING: &str = "Commit an extra-inning card";

/// The Visitor's Save choices.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Source {
    OnDeck,
    Lineup,
    Decline,
}

impl Source {
    const ALL: [Self; 3] = [Self::OnDeck, Self::Lineup, Self::Decline];

    /// The seat's choice.
    pub fn choice(self) -> &'static str {
        match self {
            Self::OnDeck => "visitor-save-on-deck",
            Self::Lineup => "visitor-save-lineup",
            Self::Decline => "decline-visitor-save",
        }
    }

    /// Its source card's match-study x, at y 743.
    fn x(self) -> f64 {
        match self {
            Self::OnDeck => 1251.0,
            Self::Lineup => 1502.0,
            Self::Decline => 1753.0,
        }
    }
}

/// One Visitor Save case: Python's `SaveCase`.
pub(super) struct SaveCase {
    /// The `--save-case` name and evidence directory.
    pub name: &'static str,
    pub source: Source,
    pub runs: [u64; 2],
    /// The prompt both seats see after it: [`GAME_FINAL`] or [`EXTRA_INNING`].
    pub outcome: &'static str,
    /// Whether the Save's source leaves a Glove target to choose before the outcome.
    pub glove: bool,
}

impl SaveCase {
    const fn new(
        name: &'static str,
        source: Source,
        runs: [u64; 2],
        outcome: &'static str,
        glove: bool,
    ) -> Self {
        Self {
            name,
            source,
            runs,
            outcome,
            glove,
        }
    }

    pub fn extra_inning(&self) -> bool {
        self.outcome == EXTRA_INNING
    }
}

/// Every stage reads a case's expected outcome here: the manager seats, the desktop
/// and the checkpoint replay. A tie opens the extra-inning pair (#50;
/// docs/foundation/rules.md, RB 7–9).
pub(super) const SAVE_CASES: [SaveCase; 4] = [
    SaveCase::new("decline", Source::Decline, [5, 4], GAME_FINAL, false),
    SaveCase::new("lineup", Source::Lineup, [5, 2], GAME_FINAL, false),
    SaveCase::new("on-deck", Source::OnDeck, [5, 3], GAME_FINAL, true),
    SaveCase::new("tie", Source::OnDeck, [2, 2], EXTRA_INNING, false),
];

/// A card in an extra-inning hand: its identity, the part `select_extra` names its
/// outline by, as Python's dict did, and whether selecting it offers Pinch hit.
pub(super) type Extra = (&'static str, &'static str, bool);

macro_rules! extra {
    ($identity:literal) => {
        extra!($identity, false)
    };
    ($identity:literal, $pinch:literal) => {
        ($identity, concat!($identity, " outlined"), $pinch)
    };
}

/// Each seat's seed-61 extra-inning hand after the tied Save, SF's then NY's. The
/// manager stage checks both clubs keep a Lineup, so only the printed PH marker
/// decides Pinch hit.
const TIE_HANDS: [[Extra; 3]; 2] = [
    [
        extra!("ST-009", false),
        extra!("ST-015", false),
        extra!("ST-013", false),
    ],
    [
        extra!("ST-051", true),
        extra!("ST-059", true),
        extra!("ST-057", false),
    ],
];

/// `member` of each entry of the list at `pointer`, as a list: Python's
/// `[entry[member] for entry in view[…]]`.
pub(super) fn each(view: &Value, pointer: &str, member: &str) -> Result<Value> {
    let found = list(view, pointer)?
        .iter()
        .map(|entry| at(entry, member).cloned())
        .collect::<Result<_>>()?;
    Ok(Value::Array(found))
}

/// The first index in the list at `pointer` whose `identity` is `identity`: Python's
/// `next(i for i, card in enumerate(…) if card["identity"] == identity)`.
fn index_of(view: &Value, pointer: &str, identity: &str) -> Result<usize> {
    for (index, card) in list(view, pointer)?.iter().enumerate() {
        if *at(card, "/identity")? == identity {
            return Ok(index);
        }
    }
    bail!("{identity} is not in {pointer}")
}

/// The fresh seed-0 desktop: its rendered opening, with the Home marker after NY's
/// runs. Returns the position it saved.
fn check_fresh_desktop(run: &Run) -> Result<Value> {
    let save = run.evidence.join("fresh-desktop.json");
    let log = run.evidence.join("fresh-desktop.log");
    let launch = run.game(&["--seed", "0"], TITLE, &save, &log).seat("sf");
    let mut desktop = Desktop::launch(launch.origin((0, 0)).startup(STARTUP_TIMEOUT))?;
    let path = run.evidence.join("fresh-desktop.png");
    // Exempt: first render of a fresh window.
    let fresh = desktop.capture_running(GAME_SIZE, &path, FRESH_OPENING)?;
    check_home_marker(&fresh, Team::Ny, "Seed-0 fresh desktop")?;
    desktop.close()?;
    position(&save)
}

/// The full route: the fresh desktop, both seeded openings through the seats and at
/// every client size, regulation through the seats and replayed on the desktop, and
/// each Visitor Save case at every size.
pub(super) fn play_game_one(run: &Run) -> Result<()> {
    let fresh = check_fresh_desktop(run)?;
    let mut traces = Vec::new();
    for (seed, reserving) in [(0, Team::Ny), (2, Team::Sf)] {
        let route = run.evidence.join(format!("seed-{seed}"));
        fs::create_dir(&route)?;
        traces.push(replay_managers(run, &route, seed, reserving)?);
        ensure!(
            seed != 0 || fresh == traces[0].initial_position,
            "The fresh desktop deal must match the seed-0 manager position"
        );
    }
    // The opening desk runs before regulation so a later case cannot hide it. Seed 0
    // has SF visiting and NY at Home; seed 2 the reverse.
    for (size, seed) in SIZES.into_iter().zip([0, 1, 1]) {
        let (visitor, home) = if seed == 0 {
            (Team::Sf, Team::Ny)
        } else {
            (Team::Ny, Team::Sf)
        };
        let root = client(&run.evidence, size);
        replay_desktop(run, &root, size, visitor, &traces[seed], home)?;
    }
    let regulation = run.evidence.join("regulation");
    fs::create_dir(&regulation)?;
    let initial = Some(traces[0].initial.as_slice());
    let replay = regulation_managers(run, &regulation, initial, false)?;
    for size in SIZES {
        regulation_desktop(run, &client(&regulation, size), size, &replay)?;
    }
    let known = run.evidence.join("regulation-with-reserves");
    fs::create_dir(&known)?;
    let with_reserve = regulation_managers(run, &known, initial, true)?.pending;
    let tied = tied_regulation(run, &run.evidence.join("tied-regulation"), false)?;
    let pending = [&replay.pending, &replay.pending, &with_reserve, &tied];
    for (case, pending) in SAVE_CASES.iter().zip(pending) {
        run_save_case(run, &run.evidence.join(case.name), case, pending, &SIZES)?;
    }
    Ok(())
}

/// What regulation leaves: the opener's save, the controls both seats pressed and
/// the save at the Visitor Save. Python's `(opener, trace, save)`.
pub(super) struct Regulation {
    pub opener: Vec<u8>,
    pub trace: Vec<Click>,
    pub pending: Vec<u8>,
}

/// The seed-0 regulation through both seats under `root`, from `initial` or a fresh
/// seeded deal, both managers reserving with `reserve` or keeping six. It reopens
/// NY's pending Glove and ends at the Visitor Save.
pub(super) fn regulation_managers(
    run: &Run,
    root: &Path,
    initial: Option<&[u8]>,
    reserve: bool,
) -> Result<Regulation> {
    let save = root.join("managers.json");
    if let Some(initial) = initial {
        fs::write(&save, initial)?;
    }
    let transcript = Transcript::create(&root.join("regulation.jsonl"))?;
    let open = |team: Team, directory: &Path, seeded: bool| {
        let mode: &[&str] = if seeded { &["--seed", "0"] } else { &[] };
        run.open_seat_in(mode, &transcript, directory, &save, team.name())
    };
    let mut seats = vec![
        open(Team::Sf, root, initial.is_none())?,
        open(Team::Ny, root, false)?,
    ];
    let mut reserved = [None, None];
    for (team, serial) in TEAMS.into_iter().zip([13, 60]) {
        let seat = &mut seats[team.index()];
        if reserve {
            let identity = format!("ST-{serial:03}");
            activate(seat, Target::Component(&format!("inspect-{identity}")))?;
            let view = activate(seat, Target::Choice(&format!("set-on-deck-{identity}")))?;
            let on_deck = format!("/observation/rosters/{}/on_deck", team.index());
            let card = at(&view, &on_deck)?;
            reserved[team.index()] = (!card.is_null()).then(|| card.clone());
        } else {
            activate(seat, Target::Choice("keep-six"))?;
        }
    }
    let opener = fs::read(&save)?;
    let visitor = seats[0].observe()?;
    activate(&mut seats[0], Target::Component("inspect-ST-002"))?;
    let view = at(&visitor, "/observation")?;
    read_piles(&mut seats[0], &save, view, reserved[0].as_ref())?;
    ensure!(
        names(&seats[0].observe()?, "choice")?.contains("play-ST-002"),
        "Returning from the opening desk must retain the Visitor's selected player"
    );

    // See tests/game_one.rs for the printed-rule expectations on both seed-0 routes.
    let sf = [2, 9, 15, 3, 14, if reserve { 1 } else { 13 }];
    let ny = [58, 46, 51, 52, 53, if reserve { 54 } else { 60 }];
    let mut trace = Vec::new();
    for (sf, ny) in sf.into_iter().zip(ny) {
        for (team, serial) in TEAMS.into_iter().zip([sf, ny]) {
            let identity = format!("ST-{serial:03}");
            let seat = &mut seats[team.index()];
            let save = &save;
            let view = Chooser { seat, team, save }.play(&mut trace, &identity)?;
            let event = at(last(&view, "/events")?, "/event")?;
            ensure!(
                *event == "threats_placed" || *event == "card_played",
                "Expected a settled play or pending Glove for {identity}"
            );
            if serial == 46 {
                reopen_glove(&mut seats, &mut trace, save, || {
                    let reopened = root.join("reopened-glove");
                    fs::create_dir(&reopened)?;
                    open(Team::Ny, &reopened, false)
                })?;
            }
        }
    }

    let choices: BTreeSet<String> = Source::ALL
        .into_iter()
        .filter(|&source| reserve || source != Source::OnDeck)
        .map(|source| source.choice().to_owned())
        .collect();
    let hits = if reserve {
        json!(["single", "single"])
    } else {
        json!(["triple"])
    };
    for (team, seat) in TEAMS.into_iter().zip(&mut seats) {
        let reply = seat.observe()?;
        let view = at(&reply, "/observation")?;
        let settled = || -> Result<bool> {
            for roster in list(view, "/rosters")? {
                if *at(roster, "/hand_count")? != 0 || list(roster, "/in_play")?.len() != 6 {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let offered = if team == Team::Sf {
            choices.clone()
        } else {
            BTreeSet::new()
        };
        ensure!(
            *at(view, "/acting_manager")? == "san_francisco"
                && names(&reply, "choice")? == offered
                && settled()?
                && each(view, "/field/diamonds", "/score")? == json!([5, 2])
                && each(view, "/field/threatened", "/hit")? == hits
                && *at(view, "/game_one_end/status")? == "visitor_save",
            "Regulation must end with only the Visitor eligible to answer Home's hits"
        );
    }
    quit_all(seats)?;
    fs::write(root.join("regulation-controls.json"), controls_json(&trace))?;
    Ok(Regulation {
        opener,
        trace,
        pending: fs::read(&save)?,
    })
}

/// NY's pending Glove after ST-046: SF observes the same field without a choice; NY,
/// reopened by `reopen`, has the same Glove, previews both identical hits without a
/// change to the save and uses its Glove.
fn reopen_glove(
    seats: &mut Vec<ManagerSeat>,
    trace: &mut Vec<Click>,
    save: &Path,
    reopen: impl FnOnce() -> Result<ManagerSeat>,
) -> Result<()> {
    let before = fs::read(save)?;
    let pending = seats[1].observe()?;
    let observer = seats[0].observe()?;
    ensure!(
        at(&pending, "/observation/field")? == at(&observer, "/observation/field")?
            && at(&observer, "/observation/decision")?.is_null()
            && {
                let components = names(&observer, "component")?;
                !components.contains("glove-hit-box-1") && !components.contains("glove-hit-box-2")
            },
        "SF must observe the public field while NY chooses its Glove box"
    );
    seats.pop().context("NY's seat is not open")?.quit()?;
    seats.push(reopen()?);
    let seat = &mut seats[1];
    ensure!(
        at(&seat.observe()?, "/observation")? == at(&pending, "/observation")?
            && fs::read(save)? == before,
        "The returning NY manager must have the same pending Glove"
    );
    let team = Team::Ny;
    let mut ny = Chooser { seat, team, save };
    for number in 1..=2 {
        let component = format!("glove-hit-box-{number}");
        let preview = ny.seat.observe()?;
        let control = seat::first(&preview, &component, &["component"])?
            .with_context(|| format!("No {component} control"))?;
        ensure!(
            text(control, "/label")?.contains(&format!("box {number}.")),
            "The identical printed hits need distinct box labels"
        );
        ny.choose(trace, Target::Component(&component))?;
        ensure!(
            fs::read(save)? == before,
            "A Glove preview changed the live save"
        );
    }
    ny.choose(trace, Target::Choice("commit-glove-target"))?;
    Ok(())
}

/// Replay regulation's trace on the desktop at `size`, both windows side by side
/// when they fit: each face rendered over the anchored park, Play beneath it, NY's
/// Glove reopened, and both seats at the pending Save with the managers' save.
pub(super) fn regulation_desktop(
    run: &Run,
    root: &Path,
    size: (u32, u32),
    replay: &Regulation,
) -> Result<()> {
    let save = desktop_save(root, &replay.opener)?;
    let width = size.0;
    let stadium = geometry(size);
    let desk = OpeningDesk::new(size);
    let overlapping = 2 * width + 32 > 4096;
    let open = |team: Team, suffix: &str| {
        let x = if team == Team::Ny && !overlapping {
            i32::try_from(width + 32)?
        } else {
            0
        };
        let label = format!("{}{suffix}", team.name());
        let description = format!("actual {} {} client", tuple(size), team.name());
        Window::open(
            run,
            root,
            (&save, &[]),
            team.name(),
            &label,
            (size, x),
            &description,
        )
    };
    let mut windows = vec![open(Team::Sf, "")?, open(Team::Ny, "")?];
    let mut face: Option<FaceBox> = None;
    let mut raised = Team::Ny;
    let focus = |windows: &[Window], seat: Team, raised: &mut Team| -> Result<()> {
        let window = &windows[seat.index()];
        window.desktop.raise()?;
        if overlapping && *raised != seat {
            // In Xvfb without a compositor, an overlapping raised window shows the
            // covered window's pixels until the raised window presents a fresh frame.
            window
                .desktop
                .wait_for_n_frames(2, "overlapping window redraw after raise")?;
        }
        *raised = seat;
        Ok(())
    };
    // Exempt: first render of a fresh window.
    let ny_opening = wait::wait_checked("NY opening desk before Visitor opener", TIMEOUT, || {
        let frame = windows[Team::Ny.index()].desktop.frame(size)?;
        Ok(match first_failure(READINGS, &frame) {
            None => Ok(frame),
            Some(part) => Err(part),
        })
    })?;
    let mut before: [Option<RgbImage>; 2] = [None, Some(ny_opening)];
    for (step, entry) in (1..).zip(&replay.trace) {
        let name = entry.target.name();
        if name == "glove-hit-box-1" {
            windows.pop().context("NY's window")?.desktop.close()?;
            windows.push(open(Team::Ny, "-reopened-glove")?);
            before[Team::Ny.index()] = None;
            raised = Team::Ny;
        }
        focus(&windows, entry.seat, &mut raised)?;
        let window = &windows[entry.seat.index()];
        let prior = before[entry.seat.index()].take();
        let picture = |label: &str| format!("{step:02}-{label}");
        let point = if let Some(serial) = name.strip_prefix("inspect-ST-") {
            let hand = format!("/clubs/{}/hand", entry.seat.index());
            let position = position(&save)?;
            let index = index_of(&position, &hand, &format!("ST-{serial}"))?;
            if step == 1 {
                // Exempt: first render of a fresh window.
                window.capture(&picture("visitor-opener"), READINGS)?;
                let column = i64::try_from(index % 3)?;
                desk.hand(442 + 233 * column, if index < 3 { 230 } else { 498 })
            } else {
                let count = list(&position, &hand)?.len();
                let prior = prior.context("Missing pre-input frame for regulation hand")?;
                let rendered = window.take_from(&picture("hand"), &prior, |image| {
                    regulation_hand(image, count, index).err()
                })?;
                check_park(&rendered, stadium.park)?;
                let shown = regulation_hand(&rendered, count, index)
                    .ok()
                    .context("The hand face vanished after capture")?;
                face = Some(shown);
                shown.center()
            }
        } else if name.starts_with("play-ST-") {
            if step == 2 {
                let prior = prior.context("Missing pre-input frame for Visitor play")?;
                window.capture_from(&picture("visitor-play"), ON_DECK_LIT, &prior)?;
                desk.footer(780, 682)
            } else {
                let face = face.context("No face was inspected before its play")?;
                // Python's `action_span` reads the stadium's gold, not the desk's.
                let gold = crate::checks::GOLD;
                let span = |image: &RgbImage| action_span(image, face, stadium.scale, gold);
                let prior = prior.context("Missing pre-input frame for Play action")?;
                let rendered = window.take_from(&picture("play"), &prior, |image| {
                    span(image).is_none().then_some("Play")
                })?;
                let (start, end) = span(&rendered).context("The play frame shows no Play")?;
                (face.center_x(), (start + end) / 2)
            }
        } else if let Some(number) = name.strip_prefix("glove-hit-box-") {
            let target = if number == "1" {
                // Exempt: first render of a reopened window.
                window.capture(&picture(&format!("before-box-{number}")), glove::PENDING)?;
                HitBox::BOTH[0]
            } else {
                let prior = prior.context("Missing pre-input frame for Glove box 2")?;
                window.capture_from(
                    &picture(&format!("before-box-{number}")),
                    glove::SELECTED[0],
                    &prior,
                )?;
                HitBox::BOTH[1]
            };
            target.point(size, false)
        } else {
            ensure!(name == "commit-glove-target", "Unknown control {name}");
            let prior = prior.context("Missing pre-input frame for Use Glove")?;
            window.capture_from(&picture("use-glove"), glove::SELECTED[1], &prior)?;
            HitBox::BOTH[1].point(size, true)
        };
        let hands_turn_over = replay
            .trace
            .get(step)
            .is_some_and(|next| next.seat != entry.seat);
        let pre_click = if name.starts_with("inspect-ST-")
            || name.starts_with("glove-hit-box-")
            || step == replay.trace.len()
            || hands_turn_over
        {
            Some(window.desktop.frame(size)?)
        } else {
            None
        };
        if !hands_turn_over && let Some(frame) = &pre_click {
            before[entry.seat.index()] = Some(frame.clone());
        }
        if step != 2 && name.starts_with("play-ST-") {
            // Wait for pointer arrival on Play, including when it sits beside PH.
            window.desktop.press_directly(point)?;
        } else {
            window.desktop.click(point, 1)?;
        }
        let description = format!("{} / {}", entry.seat.name(), entry.label);
        wait::for_digest(&save, &entry.save_digest, &description)?;
        if hands_turn_over {
            // Guard the local waiting-screen check against the pre-click frame with
            // `checked_after`, and keep the resulting waiting screen as the pre-input
            // frame for this seat's next turn (or final Save).
            let pre_click = pre_click.as_ref().context("Missing pre-click frame")?;
            let waiting = wait::checked_after(
                &format!("{} waiting screen after {}", entry.seat.name(), name),
                pre_click,
                TIMEOUT,
                || window.desktop.frame(size),
                |frame| match regulation_waiting(frame) {
                    None => Ok(frame.clone()),
                    Some(part) => Err(part),
                },
            )?;
            before[entry.seat.index()] = Some(waiting);
        }
    }
    // Capture NY first while it is still on top after the final play, then raise SF.
    for team in [Team::Ny, Team::Sf] {
        focus(&windows, team, &mut raised)?;
        let window = &windows[team.index()];
        let prior = before[team.index()]
            .as_ref()
            .context("Missing pre-input frame for pending Save")?;
        window.capture_from(
            &format!("save-pending-{}", team.name()),
            SAVE_PENDING,
            prior,
        )?;
    }
    ensure!(
        fs::read(&save)? == replay.pending,
        "Desktop regulation replay differs from both manager seats"
    );
    Ok(())
}

/// The regulation stadium's park and the board just below it.
fn regulation_park_and_board(
    image: &RgbImage,
    stadium: &crate::stadium::Geometry,
) -> Option<&'static str> {
    let (left, _, right, bottom) = stadium.park;
    let below = (i64::from(left + right) / 2, i64::from(bottom) + 2);
    if !harbor_rendered(image, stadium.park) {
        Some("harbor")
    } else if pixel(image, below) != Some(BOARD) {
        Some("board")
    } else {
        None
    }
}

/// The waiting screen after a regulation play or Glove commits: no hand faces in
/// slot 0, no Glove boxes, the park rendered and the board below it.
fn regulation_waiting(image: &RgbImage) -> Option<&'static str> {
    let stadium = geometry(image.dimensions());
    if faces_visible(image, &stadium.hand_faces[..1], stadium.scale) {
        Some("hand cleared")
    } else if !no_choices(image) {
        Some("choices cleared")
    } else {
        regulation_park_and_board(image, &stadium)
    }
}

/// The route's `hand` capture with `count` faces in hand, its one lambda split at its
/// `and`s: those faces framed, the park rendered and the board just below it.
/// Returns the requested face or the first part a frame fails.
pub fn regulation_hand(
    image: &RgbImage,
    count: usize,
    index: usize,
) -> Result<FaceBox, &'static str> {
    let stadium = geometry(image.dimensions());
    let face = locate_hand_faces(image, &stadium, count.min(6))
        .and_then(|faces| faces.get(index).copied())
        .ok_or("faces")?;
    if let Some(part) = regulation_park_and_board(image, &stadium) {
        return Err(part);
    }
    Ok(face)
}

/// The seed-61 regulation through both seats under `root`, tied 2–2 at the Visitor
/// Save. SF reserves ST-011; NY reserves ST-050 with `home_reserves`, otherwise
/// keeps six. Returns the save.
pub(super) fn tied_regulation(run: &Run, root: &Path, home_reserves: bool) -> Result<Vec<u8>> {
    fs::create_dir(root)?;
    let save = root.join("managers.json");
    let transcript = Transcript::create(&root.join("seats.jsonl"))?;
    let mut seats = vec![
        run.open_seat_in(&["--seed", "61"], &transcript, root, &save, "sf")?,
        run.open_seat_in(&[], &transcript, root, &save, "ny")?,
    ];
    activate(&mut seats[0], Target::Component("inspect-ST-011"))?;
    activate(&mut seats[0], Target::Choice("set-on-deck-ST-011"))?;
    if home_reserves {
        activate(&mut seats[1], Target::Component("inspect-ST-050"))?;
        activate(&mut seats[1], Target::Choice("set-on-deck-ST-050"))?;
    } else {
        activate(&mut seats[1], Target::Choice("keep-six"))?;
    }
    let closer = if home_reserves { 51 } else { 50 };
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, closer)] {
        for (seat, serial) in seats.iter_mut().zip([sf, ny]) {
            seat.play(&format!("ST-{serial:03}"), activate)?;
            let reply = seat.observe()?;
            let decision = at(&reply, "/observation/decision")?;
            if !truthy(decision) {
                continue;
            }
            match at(decision, "/decision")?.as_str() {
                Some("glove") => {
                    activate(seat, Target::Component("glove-hit-box-1"))?;
                    activate(seat, Target::Choice("commit-glove-target"))?;
                }
                Some("remove_runners") => {
                    activate(seat, Target::Choice("commit-runner-targets"))?;
                }
                _ => {}
            }
        }
    }
    quit_all(seats)?;
    Ok(fs::read(&save)?)
}

/// Both seats on one save: a new case directory `root` with its `managers.json` and
/// the `seats.jsonl` both seats write.
pub(super) struct Table<'a> {
    run: &'a Run<'a>,
    root: PathBuf,
    pub(super) save: PathBuf,
    transcript: Transcript,
}

impl<'a> Table<'a> {
    /// Create `root`, its save holding `position`.
    pub(super) fn create(run: &'a Run<'a>, root: &Path, position: &[u8]) -> Result<Self> {
        fs::create_dir(root)?;
        Self::within(run, root, position)
    }

    /// [`create`](Self::create) in the existing directory `root`.
    pub(super) fn within(run: &'a Run<'a>, root: &Path, position: &[u8]) -> Result<Self> {
        let save = root.join("managers.json");
        fs::write(&save, position)?;
        let transcript = Transcript::create(&root.join("seats.jsonl"))?;
        let root = root.to_owned();
        Ok(Self {
            run,
            root,
            save,
            transcript,
        })
    }

    /// `team`'s seat, its log `<team>-agent.log` under `root`.
    pub(super) fn open(&self, team: &str) -> Result<ManagerSeat> {
        let Self { run, root, .. } = self;
        run.open_seat_in(&[], &self.transcript, root, &self.save, team)
    }

    /// SF's seat, then NY's.
    pub(super) fn both(&self) -> Result<[ManagerSeat; 2]> {
        Ok([self.open("sf")?, self.open("ny")?])
    }
}

/// `case`'s Visitor Save from `pending` through both seats under `root`: privacy, the
/// read-only piles, the exact On Deck reading, the Glove target when there is one,
/// the runs, wins and prompt both seats see, and reopening. Returns the save at the
/// Glove target, when there is one, and the committed save.
fn visitor_save_managers(
    run: &Run,
    root: &Path,
    pending: &[u8],
    case: &SaveCase,
) -> Result<Checkpoint> {
    let table = Table::create(run, root, pending)?;
    let save = table.save.clone();
    let mut seats = table.both()?;
    let [sf, ny] = &mut seats;
    let visitor = at(&sf.observe()?, "/observation")?.clone();
    let home = at(&ny.observe()?, "/observation")?.clone();
    // Python's `.get`: a missing or null face is None.
    let on_deck = |view: &Value, index: usize| -> Result<Option<Value>> {
        let found = at(view, &format!("/rosters/{index}"))?.get("on_deck");
        Ok(found.filter(|card| !card.is_null()).cloned())
    };
    let reserved = on_deck(&visitor, 0)?;
    ensure!(
        at(&home, "/rosters/0")?.get("on_deck").is_none() && at(&home, "/decision")?.is_null(),
        "Home may not see Visitor's reserved face or choose a Save"
    );
    let position = position(&save)?;
    let blind = at(last(&position, "/clubs/0/lineup")?, "/identity")?;
    let leaked = format!("\"identity\": \"{}\"", plain(blind));
    for seat in [&mut *sf, &mut *ny] {
        ensure!(
            !python_json(&seat.observe()?.to_string())?.contains(&leaked),
            "The top Lineup identity leaked before the Save"
        );
    }
    read_piles(sf, &save, &visitor, reserved.as_ref())?;
    read_piles(ny, &save, &home, on_deck(&home, 1)?.as_ref())?;
    if let Some(reserved) = reserved.as_ref().filter(|card| truthy(card)) {
        let reading = activate(sf, Target::Component("inspect-save-on-deck"))?;
        ensure!(
            at(&reading, "/table/visitor_save_inspection/card")? == reserved
                && fs::read(&save)? == pending,
            "Inspect the exact On Deck player without committing"
        );
    }
    let mut current = activate(sf, Target::Choice(case.source.choice()))?;
    let mut glove = None;
    if truthy(at(&current, "/observation/field/glove_pending")?) {
        let target = fs::read(&save)?;
        activate(sf, Target::Component("glove-hit-box-2"))?;
        read_piles(sf, &save, at(&current, "/observation")?, None)?;
        ensure!(
            names(&sf.observe()?, "choice")?.contains("commit-glove-target")
                && fs::read(&save)? == target,
            "The Glove selection and pending Save must survive inspections"
        );
        ensure!(
            names(&ny.observe()?, "choice")?.is_empty(),
            "Home cannot choose the Save's target"
        );
        current = activate(sf, Target::Choice("commit-glove-target"))?;
        glove = Some(target);
    }
    ensure!(
        glove.is_some() == case.glove,
        "The Save must leave a Glove target exactly when expected"
    );
    let result = at(&current, "/observation")?.clone();
    let extra = case.extra_inning();
    let home_reply = ny.observe()?;
    let prompt = |reply: &Value| -> Result<bool> {
        Ok(*at(reply, "/table/stadium/prompt")? == case.outcome)
    };
    let wins = if extra { json!([0, 0]) } else { json!([1, 0]) };
    ensure!(
        each(&result, "/field/diamonds", "/score")? == json!(case.runs)
            && *at(&result, "/standing/wins")? == wins
            && !truthy(at(&result, "/field/threatened")?)
            && prompt(&current)?
            && prompt(&home_reply)?
            && at(&home_reply, "/observation/field")? == at(&result, "/field")?,
        "Both seats must see the expected runs, wins and outcome"
    );
    if extra {
        check_tie(
            &visitor,
            &result,
            reserved.as_ref(),
            [&current, &home_reply],
        )?;
    }
    let committed = fs::read(&save)?;
    let mut reopened = table.open("sf")?;
    ensure!(
        *at(&reopened.observe()?, "/observation")? == result && fs::read(&save)? == committed,
        "Reopening must keep the final result and save bytes"
    );
    reopened.quit()?;
    quit_all(seats.into())?;
    Ok(Checkpoint {
        pending: pending.to_vec(),
        glove,
        committed,
    })
}

/// The cycle-only Save from the tie: the Visitor's pre-Save field had no threats and
/// a runner on each diamond, both diamonds stay, the reserved card reaches the
/// Dugout, and each seat, SF's then NY's reply, holds exactly its expected hand and
/// a Lineup.
fn check_tie(
    visitor: &Value,
    result: &Value,
    reserved: Option<&Value>,
    replies: [&Value; 2],
) -> Result<()> {
    let field = at(visitor, "/field")?;
    let runners = || -> Result<bool> {
        for diamond in list(field, "/diamonds")? {
            if !list(diamond, "/bases")?.iter().any(truthy) {
                return Ok(false);
            }
        }
        Ok(true)
    };
    ensure!(
        !truthy(at(field, "/threatened")?)
            && runners()?
            && at(result, "/field/diamonds")? == at(field, "/diamonds")?
            && Some(at(last(result, "/rosters/0/dugout")?, "/card")?) == reserved,
        "The cycle-only Save must move the card and preserve both tied diamonds"
    );
    for (team, reply) in TEAMS.into_iter().zip(replies) {
        let view = at(reply, "/observation")?;
        let mut hand = BTreeMap::new();
        for entry in list(view, "/decision/hand")? {
            let pinch = at(entry, "/pinch_hitter")?.clone();
            hand.insert(plain(at(entry, "/card/identity")?), pinch);
        }
        let expected = TIE_HANDS[team.index()]
            .map(|(identity, _, pinch)| (identity.to_owned(), Value::Bool(pinch)));
        ensure!(
            hand == BTreeMap::from(expected)
                && truthy(at(view, &format!("/rosters/{}/lineup", team.index()))?),
            "{} must hold its expected extra-inning hand and keep a Lineup",
            team.name().to_uppercase()
        );
    }
    Ok(())
}

/// A manager checkpoint: the save the desktop starts from, the save at a Visitor
/// Save's Glove target when the Save leaves one, and the committed save. For a
/// Visitor Save it starts before the Save; for the first extra pair, at the reveal.
pub struct Checkpoint {
    pub pending: Vec<u8>,
    pub glove: Option<Vec<u8>>,
    pub committed: Vec<u8>,
}

/// Python's `write_save_checkpoint`: the Glove target's save when there is one, then
/// `pending.json`. The committed save is the managers' own `managers.json`.
pub(super) fn write_save_checkpoint(
    root: &Path,
    pending: &[u8],
    glove: Option<&[u8]>,
) -> Result<()> {
    if let Some(glove) = glove {
        fs::write(root.join("glove.json"), glove)?;
    }
    // Publish the pending position last so a restart can identify a complete manager run.
    publish(
        &root.join("pending.json.tmp"),
        &root.join("pending.json"),
        pending,
    )
}

/// Write `bytes` to `temporary`, then move it to `path`, so `path` appears whole.
pub(super) fn publish(temporary: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    fs::write(temporary, bytes)?;
    Ok(fs::rename(temporary, path)?)
}

/// A completed manager checkpoint in `root`, with a Glove target's save when
/// `needs_glove`; each save distinct and not empty.
pub fn read_save_checkpoint(root: &Path, needs_glove: bool) -> Result<Checkpoint> {
    let (pending, committed, glove) = (
        root.join("pending.json"),
        root.join("managers.json"),
        root.join("glove.json"),
    );
    ensure!(
        pending.is_file() && committed.is_file() && (!needs_glove || glove.is_file()),
        "Missing completed manager evidence in {}",
        root.display()
    );
    let (pending, committed) = (fs::read(pending)?, fs::read(committed)?);
    let glove = if needs_glove {
        Some(fs::read(glove)?)
    } else {
        None
    };
    ensure!(
        !pending.is_empty()
            && !committed.is_empty()
            && pending != committed
            && glove
                .as_ref()
                .is_none_or(|glove| !glove.is_empty() && *glove != pending && *glove != committed),
        "Incomplete manager checkpoint in {}",
        root.display()
    );
    Ok(Checkpoint {
        pending,
        glove,
        committed,
    })
}

/// Copy `source`'s completed manager checkpoint, and its `choices.json` when
/// `with_choices`, to a new `root` and announce it.
pub(super) fn restore_save_checkpoint(
    source: &Path,
    root: &Path,
    needs_glove: bool,
    with_choices: bool,
) -> Result<Checkpoint> {
    let checkpoint = read_save_checkpoint(source, needs_glove)?;
    fs::create_dir(root)?;
    fs::write(root.join("managers.json"), &checkpoint.committed)?;
    if with_choices {
        fs::write(root.join(CHOICES), fs::read(source.join(CHOICES))?)?;
    }
    write_save_checkpoint(root, &checkpoint.pending, checkpoint.glove.as_deref())?;
    println!("Replaying manager evidence from {}", source.display());
    Ok(checkpoint)
}

/// `case` from `pending` through the seats under `root`, then on the desktop at each
/// of `sizes`.
pub(super) fn run_save_case(
    run: &Run,
    root: &Path,
    case: &SaveCase,
    pending: &[u8],
    sizes: &[(u32, u32)],
) -> Result<()> {
    let checkpoint = visitor_save_managers(run, root, pending, case)?;
    write_save_checkpoint(root, &checkpoint.pending, checkpoint.glove.as_deref())?;
    for &size in sizes {
        visitor_save_desktop(run, &client(root, size), size, case, &checkpoint)?;
    }
    Ok(())
}

/// `case`'s Visitor Save from the checkpoint's pending save on the desktop at `size`:
/// the Save's sources, the On Deck help, the source clicked, the Glove target when
/// there is one, and the result in the Visitor's window and in Home's reopened
/// window, each matching the managers' saves.
pub(super) fn visitor_save_desktop(
    run: &Run,
    root: &Path,
    size: (u32, u32),
    case: &SaveCase,
    checkpoint: &Checkpoint,
) -> Result<()> {
    let committed = &checkpoint.committed;
    let save = desktop_save(root, &checkpoint.pending)?;
    let at = |x, y| design_point(size, x, y);
    let description = format!("actual {} Save client", tuple(size));
    let open = |team: Team, label: &str| {
        Window::open(
            run,
            root,
            (&save, &[]),
            team.name(),
            label,
            (size, 0),
            &description,
        )
    };
    let window = open(Team::Sf, "visitor")?;
    // Exempt: first render of a fresh window.
    window.capture("sources", SAVE_SOURCES)?;
    if case.source == Source::OnDeck {
        window.capture_after("on-deck-help", SAVE_ON_DECK_HELP, || {
            window.desktop.move_pointer(at(1250.0, 525.0))
        })?;
    }
    let before_source = window.desktop.frame(size)?;
    window.desktop.click(at(case.source.x(), 743.0), 1)?;
    let next = checkpoint.glove.as_ref().unwrap_or(committed);
    wait::for_save(&save, next, case.source.choice())?;
    let before = match checkpoint.glove.as_ref() {
        Some(glove) => SAVE_GLOVE.choose(&window, &save, glove, committed, Some(&before_source))?,
        None => before_source,
    };
    capture_result(
        &window,
        "visitor",
        Team::Sf,
        &save,
        case,
        committed,
        Some(&before),
    )?;
    drop(window);
    let window = open(Team::Ny, "home-reopened")?;
    // Exempt: first render of a reopened window.
    capture_result(&window, "home", Team::Ny, &save, case, committed, None)?;
    ensure!(
        fs::read(&save)? == *committed,
        "Reopening the result changed the save"
    );
    Ok(())
}

/// The Save's result in `team`'s window: the final Scorebook, or after a tie the
/// extra-inning commitment, where selecting each card offers Pinch hit only for a
/// PH-marked card and leaves the save alone. `before`, when the result follows a
/// Save source or Use Glove click in this window, is the frame grabbed just before
/// that click, which the result capture refuses (#157, #197).
fn capture_result(
    window: &Window,
    label: &str,
    team: Team,
    save: &Path,
    case: &SaveCase,
    committed: &[u8],
    before: Option<&RgbImage>,
) -> Result<()> {
    if !case.extra_inning() {
        let name = format!("{label}-final");
        match before {
            Some(before) => window.capture_from(&name, SAVE_FINAL, before)?,
            // Exempt: first render of a reopened window.
            None => window.capture(&name, SAVE_FINAL)?,
        };
        return Ok(());
    }
    ensure!(
        !case.glove,
        "A Use Glove Save cannot tie, so {label} has no extra-inning commitment after it"
    );
    // The extra-inning desk lacks the regulation features capture_review waits for.
    let name = format!("{label}-extra-commitment");
    match before {
        Some(before) => window.capture_from(&name, EXTRA_COMMITMENT_OPENED, before)?,
        // Exempt: first render of a reopened window.
        None => window.capture(&name, EXTRA_COMMITMENT_OPENED)?,
    };
    for card in TIE_HANDS[team.index()] {
        let (identity, _, pinch) = card;
        let (_, image) = select_extra(
            window,
            save,
            team,
            card,
            &format!("{label}-{identity}-"),
            &[],
        )?;
        let desk = ExtraDesk::new(image.dimensions());
        let (expected, offered) = if pinch {
            (PANEL, "available")
        } else {
            (DISABLED, "disabled")
        };
        ensure!(
            getpixel(&image, desk.pinch_hit())? == expected,
            "Pinch hit must be {offered} with {identity} selected"
        );
    }
    ensure!(
        fs::read(save)? == committed,
        "{label} selections changed the extra-inning save"
    );
    Ok(())
}

/// Select `card` in `team`'s extra-inning hand, the captures named `prefix…`: the
/// face's outline and Commit from hand appear, and the save stays. The frame grabbed
/// just before the click must pass `during`, such as a motion still running; the
/// route fails at once on that frame otherwise. Returns that frame and the selected
/// one.
pub(super) fn select_extra(
    window: &Window,
    save: &Path,
    team: Team,
    (identity, outlined, _): Extra,
    prefix: &str,
    during: &[Part],
) -> Result<(RgbImage, RgbImage)> {
    let before = fs::read(save)?;
    let hand = format!("/clubs/{}/hand", team.index());
    let slot = index_of(&position(save)?, &hand, identity)?;
    let path = |name: &str| window.root.join(format!("{prefix}{name}.png"));
    let size = window.size;
    let before_select = path("before-select");
    let unselected = window.desktop.frame(size)?;
    if let Some(part) = first_failure(during, &unselected) {
        unselected.save(&before_select)?;
        bail!(
            "Just before {identity} was selected, the frame failed {part}. See {}",
            before_select.display()
        );
    }
    window
        .desktop
        .click(ExtraDesk::new(size).face_point(slot), 1)?;
    // Saved after the click, so that encoding a large frame cannot delay it.
    unselected.save(&before_select)?;
    // Wait for this face's outline: after an earlier selection, Commit from hand is
    // already gold.
    let grab = || window.desktop.frame(size);
    let selected = path("selected");
    let image = wait::capture_until(
        &selected,
        Some(&unselected),
        false,
        TIMEOUT,
        grab,
        |image| {
            if extra_outlined(image) != [slot] {
                Some(outlined)
            } else if !extra_shows(image, ExtraDesk::commit, DESK_GOLD) {
                Some("Commit from hand available")
            } else {
                None
            }
        },
    )?;
    ensure!(
        fs::read(save)? == before,
        "Selecting {identity} changed the save"
    );
    Ok((unselected, image))
}

/// The fresh desktop's `opening_rendered`, split at its `and`.
pub const FRESH_OPENING: &[Part] = &[
    ("readings", |image| {
        shows(image, |desk| desk.readings(42, 537), PANEL)
    }),
    ("Set On Deck disabled", |image| {
        shows(image, SET_ON_DECK, DISABLED)
    }),
];
/// `save-pending-*`: no Glove choices and a runner on first.
pub const SAVE_PENDING: &[Part] = review!(|image| no_choices(image) && pawn_at(image, 1));
/// `sources`: the Save's source cards painted, more than 50 colours on the back.
pub const SAVE_SOURCES: &[Part] = review!(|image| {
    let size = image.dimensions();
    let start = design_point(size, 1452.0, 427.0);
    more_colours_than(image, start, design_point(size, 1552.0, 597.0), 50)
});
/// `on-deck-help`: help paper beside the hovered On Deck source.
pub const SAVE_ON_DECK_HELP: &[Part] =
    review!(|image| glove::study_pixel(image, 1700.0, 843.0) == Some(PAPER));
/// The match-study row of the unified single Use Glove button on the Visitor Save
/// and extra-inning desks.
const SAVE_ACTION_ROW: u16 = 723;
const EXTRA_ACTION_ROW: u16 = 723;

/// Python's `selection_is(image, BOX or None, action_y=ROW)`, 0 for neither box.
fn targets<const ROW: u16, const BOX: usize>(image: &RgbImage) -> bool {
    let selected = BOX.checked_sub(1).map(|index| HitBox::BOTH[index]);
    glove::selection_at(image, selected, f64::from(ROW))
}

/// The final Scorebook's paper: the San Francisco row at match-study (1142, 363) and
/// again at (1506, 363), and the In Play revenue box at (1140, 803). The Glove
/// targets' paper also covers (1142, 363), but the targets part at x 1506, and the
/// Glove desks show their action row or recent plays at (1140, 803) (#157).
fn final_scorebook(image: &RgbImage) -> bool {
    [(1142.0, 363.0), (1506.0, 363.0), (1140.0, 803.0)]
        .into_iter()
        .all(|(x, y)| glove::study_pixel(image, x, y) == Some(SCOREBOOK_PAPER))
}

/// `glove-pending`: both Save targets offered, neither selected.
pub const SAVE_GLOVE_PENDING: &[Part] = review!(targets::<SAVE_ACTION_ROW, 0>);
/// `glove-selected`: the second Save target selected.
pub const SAVE_GLOVE_SELECTED: &[Part] = review!(targets::<SAVE_ACTION_ROW, 2>);
/// `*-final`: the final Scorebook.
pub const SAVE_FINAL: &[Part] = review!(final_scorebook);

/// The extra-inning desktop's `take`: [`review!`] whose `ready` first needs the
/// Scorebook's gold border at match-study (300, 820).
macro_rules! scorebook {
    ($ready:expr) => {
        review!(|image| {
            glove::border_at(image, 300.0, 820.0, &[crate::checks::GOLD]) && $ready(image)
        })
    };
}
/// `visitor-observes-joint-reveal`: SF has no Glove choices.
pub const EXTRA_REVEAL: &[Part] = scorebook!(no_choices);
/// `home-glove`: both singles offered, neither selected.
pub const EXTRA_GLOVE_PENDING: &[Part] = scorebook!(targets::<EXTRA_ACTION_ROW, 0>);
/// `home-glove-selected`: the first single selected.
pub const EXTRA_GLOVE_SELECTED: &[Part] = scorebook!(targets::<EXTRA_ACTION_ROW, 1>);
/// `settled-scorebook`: the settled Scorebook's paper.
pub const EXTRA_SETTLED: &[Part] = scorebook!(final_scorebook);

/// One desk's Glove choice on the desktop, Python's Visitor Save and extra-inning
/// steps: the pending and selected captures, the match-study row the projections
/// end above, the target, the confirmation's match-study point, and the messages
/// for a save the selection changed and for the wait for the settled save.
pub(super) struct GloveSteps {
    captures: [(&'static str, &'static [Part]); 2],
    floor: f64,
    target: HitBox,
    confirm: (f64, f64),
    messages: [&'static str; 2],
}

const SAVE_GLOVE: GloveSteps = GloveSteps {
    captures: [
        ("glove-pending", SAVE_GLOVE_PENDING),
        ("glove-selected", SAVE_GLOVE_SELECTED),
    ],
    floor: 697.0,
    target: HitBox::BOTH[1],
    confirm: (1722.0, 723.0),
    messages: ["Selecting a Save target changed the save", "Use Glove"],
};

pub(super) const EXTRA_GLOVE: GloveSteps = GloveSteps {
    captures: [
        ("home-glove", EXTRA_GLOVE_PENDING),
        ("home-glove-selected", EXTRA_GLOVE_SELECTED),
    ],
    floor: 697.0,
    target: HitBox::BOTH[0],
    confirm: (1722.0, EXTRA_ACTION_ROW as f64),
    messages: [
        "Glove selection changed the save before confirmation",
        "the manager's settled extra-inning save",
    ],
};

impl GloveSteps {
    /// Capture both targets and check their projections, select the target and
    /// require that `save` still holds `held`, then confirm and wait for `settled`.
    /// `before_pending` is the frame grabbed just before the click that entered this
    /// Glove choice in the same window, or `None` on a fresh window's first render.
    /// Returns the frame grabbed just before the confirmation, for the capture of the
    /// Scorebook it settles to refuse (#157).
    pub(super) fn choose(
        &self,
        window: &Window,
        save: &Path,
        held: &[u8],
        settled: &[u8],
        before_pending: Option<&RgbImage>,
    ) -> Result<RgbImage> {
        let [(pending, unselected), (selected, chosen)] = self.captures;
        let [changed, settling] = self.messages;
        let targets = match before_pending {
            Some(before) => window.capture_from(pending, unselected, before)?,
            // Exempt: first render of a fresh window.
            None => window.capture(pending, unselected)?,
        };
        check_save_projections(&targets, self.floor)?;
        let point = self.target.point(window.size, false);
        window.capture_after(selected, chosen, || window.desktop.click(point, 1))?;
        ensure!(fs::read(save)? == held, "{changed}");
        let (x, y) = self.confirm;
        let before = window.desktop.frame(window.size)?;
        window.desktop.click(design_point(window.size, x, y), 1)?;
        wait::for_save(save, settled, settling)?;
        Ok(before)
    }
}

/// Neither Glove preview has a confirmation button in this frame. Find the bottom of
/// each paper card at its inner left edge and look for projection ink below it, down
/// to match-study row `action_top`.
pub fn check_save_projections(image: &RgbImage, action_top: f64) -> Result<()> {
    let size = image.dimensions();
    for (number, offset) in [(1, 0.0), (2, 329.0)] {
        let (edge_x, top) = design_point(size, 1252.0 + offset, 360.0);
        let (_, limit) = design_point(size, 0.0, action_top);
        let mut bottom = top - 1;
        for y in top..limit {
            if getpixel(image, (edge_x, y))? == SCOREBOOK_PAPER {
                bottom = y;
            }
        }
        ensure!(
            bottom >= top,
            "Missing Glove projection card for box {number}"
        );
        let (left, _) = design_point(size, 1252.0 + offset, 0.0);
        let (right, _) = design_point(size, 1543.0 + offset, 0.0);
        // Pillow's `crop` refuses a box that ends above its start.
        ensure!(
            limit >= bottom + 2,
            "Coordinate 'lower' is less than 'upper'"
        );
        let below = pillow::crop(image, (left, bottom + 2, right, limit));
        // The projection uses dark warm ink against the cool blue-green board.
        ensure!(
            !below.pixels().any(|colour| {
                let [red, green, blue] = colour.0;
                blue < green && green < red && red < 65
            }),
            "Glove projection text spills below box {number}"
        );
    }
    Ok(())
}
