//! `--extra-inning`: the first extra pair through both seats and the desktop, and
//! the extra-inning desk's reading, [`ExtraDesk`].
use super::*;

/// `--extra-inning`: the first extra pair's manager checkpoint, fresh or copied from
/// `earlier`, then the desktop at `size`.
pub(super) fn extra_inning(run: &Run, earlier: Option<&Path>, size: (u32, u32)) -> Result<()> {
    let checkpoint = run.evidence.join("extra-inning");
    if let Some(earlier) = earlier {
        restore_save_checkpoint(&earlier.join("extra-inning"), &checkpoint, false, false)?;
    } else {
        fs::create_dir(&checkpoint)?;
        extra_inning_managers(run, &checkpoint)?;
    }
    extra_inning_desktop(run, &client(&run.evidence, size), size, &checkpoint)
}

/// Seed 61's tie through the seats under `root`, then NY seals ST-059 from each
/// source in turn while SF's complete reply stays the same. After the On Deck pinch
/// hit SF reveals ST-009 and NY's Glove cancels the first single, 3–2. The
/// checkpoint is that reveal's save and the settled save.
fn extra_inning_managers(run: &Run, root: &Path) -> Result<()> {
    // Keep NY's known Glove for the pair. ST-051 closes regulation in its place.
    let tied = root.join("tied.json");
    fs::write(&tied, tied_regulation(run, &root.join("regulation"), true)?)?;
    {
        let transcript = Transcript::create(&root.join("visitor-save.jsonl"))?;
        let mut sf = run.open_seat_in(&[], &transcript, root, &tied, "sf")?;
        let view = activate(&mut sf, Target::Choice("decline-visitor-save"))?;
        ensure!(
            each(at(&view, "/observation")?, "/field/diamonds", "/score")? == json!([2, 2]),
            "Seed 61 must reach extra innings at 2–2"
        );
        sf.quit()?;
    }
    let tied = fs::read(&tied)?;
    let (_, sf, expected) = seal(run, root, &tied, Sealed::Hand, None)?;
    sf.quit()?;
    let (table, mut sf, _) = seal(run, root, &tied, Sealed::OnDeck, Some(&expected))?;
    let revealed = extra_play(&mut sf, "ST-009", None)?;
    ensure!(
        at(&revealed, "/observation/decision")?.is_null() && names(&revealed, "choice")?.is_empty(),
        "SF cannot select NY's Glove target"
    );
    let pending = fs::read(&table.save)?;
    sf.quit()?;

    let mut ny = table.open("ny")?;
    let view = at(&ny.observe()?, "/observation")?.clone();
    let decision = at(&view, "/decision")?;
    let [batter, defender] = list(&view, "/field/extra_pair")?.as_slice() else {
        bail!("The seat reported an extra pair that is not two cards");
    };
    let aimed = || -> Result<bool> {
        let targets = list(decision, "/targets")?;
        Ok(targets.len() == 2
            && targets
                .iter()
                .try_fold(true, |all, target| -> Result<bool> {
                    Ok(all && at(target, "/target/card")? == batter)
                })?)
    };
    ensure!(
        *at(batter, "/identity")? == "ST-009"
            && *at(defender, "/identity")? == "ST-050"
            && *at(decision, "/decision")? == "glove"
            && aimed()?,
        "NY must choose between SF's two revealed singles"
    );
    for (role, card) in [("defender", defender), ("batter", batter)] {
        let component = format!("inspect-glove-{role}");
        let inspected = activate(&mut ny, Target::Component(&component))?;
        let reading = at(&inspected, "/table/glove_inspection")?;
        ensure!(
            truthy(reading) && at(reading, "/card")? == card && fs::read(&table.save)? == pending,
            "Wrong card or changed save for {role} inspection"
        );
    }
    activate(&mut ny, Target::Component("glove-hit-box-1"))?;
    let result = activate(&mut ny, Target::Choice("commit-glove-target"))?;
    ensure!(
        each(at(&result, "/observation")?, "/field/diamonds", "/score")? == json!([3, 2]),
        "SF must win 3–2 after NY cancels the first single"
    );
    ny.quit()?;
    let committed = fs::read(&table.save)?;
    let (_, sf, _) = seal(run, root, &tied, Sealed::Lineup, Some(&expected))?;
    sf.quit()?;
    // The checkpoint is complete after the three privacy comparisons and the Glove route.
    fs::write(root.join("managers.json"), &committed)?;
    write_save_checkpoint(root, &pending, None)
}

