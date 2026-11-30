//! `scripts/native-buy-round --game-two`: the reviewed Expert continuation, from the
//! buy order through Foxx's Glove against Maris, replayed through both manager seats
//! and then through the ordinary X11 window at 1080 × 720 and 3840 × 2160.
//!
//! Ported from `scripts/native_game_two.py`, which defines what is checked: the
//! waiting manager's read-only order page, both purchases and demotions, the public
//! Dugouts, Game 2's private hands, both Glove previews and the committed field
//! through the seats; then every control the seats pressed, pressed again in the
//! window at the point the frame shows it, with the save's digest after each and the
//! final saves byte for byte. Its colours, fractions and bands are that route's and
//! its imports'; nothing comes from the game's layout.
use crate::{
    buy_round::{self, FIXTURE, MODE, TITLE, position},
    checks::{Bounds, GOLD, Part, pixel, point, same_within},
    desktop::{self, Desktop, Launch},
    glove::{choice_point, no_choices, pawn_at, selection_is},
    market::{FaceBox, PAPER, annotation, card_boxes},
    order::{CHOOSER_READY, OBSERVER_READY},
    seat::{ManagerSeat, Target, truthy},
    signing::{
        FINISH_BUTTONS, PENDING_DEMOTION, demotion_action, finish_buttons, secondary_offer_faces,
    },
    source::{Executable, evidence_directory},
    stadium::{self, BOARD, action_span, check_park, faces_visible},
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::time::Duration;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use unfolded_dev_tools::{digest, process::pause};

const LAUNCHER: &str = "scripts/native-buy-round --game-two";

/// How long the route rests between the frame that shows a control and the input
/// on it. Python spent about this long reading the frame in Pillow and saving it
/// before each input. Pressing sooner can land on a board the game is about to
/// rebuild after the previous change, and a rebuilt board ignores a press until the
/// pointer moves (#119). Python's own route lost such a press too, once in five runs.
const PACE: Duration = Duration::from_millis(350);
pub const SIZES: [(u32, u32); 2] = [(1080, 720), (3840, 2160)];

/// The matchup panel's colour at 4 % across and 26 % down.
const MATCHUP: [u8; 3] = [36, 60, 64];
/// What the Dugout pages may not show at their five sampled points.
const BEHIND_DUGOUTS: [[u8; 3]; 3] = [BOARD, MATCHUP, [64, 94, 99]];

/// The matchup page shows: Python's closure `matchup`.
pub fn matchup(image: &RgbImage) -> bool {
    pixel(image, point(image.dimensions(), 0.04, 0.26)) == Some(MATCHUP)
}

/// A public Dugout covers the matchup: Python's closure `dugouts`.
pub const DUGOUTS: &[Part] = &[
    ("matchup hidden", |image| !matchup(image)),
    ("dugout faces", |image| {
        [0.134, 0.317, 0.5, 0.683, 0.866].into_iter().all(|x| {
            pixel(image, point(image.dimensions(), x, 0.45))
                .is_some_and(|colour| !BEHIND_DUGOUTS.contains(&colour))
        })
    }),
];

pub const MATCHUP_SHOWN: &[Part] = &[("matchup", matchup)];

/// Python's closure `field_frame_ready`: the board shows just below the park, so the
/// lower part of a cold reopen's resized client is painted.
pub fn field_frame_ready(image: &RgbImage) -> bool {
    let (left, _, right, bottom) = stadium::geometry(image.dimensions()).1;
    pixel(
        image,
        (i64::from((left + right) / 2), i64::from(bottom) + 2),
    ) == Some(BOARD)
}

/// The resolved public view each seat ends on: Python's
/// `field_frame_ready(image) and no_choices(image) and pawn_at(image, 1)`.
pub const COMMITTED: &[Part] = &[
    ("lower board", field_frame_ready),
    ("no choices", no_choices),
    ("runner on first", |image| pawn_at(image, 1)),
];

/// `SELECTION[n]`: Python's `selection_is(image, n)`, neither box for 0.
pub const SELECTION: [&[Part]; 3] = [
    &[("selection", |image| selection_is(image, 0))],
    &[("selection", |image| selection_is(image, 1))],
    &[("selection", |image| selection_is(image, 2))],
];

#[derive(clap::Args)]
pub struct Args {
    /// Path to the audited owner-local collection
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Use a specific built executable
    #[arg(long)]
    executable: Option<PathBuf>,
}

pub fn run(args: Args) -> Result<ExitCode> {
    let evidence = evidence_directory("baseball-native-game-two.")?;
    println!("Native game-two evidence in {}", evidence.display());
    desktop::check_display(LAUNCHER, SIZES[1])?;
    let executable = Executable::select(args.executable.as_deref(), None)?;
    executable.record(&evidence)?;
    smoke(&executable.path, args.assets.as_deref(), &evidence)?;
    Ok(ExitCode::SUCCESS)
}

/// One control a manager seat pressed: Python's `Click`, recorded in `controls.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Click {
    pub seat: &'static str,
    /// `component` or `choice`.
    pub kind: &'static str,
    pub name: String,
    pub label: String,
    pub point: (i64, i64),
    /// The save's digest after the press.
    pub save_digest: String,
}

/// `controls.json` as Python's `json.dumps([asdict(entry) …], indent=2) + "\n"`
/// wrote it.
pub fn controls_json(trace: &[Click]) -> String {
    if trace.is_empty() {
        return "[]\n".to_owned();
    }
    let entries: Vec<String> = trace
        .iter()
        .map(|click| {
            let text = |key: &str, value: &str| format!("    \"{key}\": {},\n", ascii(value));
            let (x, y) = click.point;
            format!(
                "  {{\n{}{}{}{}    \"point\": [\n      {x},\n      {y}\n    ],\n    \"save_digest\": {}\n  }}",
                text("seat", click.seat),
                text("kind", click.kind),
                text("name", &click.name),
                text("label", &click.label),
                ascii(&click.save_digest),
            )
        })
        .collect();
    format!("[\n{}\n]\n", entries.join(",\n"))
}

/// A JSON string as Python's `json.dumps` writes it, every character outside
/// printable ASCII escaped.
fn ascii(text: &str) -> String {
    crate::seat::python_json(&Value::from(text).to_string()).expect("a JSON string")
}

/// The value at JSON `pointer` in `value`, which must be there, as Python's
/// subscripts required.
fn at<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
    value
        .pointer(pointer)
        .with_context(|| format!("The seat's reply has no {pointer}"))
}

/// A value as Python's f-string writes it: a string without its quotes.
fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn smoke(executable: &Path, assets: Option<&Path>, evidence: &Path) -> Result<()> {
    let fixture = buy_round::fixture();
    let starting = fs::read(&fixture).with_context(|| format!("Cannot read {FIXTURE}"))?;
    let executable_digest = digest(executable)?;
    fs::write(
        evidence.join("inputs.sha256"),
        format!(
            "{executable_digest}  {}\n{}  starting-position.json\n",
            executable.display(),
            digest(&fixture)?
        ),
    )?;
    fs::write(evidence.join("starting-position.json"), &starting)?;
    let agent_save = evidence.join("agent-series.json");
    fs::write(&agent_save, &starting)?;
    let mut trace = Vec::new();
    let replayed = replay_managers(executable, assets, evidence, &agent_save, &mut trace);
    fs::write(evidence.join("controls.json"), controls_json(&trace))?;
    replayed?;
    println!("The two JSON-lines managers completed the game-two replay.");
    for size in SIZES {
        let (width, height) = size;
        let directory = evidence.join(format!("{width}x{height}"));
        fs::create_dir(&directory)?;
        let desktop_save = directory.join("desktop-series.json");
        fs::write(&desktop_save, &starting)?;
        let window = Window {
            executable,
            assets,
            evidence: &directory,
            save: &desktop_save,
            size,
        };
        window.replay(&trace)?;
        ensure!(
            fs::read(&desktop_save)? == fs::read(&agent_save)?,
            "X11 at ({width}, {height}) saved a different result"
        );
        println!(
            "The full X11 replay at {width} × {height} matched the manager save byte for byte."
        );
    }
    ensure!(
        digest(executable)? == executable_digest,
        "The game executable changed during the replay"
    );
    Ok(())
}