/// Where NY's sealed ST-059 comes from: the hand, or a pinch hit from On Deck or the
/// Lineup. Python's `source`, which names its case directory.
#[derive(Clone, Copy, PartialEq)]
enum Sealed {
    Hand,
    OnDeck,
    Lineup,
}

impl Sealed {
    fn name(self) -> &'static str {
        match self {
            Self::Hand => "hand",
            Self::OnDeck => "on-deck",
            Self::Lineup => "lineup",
        }
    }
}

/// NY seals ST-059 from `source` on a copy of `tied` in `root/<source>` while SF
/// waits, and SF's complete reply equals `expected` when given. Returns the case's
/// table, SF reopened on the sealed save, and that reply.
fn seal<'a>(
    run: &'a Run,
    root: &Path,
    tied: &[u8],
    source: Sealed,
    expected: Option<&Value>,
) -> Result<(Table<'a>, ManagerSeat, Value)> {
    let name = source.name();
    let table = Table::create(run, &root.join(name), tied)?;
    let mut seats = table.both()?;
    let [sf, ny] = &mut seats;
    let before = sf.observe()?;
    activate(ny, Target::Component("inspect-ST-059"))?;
    if source != Sealed::Hand {
        activate(ny, Target::Component("pinch-hit-options"))?;
    }
    ensure!(
        sf.observe()? == before && fs::read(&table.save)? == tied,
        "Inspecting a private choice changed the other seat or save"
    );
    let choice = match source {
        Sealed::Hand => "commit-extra-ST-059".to_owned(),
        _ => format!("pinch-hit-{name}"),
    };
    let waiting = activate(ny, Target::Choice(&choice))?;
    ensure!(
        at(&waiting, "/observation/decision")?.is_null() && names(&waiting, "choice")?.is_empty(),
        "NY must wait after sealing its commitment"
    );
    let outstanding = sf.observe()?;
    let view = at(&outstanding, "/observation")?;
    ensure!(
        *at(view, "/extra_commitments")? == json!([false, true])
            && !at(view, "/field")?
                .as_object()
                .context("The seat reported a field that is not an object")?
                .contains_key("extra_pair"),
        "SF saw a card before sealing its own choice"
    );
    ensure!(
        expected.is_none_or(|expected| outstanding == *expected),
        "{name} changed the complete SF observation"
    );
    let sealed = fs::read(&table.save)?;
    quit_all(seats.into())?;
    let mut sf = table.open("sf")?;
    ensure!(
        sf.observe()? == outstanding && fs::read(&table.save)? == sealed,
        "Reopening after {name} changed the outstanding seat or save"
    );
    Ok((table, sf, outstanding))
}

/// The checkpoint's reveal on the desktop at `size` under `root`: SF only observes
/// it; NY's Glove offers both singles, selecting the first leaves the save, and Use
/// Glove settles the managers' 3–2 save and its Scorebook.
fn extra_inning_desktop(run: &Run, root: &Path, size: (u32, u32), checkpoint: &Path) -> Result<()> {
    let Checkpoint {
        pending, committed, ..
    } = read_save_checkpoint(checkpoint, false)?;
    let save = desktop_save(root, &pending)?;
    let description = format!("actual extra-inning client {}", tuple(size));
    let open = |team: Team| {
        let seat = team.name();
        Window::open(run, root, (&save, &[]), seat, seat, (size, 0), &description)
    };
    let window = open(Team::Sf)?;
    // Exempt: first render of a fresh window.
    window.capture("visitor-observes-joint-reveal", EXTRA_REVEAL)?;
    ensure!(
        fs::read(&save)? == pending,
        "Visitor observation changed the pending reveal"
    );
    drop(window);
    let window = open(Team::Ny)?;
    // `home-glove` is exempt as the first render of a fresh window (`None`).
    let before = EXTRA_GLOVE.choose(&window, &save, &pending, &committed, None)?;
    window.capture_from("settled-scorebook", EXTRA_SETTLED, &before)?;
    Ok(())
}

/// An independent reading of the extra-inning desk: Python's `extra_desk`. The desk
/// is at most 1280 units of the 1080 × 720 design wide, centred in the window.
pub struct ExtraDesk {
    /// The desk's width in design units.
    pub width: f64,
    /// The field's width in design units.
    pub field: f64,
    scale: f64,
    left: f64,
    top: f64,
}

impl ExtraDesk {
    pub fn new(size: (u32, u32)) -> Self {
        let scale = crate::checks::scale(size);
        let (width, height) = (f64::from(size.0), f64::from(size.1));
        let desk = f64::min(width / scale, 1280.0);
        Self {
            width: desk,
            field: 328.0 + round((desk - 1080.0) * 0.53) as f64,
            scale,
            left: (width - desk * scale) / 2.0,
            top: (height - 720.0 * scale) / 2.0,
        }
    }