/// One manager seat that records each control it presses: Python's `choose_sf` and
/// `choose_ny`, `native_game_two.activate` with the run's trace.
struct Chooser<'a> {
    seat: &'a mut ManagerSeat,
    name: &'static str,
    save: &'a Path,
}

impl Chooser<'_> {
    fn choose(&mut self, trace: &mut Vec<Click>, target: Target<'_>) -> Result<Value> {
        let (control, observation) = self.seat.activate_control(target)?;
        let position = at(&control, "/position")?
            .as_array()
            .context("The control's position is not a list")?;
        let axis = |value: &Value| {
            value
                .as_f64()
                .map(crate::checks::round)
                .context("The control's position is not numeric")
        };
        let [x, y] = position.as_slice() else {
            bail!("The control's position is not a point");
        };
        trace.push(Click {
            seat: self.name,
            kind: target.member(),
            name: target.name().to_owned(),
            label: at(&control, "/label")?
                .as_str()
                .context("The control's label is not text")?
                .to_owned(),
            point: (axis(x)?, axis(y)?),
            save_digest: digest(self.save)?,
        });
        Ok(observation)
    }

    /// Python's `purchase`: sign `identity` from slot five, which reveals
    /// `replacement`, demote `demotion` and pass.
    fn purchase(
        &mut self,
        trace: &mut Vec<Click>,
        identity: &str,
        demotion: &str,
        replacement: &str,
    ) -> Result<Value> {
        let market = self.choose(trace, Target::Component("inspect-slot-5"))?;
        let card = at(&market, "/offers/4/player/card")?.clone();
        ensure!(
            *at(&card, "/identity")? == identity,
            "Expected {identity} in slot five"
        );
        let sign = format!("sign-5-{}", plain(at(&card, "/instance")?));
        let signed = self.choose(trace, Target::Choice(&sign))?;
        let last = at(&signed, "/events")?
            .as_array()
            .and_then(|events| events.last())
            .context("The signing reported no event")?;
        ensure!(
            *at(last, "/card")? == card
                && *at(&signed, "/offers/4/player/card/identity")? == replacement,
            "Expected to sign {identity} and reveal {replacement}"
        );
        let eligible = at(&signed, "/decision/eligible")?
            .as_array()
            .context("The demotion lists no eligible cards")?;
        let demoted = eligible
            .iter()
            .find(|card| card["identity"] == demotion)
            .with_context(|| format!("{demotion} is missing from the eligible demotions"))?;
        let demote = format!("demote-{demotion}-{}", plain(at(demoted, "/instance")?));
        self.choose(trace, Target::Component(&format!("inspect-{demotion}")))?;
        self.choose(trace, Target::Choice(&demote))?;
        self.choose(trace, Target::Choice("pass"))
    }

    /// Python's `play`: inspect `identity` in the hand, then play it.
    fn play(&mut self, trace: &mut Vec<Click>, identity: &str) -> Result<Value> {
        self.choose(trace, Target::Component(&format!("inspect-{identity}")))?;
        self.choose(trace, Target::Choice(&format!("play-{identity}")))
    }
}

fn replay_managers(
    executable: &Path,
    assets: Option<&Path>,
    evidence: &Path,
    save: &Path,
    trace: &mut Vec<Click>,
) -> Result<()> {
    let run = buy_round::Run {
        executable,
        assets,
        evidence: evidence.to_owned(),
    };
    let mut seats = run.open_seats(save, &["sf", "ny"])?;
    let [sf, ny] = seats.as_mut_slice() else {
        unreachable!("two seats were opened");
    };
    let mut sf = Chooser {
        seat: sf,
        name: "sf",
        save,
    };
    let mut ny = Chooser {
        seat: ny,
        name: "ny",
        save,
    };

    ensure!(
        !truthy(at(&ny.seat.observe()?, "/table/controls")?),
        "The waiting manager should only see read-only buy-order information"
    );
    sf.choose(trace, Target::Choice("buy-first-sf"))?;
    sf.choose(trace, Target::Component("inspect-slot-2"))?;
    sf.purchase(trace, "FA-065", "ST-004", "FA-067")?;
    let closed = ny.purchase(trace, "FA-067", "ST-056", "FA-068")?;
    let active: Vec<&Value> = at(&closed, "/rosters")?
        .as_array()
        .context("The reply lists no rosters")?
        .iter()
        .map(|club| at(club, "/active"))
        .collect::<Result<_>>()?;
    ensure!(
        *at(&closed, "/balances")? == json!([0, 0]) && active == [&json!(15), &json!(15)],
        "The Buy Round must end with 15 active players per team and zero balance"
    );
    let clubs = at(&position(save)?, "/clubs")?.clone();
    let before = fs::read(save)?;
    for team in ["sf", "ny"] {
        sf.choose(trace, Target::Component(&format!("open-dugout-{team}")))?;
        sf.choose(trace, Target::Component("close-dugout"))?;
    }
    ensure!(
        fs::read(save)? == before,
        "Opening the public Dugouts changed the save"
    );
    ny.seat.activate(Target::Component("open-dugout-sf"))?;
    ensure!(
        !at(&ny.seat.observe()?, "/table/dugout_inspection")?.is_null(),
        "NY must be able to inspect SF's public Dugout before Game 2"
    );
    ensure!(
        fs::read(save)? == before,
        "The waiting manager's Dugout inspection changed the save"
    );
    let sf_drawn = sf.choose(trace, Target::Choice("start-game-two"))?;
    fs::copy(save, evidence.join("sf-hand-position.json"))?;
    let ny_drawn = at(&ny.seat.observe()?, "/observation")?.clone();
    let standing = json!({"game": 2, "home": "new_york", "wins": [0, 1]});
    ensure!(
        *at(&sf_drawn, "/standing")? == *at(&ny_drawn, "/standing")?
            && *at(&ny_drawn, "/standing")? == standing,
        "NY must host game two with its game-one win"
    );
    for (index, view) in [&sf_drawn, &ny_drawn].into_iter().enumerate() {
        let own = at(view, &format!("/rosters/{index}"))?;
        let other = at(view, &format!("/rosters/{}", 1 - index))?;
        // Python's `lineup[-1:-7:-1]`: the last six Lineup cards, last first.
        let lineup: Vec<Value> = at(&clubs, &format!("/{index}/lineup"))?
            .as_array()
            .context("The club has no Lineup")?
            .iter()
            .rev()
            .take(6)
            .cloned()
            .collect();
        ensure!(
            *at(own, "/hand")? == Value::Array(lineup),
            "Draw changed the Lineup order"
        );
        ensure!(
            other.get("hand").is_none(),
            "The observing manager saw the other hand"
        );
    }

    sf.play(trace, "ST-013")?;
    fs::copy(save, evidence.join("ny-hand-position.json"))?;
    ny.play(trace, "FA-067")?;
    let pending = sf.play(trace, "FA-065")?;
    let observer = at(&ny.seat.observe()?, "/observation")?.clone();
    let cancelled: Vec<&Value> = at(&pending, "/decision/targets")?
        .as_array()
        .context("The Glove decision lists no targets")?
        .iter()
        .map(|target| at(target, "/cancelled"))
        .collect::<Result<_>>()?;
    ensure!(
        cancelled == [&json!("single"), &json!("home_run")],
        "Foxx must be able to cancel either of Maris's hits"
    );
    ensure!(
        at(&observer, "/field")? == at(&pending, "/field")?
            && at(&observer, "/decision")?.is_null(),
        "NY must see the pending field without an action"
    );

    let before = fs::read(save)?;
    for box_number in [1, 2] {
        let preview = sf.choose(
            trace,
            Target::Component(&format!("glove-hit-box-{box_number}")),
        )?;
        ensure!(
            preview == pending && fs::read(save)? == before,
            "A Glove preview committed a change"
        );
    }

    let committed = sf.choose(trace, Target::Choice("commit-glove-target"))?;
    let observed = [sf.seat.observe()?, ny.seat.observe()?];
    let observer = at(&observed[1], "/observation")?;
    let field = at(&committed, "/field")?;
    for reply in &observed {
        // Python's `{item["component"]: item["label"] for item in controls}`.
        let mut faces = HashMap::new();
        for item in at(reply, "/table/controls")?
            .as_array()
            .context("The reply lists no controls")?
        {
            faces.insert(plain(at(item, "/component")?), at(item, "/label")?);
        }
        ensure!(
            faces.get("inspect-glove-batter").copied()
                == Some(&json!("Inspect Mickey Maris, NY In Play"))
                && faces.get("inspect-glove-defender").copied()
                    == Some(&json!("Inspect Frankie Foxx, SF In Play")),
            "Both public faces need the correct team and printed player name"
        );
    }
    ensure!(
        at(&committed, "/decision")?.is_null()
            && at(observer, "/decision")?.is_null()
            && field == at(observer, "/field")?,
        "Both seats must see the same completed field without a pending action"
    );
    let [sf_diamond, ny_diamond] = at(field, "/diamonds")?
        .as_array()
        .context("The field has no diamonds")?
        .as_slice()
    else {
        bail!("The field must have two diamonds");
    };
    let maris = at(&ny_drawn, "/rosters/1/hand/0")?;
    let foxx = at(&sf_drawn, "/rosters/0/hand/0")?;
    ensure!(
        *at(sf_diamond, "/score")? == 0
            && *at(ny_diamond, "/score")? == 0
            && *at(ny_diamond, "/bases")?
                == json!([{"card": maris, "speed": "average"}, null, null]),
        "Cancelling the home run must leave the acquired Maris on first at 0–0"
    );
    let threatened: Vec<(&Value, &Value)> = at(field, "/threatened")?
        .as_array()
        .context("The field lists no threats")?
        .iter()
        .map(|hit| Ok((at(hit, "/hit")?, at(hit, "/target/card")?)))
        .collect::<Result<_>>()?;
    ensure!(
        threatened == [(&json!("double"), foxx)],
        "Foxx's double must be the only pending threat"
    );
    buy_round::quit_all(seats)
}