    /// The window point of desk point `(x, y)`.
    pub fn at(&self, x: f64, y: f64) -> (i64, i64) {
        (
            round(self.left + x * self.scale),
            round(self.top + y * self.scale),
        )
    }

    /// Hand face `slot`'s left edge and width in desk units: Python's
    /// `extra_face_span`.
    pub fn face(&self, slot: usize) -> (f64, f64) {
        let left = self.field + 56.0;
        let span = self.width - left - 22.0;
        let face = ((span - 24.0) / 3.0).floor();
        let inset = ((span - 3.0 * face - 24.0) / 2.0).floor();
        (left + inset + (face + 12.0) * slot as f64, face)
    }

    /// The middle of hand face `slot`: Python's `extra_face_point`.
    pub fn face_point(&self, slot: usize) -> (i64, i64) {
        let (left, face) = self.face(slot);
        self.at(left + face / 2.0, 300.0)
    }

    /// Where Commit from hand's colour is read.
    pub fn commit(&self) -> (i64, i64) {
        self.at(self.width - 225.0, 666.0)
    }

    /// Where Pinch hit's colour is read.
    pub fn pinch_hit(&self) -> (i64, i64) {
        self.at(self.width - 410.0, 666.0)
    }
}

/// Whether `place` on the frame's extra-inning desk shows `colour`. A predicate has
/// no error to give, so a point off the frame never matches.
pub(super) fn extra_shows(
    image: &RgbImage,
    place: fn(&ExtraDesk) -> (i64, i64),
    colour: [u8; 3],
) -> bool {
    let point = place(&ExtraDesk::new(image.dimensions()));
    pillow::shows(image, point, colour).is_ok_and(|shown| shown)
}

/// The hand slots whose gold selection outline, 3 to 6 desk units outside the face,
/// the frame shows.
pub fn extra_outlined(image: &RgbImage) -> Vec<usize> {
    let desk = ExtraDesk::new(image.dimensions());
    (0..3)
        .filter(|&slot| pixel(image, desk.at(desk.face(slot).0 - 4.5, 300.0)) == Some(DESK_GOLD))
        .collect()
}

/// Whether the extra-inning heading starts at its margin and spans `prompt`'s width.
/// Each heading character advances 16 desk units, so a prompt one character longer
/// or shorter misses the tolerance at every client size.
fn extra_prompt_is(image: &RgbImage, prompt: &str) -> bool {
    let desk = ExtraDesk::new(image.dimensions());
    let (left, top) = desk.at(desk.field + 56.0, 92.0);
    let (right, bottom) = desk.at(desk.width - 22.0, 116.0);
    let heading = pillow::crop(image, (left, top, right, bottom));
    // Pillow's `convert("L")`, thresholded above 200, then the ink's `getbbox`.
    let ink = heading.enumerate_pixels().filter_map(|(x, _, colour)| {
        let [r, g, b] = colour.0.map(u32::from);
        ((r * 19595 + g * 38470 + b * 7471 + 0x8000) >> 16 > 200).then_some(x)
    });
    let (first, end) = ink.fold((u32::MAX, 0), |(first, end), x| {
        (first.min(x), end.max(x + 1))
    });
    let characters = prompt.chars().count() as f64;
    first < end
        && f64::from(first) / desk.scale < 6.0
        && (f64::from(end - first) / desk.scale - 16.0 * characters).abs() < 3.0
}

/// More than 50 colours within 20 pixels of the middle of each hand face.
fn extra_hand_painted(image: &RgbImage) -> bool {
    let desk = ExtraDesk::new(image.dimensions());
    (0..3).all(|slot| {
        let (x, y) = desk.face_point(slot);
        more_colours_than(image, (x - 20, y - 20), (x + 20, y + 20), 50)
    })
}

/// The unselected commitment desk, named so a timeout reports the missing part.
pub const EXTRA_COMMITMENT_OPENED: &[Part] = &[
    ("commitment prompt", |image| {
        extra_prompt_is(image, EXTRA_INNING)
    }),
    ("three painted hand faces", extra_hand_painted),
    ("Commit from hand disabled", |image| {
        extra_shows(image, ExtraDesk::commit, DISABLED)
    }),
    ("Pinch hit disabled", |image| {
        extra_shows(image, ExtraDesk::pinch_hit, DISABLED)
    }),
];