/// One size's replay through the window: Python's `replay_desktop`.
struct Window<'a> {
    executable: &'a Path,
    assets: Option<&'a Path>,
    evidence: &'a Path,
    save: &'a Path,
    size: (u32, u32),
}

/// An open window and its seat, in the order Python's `windows` dict held them.
type Windows = Vec<(&'static str, Desktop)>;

/// What the replay measured on an earlier frame and reads again on a later one.
#[derive(Default)]
struct Measured {
    offer_faces: Option<Vec<FaceBox>>,
    selected_face: Option<FaceBox>,
    /// The eligible frame and its six replenished offers.
    demotion_market: Option<(RgbImage, Vec<Bounds>)>,
}

fn bounds(face: FaceBox) -> Result<Bounds> {
    Ok((
        u32::try_from(face.left)?,
        u32::try_from(face.top)?,
        u32::try_from(face.right)?,
        u32::try_from(face.bottom)?,
    ))
}

/// The first named part of `checks` that `image` fails, for a wait on several
/// readings that Python joined with `and`.
fn failing(checks: &[(&'static str, bool)]) -> Option<&'static str> {
    checks
        .iter()
        .find(|(_, holds)| !holds)
        .map(|(name, _)| *name)
}

impl Window<'_> {
    fn scale(&self) -> f64 {
        let (width, height) = self.size;
        f64::min(f64::from(width) / 1080.0, f64::from(height) / 720.0)
    }

    fn small(&self) -> bool {
        self.size == SIZES[0]
    }

    /// Python's `open_window`: launch `seat`'s window, the observer's beside the
    /// chooser's at the small size, resize it and record its bounds.
    fn open(&self, seat: &'static str, name: &str) -> Result<Desktop> {
        let (width, height) = self.size;
        let x = if self.small() && seat == "ny" {
            i32::try_from(width)? + 32
        } else {
            0
        };
        let log = self.evidence.join(format!("{name}.log"));
        let desktop = Desktop::launch(
            Launch::new(self.executable, self.save, &log, TITLE)
                .mode(MODE)
                .seat(seat)
                .assets(self.assets)
                .origin((x, 0)),
        )?;
        desktop.resize_to(
            self.size,
            Some((x, 0)),
            &format!("actual {width} × {height} {seat} client"),
        )?;
        fs::write(
            self.evidence.join(format!("{name}-geometry.json")),
            format!(
                "{{\"bounds\": [{x}, 0, {}, {height}]}}\n",
                i64::from(x) + i64::from(width)
            ),
        )?;
        Ok(desktop)
    }

    fn capture(&self, desktop: &Desktop, name: &str, parts: &[Part]) -> Result<RgbImage> {
        desktop.capture_when(self.size, &self.evidence.join(name), parts, None)
    }

    fn capture_until(
        &self,
        desktop: &Desktop,
        name: &str,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        desktop.capture_until(self.size, &self.evidence.join(name), check)
    }

    fn close_all(windows: &mut Windows) -> Result<()> {
        for (_, desktop) in windows.drain(..) {
            desktop.close()?;
        }
        Ok(())
    }

    fn find<'w>(windows: &'w Windows, seat: &str) -> Option<&'w Desktop> {
        windows
            .iter()
            .find(|(name, _)| *name == seat)
            .map(|(_, desktop)| desktop)
    }

    fn replay(&self, trace: &[Click]) -> Result<()> {
        let size = self.size;
        let scale = self.scale();
        let (stadium_scale, park, hand_faces) = stadium::geometry(size);
        let mut measured = Measured::default();
        let mut windows: Windows = vec![("sf", self.open("sf", "sf-desktop")?)];
        if self.small() {
            windows.push(("ny", self.open("ny", "ny-desktop")?));
            let ny = &windows[1].1;
            ny.raise()?;
            let order = self.capture(ny, "ny-revenue.png", OBSERVER_READY)?;
            let before = digest(self.save)?;
            pause(PACE)?;
            ny.click(point(size, 0.32, 0.27), 1)?;
            let passive = self.capture(ny, "ny-revenue-offer.png", OBSERVER_READY)?;
            ensure!(
                order == passive,
                "Clicking an offer changed the read-only order page"
            );
            ensure!(
                digest(self.save)? == before,
                "Clicking an offer on the order page changed the save"
            );
        }
        let mut live_glove: Option<RgbImage> = None;
        for (step, entry) in trace.iter().enumerate() {
            let step = step + 1;
            if Self::find(&windows, entry.seat).is_none() {
                Self::close_all(&mut windows)?;
                let name = format!("{step:02}-{}-desktop", entry.seat);
                windows.push((entry.seat, self.open(entry.seat, &name)?));
            }
            let desktop = Self::find(&windows, entry.seat).context("the seat's window")?;
            desktop.raise()?;
            let named = |name: &str| format!("{step:02}-{name}.png");
            let before = digest(self.save)?;
            let target = self.aim(
                entry,
                desktop,
                &named,
                &mut measured,
                (stadium_scale, park, &hand_faces),
            )?;
            if entry.name == "start-game-two" && self.small() {
                let observer = Self::find(&windows, "ny").context("the observer's window")?;
                self.capture(observer, "ny-dugout-matchup.png", MATCHUP_SHOWN)?;
                pause(PACE)?;
                observer.click(point(size, 0.19, 0.72), 1)?;
                self.capture(observer, "ny-dugout-before-start.png", DUGOUTS)?;
                ensure!(
                    digest(self.save)? == before,
                    "Reading SF's Dugout changed the save"
                );
                desktop.raise()?;
            }
            pause(PACE)?;
            if entry.name.starts_with("glove-hit-box-") || entry.name == "commit-glove-target" {
                desktop.click(target, 1)?;
            } else {
                desktop.press(target)?;
            }
            let label = format!("{} / {}", entry.seat.to_uppercase(), entry.label);
            if entry.kind == "choice" {
                wait_for(&label, TIMEOUT, || {
                    Ok((digest(self.save)? != before).then_some(()))
                })?;
            }
            ensure!(
                digest(self.save)? == entry.save_digest,
                "{label} ({}) diverged from the manager replay",
                entry.name
            );

            if let Some(team) = entry.name.strip_prefix("open-") {
                self.capture(desktop, &named(&format!("opened-{team}")), DUGOUTS)?;
            }
            if let Some(slot) = entry.name.strip_prefix("inspect-slot-") {
                let face = measured.selected_face.context("the selected offer")?;
                self.capture_until(
                    desktop,
                    &named(&format!("{}-offer-{slot}", entry.seat)),
                    |image| {
                        annotation(image, face, scale, PAPER, false)
                            .is_none()
                            .then_some("help")
                    },
                )?;
            }
            if entry.name.starts_with("sign-") {
                measured.offer_faces = None;
            }
            if entry.seat == "sf" && entry.name.starts_with("sign-") {
                self.capture(desktop, &named("foxx-refill"), PENDING_DEMOTION)?;
                let index = windows
                    .iter()
                    .position(|(seat, _)| *seat == "sf")
                    .context("the sf window")?;
                let (_, closing) = windows.remove(index);
                closing.close()?;
                windows.insert(index, ("sf", self.open("sf", "sf-desktop-resumed")?));
                self.capture(
                    &windows[index].1,
                    "sf-resumed-pending-demotion.png",
                    PENDING_DEMOTION,
                )?;
                ensure!(
                    digest(self.save)? == entry.save_digest,
                    "Restart changed the pending demotion"
                );
                // The steps below follow other controls, and `desktop` has closed.
                continue;
            }
            if entry.name == "play-FA-065" {
                live_glove = Some(self.capture(desktop, &named("glove-pending"), SELECTION[0])?);
            }
            if let Some(number) = entry.name.strip_prefix("glove-hit-box-") {
                let number: usize = number.parse()?;
                self.capture(
                    desktop,
                    &named(&format!("glove-preview-{number}-pressed")),
                    SELECTION[number],
                )?;
                desktop.move_pointer((5, 4))?;
                let preview = self.capture(
                    desktop,
                    &named(&format!("glove-preview-{number}")),
                    SELECTION[number],
                )?;
                let live = live_glove.as_ref().context("the live Glove frame")?;
                ensure!(
                    same_within(live, &preview, park),
                    "Previewing a Glove outcome changed the live stadium"
                );
            }
        }

        let last = trace.last().context("The manager replay pressed nothing")?;
        for seat in ["sf", "ny"] {
            if Self::find(&windows, seat).is_none() {
                Self::close_all(&mut windows)?;
                windows.push((seat, self.open(seat, &format!("{seat}-desktop-committed"))?));
            }
            let desktop = Self::find(&windows, seat).context("the seat's window")?;
            desktop.raise()?;
            let resolved = self.capture(desktop, &format!("{seat}-committed.png"), COMMITTED)?;
            check_park(&resolved, park)?;
            ensure!(
                digest(self.save)? == last.save_digest,
                "The resolved public view changed the save"
            );
        }
        Self::close_all(&mut windows)
    }

    /// Python's `aim`: wait for the frame that shows `entry`'s control and return the
    /// point to press, measuring faces on the way.
    fn aim(
        &self,
        entry: &Click,
        desktop: &Desktop,
        named: &dyn Fn(&str) -> String,
        measured: &mut Measured,
        (stadium_scale, park, hand_faces): (f64, Bounds, &[FaceBox; 6]),
    ) -> Result<(i64, i64)> {
        let (size, scale, name, seat) = (self.size, self.scale(), entry.name.as_str(), entry.seat);
        if name == "buy-first-sf" {
            let control = point(size, 0.76, 0.80);
            self.capture(desktop, &named("purchase-order"), CHOOSER_READY)?;
            return Ok(control);
        }
        if let Some(slot) = name.strip_prefix("inspect-slot-") {
            let slot: usize = slot.parse()?;
            if measured.offer_faces.is_none() {
                let market = self.capture(
                    desktop,
                    &named(&format!("{seat}-market")),
                    crate::market::CARD_BOXES,
                )?;
                measured.offer_faces = card_boxes(&market);
            }
            let faces = measured.offer_faces.as_ref().context("the offers")?;
            let face = *faces.get(slot - 1).context("No such offer")?;
            measured.selected_face = Some(face);
            return Ok(face.center());
        }
        if name.starts_with("sign-") {
            let face = measured.selected_face.context("the selected offer")?;
            let sign = |image: &RgbImage| annotation(image, face, scale, GOLD, true);
            let render =
                self.capture_until(desktop, &named(&format!("{seat}-signing")), |image| {
                    sign(image).is_none().then_some("sign")
                })?;
            return sign(&render).context("the Sign action");
        }
        if name == "pass" {
            let render = self.capture(
                desktop,
                &named(&format!("{seat}-ready-to-finish")),
                FINISH_BUTTONS,
            )?;
            return finish_buttons(&render, scale)
                .first()
                .copied()
                .context("the Finish buying button");
        }
        if let Some(team) = name.strip_prefix("open-dugout-") {
            self.capture(desktop, &named("dugout-matchup"), MATCHUP_SHOWN)?;
            return Ok(point(size, if team == "sf" { 0.19 } else { 0.81 }, 0.72));
        }
        if name == "close-dugout" {
            self.capture(desktop, &named("public-dugout"), DUGOUTS)?;
            return Ok(point(size, 0.50, 0.87));
        }
        if name == "start-game-two" {
            self.capture(desktop, &named("start-game-two"), MATCHUP_SHOWN)?;
            return Ok(point(size, 0.50, 0.68));
        }
        if let Some(number) = name.strip_prefix("glove-hit-box-") {
            let number: u8 = number.parse()?;
            // Neither box before the first preview, the first before the second.
            let before = if number == 1 { 0 } else { 1 };
            self.capture(
                desktop,
                &named(&format!("before-preview-{number}")),
                SELECTION[before],
            )?;
            return Ok(choice_point(size, number, false));
        }
        if name == "commit-glove-target" {
            self.capture(desktop, &named("before-use-glove"), SELECTION[2])?;
            return Ok(choice_point(size, 2, true));
        }

        let current = position(self.save)?;
        let club = at(&current, if seat == "sf" { "/clubs/0" } else { "/clubs/1" })?;
        let identity = name.split_once('-').map_or("", |(_, rest)| rest);
        let index_of = |cards: &Value| -> Result<usize> {
            cards
                .as_array()
                .context("The club lists no cards")?
                .iter()
                .position(|card| card["identity"] == identity)
                .with_context(|| format!("{identity} is not in the club's cards"))
        };
        if *at(&current, "/phase")? == "Demotion" {
            if entry.kind == "component" {
                let index = index_of(at(club, "/in_play")?)?;
                let opened = self.capture(
                    desktop,
                    &named(&format!("{seat}-eligible")),
                    PENDING_DEMOTION,
                )?;
                let offers = secondary_offer_faces(&opened)
                    .context("the replenished offers")?
                    .into_iter()
                    .map(bounds)
                    .collect::<Result<_>>()?;
                let face = *card_boxes(&opened)
                    .context("the demotion faces")?
                    .get(index)
                    .context("No such demotion face")?;
                measured.selected_face = Some(face);
                measured.demotion_market = Some((opened, offers));
                return Ok(face.center());
            }
            let face = measured.selected_face.context("the selected demotion")?;
            let action = |image: &RgbImage| demotion_action(image, face, scale, GOLD);
            let prepared = self.capture_until(
                desktop,
                &named(&format!("{seat}-send-to-minors")),
                |image| action(image).is_none().then_some("send to minors"),
            )?;
            let (opened, offers) = measured
                .demotion_market
                .as_ref()
                .context("the eligible frame")?;
            ensure!(
                offers
                    .iter()
                    .all(|&bounds| same_within(opened, &prepared, bounds)),
                "Demotion help must leave all six replenished offers completely visible"
            );
            return action(&prepared).context("the Send to Minors action");
        }

        ensure!(
            name.starts_with("inspect-") || name.starts_with("play-"),
            "No physical route to {name}"
        );
        let hand = at(club, "/hand")?;
        let held = hand.as_array().context("The club has no hand")?.len();
        let face = *hand_faces
            .get(index_of(hand)?)
            .context("The card is beyond the six hand faces")?;
        if entry.kind == "component" {
            let shown = &hand_faces[..held.min(6)];
            let render = self.capture_until(desktop, &named(&format!("{seat}-hand")), |image| {
                failing(&[
                    ("lower board", field_frame_ready(image)),
                    ("hand faces", faces_visible(image, shown, stadium_scale)),
                ])
            })?;
            check_park(&render, park)?;
            return Ok(face.center());
        }
        let render = self.capture_until(desktop, &named(&format!("{seat}-play")), |image| {
            action_span(image, face, stadium_scale)
                .is_none()
                .then_some("play action")
        })?;
        let (start, end) = action_span(&render, face, stadium_scale).context("the play action")?;
        Ok((face.center().0, (start + end) / 2))
    }
}
