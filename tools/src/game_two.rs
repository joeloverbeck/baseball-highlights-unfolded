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
    buy_round::{self, FIXTURE, MODE, Run, SIZES, TITLE, Team, position},
    checks::{Bounds, GOLD, Part, pixel, point, same_within, scale},
    desktop::{self, Desktop},
    glove::{HitBox, no_choices, pawn_at, selection_shown},
    market::{FaceBox, PAPER, annotation, card_boxes},
    order::{CHOOSER_READY, OBSERVER_READY},
    seat::{ManagerSeat, Target, truthy},
    signing::{
        FINISH_BUTTONS, PENDING_DEMOTION, demotion_action, finish_buttons, secondary_offer_faces,
    },
    source::{Executable, evidence_directory},
    stadium::{self, BOARD, action_span, check_park, faces_visible},
    start_game::{CLUB_PANEL, DUGOUT_FACES},
    wait::{TIMEOUT, wait_for},
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use unfolded_dev_tools::digest;

const LAUNCHER: &str = "scripts/native-buy-round --game-two";

/// Python's closure `field_frame_ready`: the board shows just below the park, so the
/// lower part of a cold reopen's resized client is painted.
pub fn field_frame_ready(image: &RgbImage) -> bool {
    let (left, _, right, bottom) = stadium::geometry(image.dimensions()).park;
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
    pub seat: Team,
    /// The control, by its component or its choice: Python's `kind` and `name`.
    pub target: Target<String>,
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
                text("seat", click.seat.name()),
                text("kind", click.target.member()),
                text("name", click.target.name()),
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
fn required<'a>(value: &'a Value, pointer: &str) -> Result<&'a Value> {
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
            run: Run {
                executable,
                assets,
                evidence: directory,
            },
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
    team: Team,
    save: &'a Path,
}

impl Chooser<'_> {
    fn choose(&mut self, trace: &mut Vec<Click>, target: Target<&str>) -> Result<Value> {
        let (control, observation) = self.seat.activate_control(target)?;
        let position = required(&control, "/position")?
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
            seat: self.team,
            target: target.owned(),
            label: required(&control, "/label")?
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
        let card = required(&market, "/offers/4/player/card")?.clone();
        ensure!(
            *required(&card, "/identity")? == identity,
            "Expected {identity} in slot five"
        );
        let sign = format!("sign-5-{}", plain(required(&card, "/instance")?));
        let signed = self.choose(trace, Target::Choice(&sign))?;
        let last = required(&signed, "/events")?
            .as_array()
            .and_then(|events| events.last())
            .context("The signing reported no event")?;
        ensure!(
            *required(last, "/card")? == card
                && *required(&signed, "/offers/4/player/card/identity")? == replacement,
            "Expected to sign {identity} and reveal {replacement}"
        );
        let eligible = required(&signed, "/decision/eligible")?
            .as_array()
            .context("The demotion lists no eligible cards")?;
        let demoted = eligible
            .iter()
            .find(|card| card["identity"] == demotion)
            .with_context(|| format!("{demotion} is missing from the eligible demotions"))?;
        let demote = format!(
            "demote-{demotion}-{}",
            plain(required(demoted, "/instance")?)
        );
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
    let run = Run {
        executable,
        assets,
        evidence: evidence.to_owned(),
    };
    let mut seats = run.open_seats(save, &[Team::Sf.name(), Team::Ny.name()])?;
    let [sf, ny] = seats.as_mut_slice() else {
        unreachable!("two seats were opened");
    };
    let mut sf = Chooser {
        seat: sf,
        team: Team::Sf,
        save,
    };
    let mut ny = Chooser {
        seat: ny,
        team: Team::Ny,
        save,
    };

    ensure!(
        !truthy(required(&ny.seat.observe()?, "/table/controls")?),
        "The waiting manager should only see read-only buy-order information"
    );
    sf.choose(trace, Target::Choice("buy-first-sf"))?;
    sf.choose(trace, Target::Component("inspect-slot-2"))?;
    sf.purchase(trace, "FA-065", "ST-004", "FA-067")?;
    let closed = ny.purchase(trace, "FA-067", "ST-056", "FA-068")?;
    let active: Vec<&Value> = required(&closed, "/rosters")?
        .as_array()
        .context("The reply lists no rosters")?
        .iter()
        .map(|club| required(club, "/active"))
        .collect::<Result<_>>()?;
    ensure!(
        *required(&closed, "/balances")? == json!([0, 0]) && active == [&json!(15), &json!(15)],
        "The Buy Round must end with 15 active players per team and zero balance"
    );
    let clubs = required(&position(save)?, "/clubs")?.clone();
    let before = fs::read(save)?;
    for team in [Team::Sf, Team::Ny] {
        let open = format!("open-dugout-{}", team.name());
        sf.choose(trace, Target::Component(&open))?;
        sf.choose(trace, Target::Component("close-dugout"))?;
    }
    ensure!(
        fs::read(save)? == before,
        "Opening the public Dugouts changed the save"
    );
    ny.seat.activate(Target::Component("open-dugout-sf"))?;
    ensure!(
        !required(&ny.seat.observe()?, "/table/dugout_inspection")?.is_null(),
        "NY must be able to inspect SF's public Dugout before Game 2"
    );
    ensure!(
        fs::read(save)? == before,
        "The waiting manager's Dugout inspection changed the save"
    );
    let sf_drawn = sf.choose(trace, Target::Choice("start-game-two"))?;
    fs::copy(save, evidence.join("sf-hand-position.json"))?;
    let ny_drawn = required(&ny.seat.observe()?, "/observation")?.clone();
    let standing = json!({"game": 2, "home": "new_york", "wins": [0, 1]});
    ensure!(
        *required(&sf_drawn, "/standing")? == *required(&ny_drawn, "/standing")?
            && *required(&ny_drawn, "/standing")? == standing,
        "NY must host game two with its game-one win"
    );
    for (index, view) in [&sf_drawn, &ny_drawn].into_iter().enumerate() {
        let own = required(view, &format!("/rosters/{index}"))?;
        let other = required(view, &format!("/rosters/{}", 1 - index))?;
        // Python's `lineup[-1:-7:-1]`: the last six Lineup cards, last first.
        let lineup: Vec<Value> = required(&clubs, &format!("/{index}/lineup"))?
            .as_array()
            .context("The club has no Lineup")?
            .iter()
            .rev()
            .take(6)
            .cloned()
            .collect();
        ensure!(
            *required(own, "/hand")? == Value::Array(lineup),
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
    let observer = required(&ny.seat.observe()?, "/observation")?.clone();
    let cancelled: Vec<&Value> = required(&pending, "/decision/targets")?
        .as_array()
        .context("The Glove decision lists no targets")?
        .iter()
        .map(|target| required(target, "/cancelled"))
        .collect::<Result<_>>()?;
    ensure!(
        cancelled == [&json!("single"), &json!("home_run")],
        "Foxx must be able to cancel either of Maris's hits"
    );
    ensure!(
        required(&observer, "/field")? == required(&pending, "/field")?
            && required(&observer, "/decision")?.is_null(),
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
    let observer = required(&observed[1], "/observation")?;
    let field = required(&committed, "/field")?;
    for reply in &observed {
        // Python's `{item["component"]: item["label"] for item in controls}`.
        let mut faces = HashMap::new();
        for item in required(reply, "/table/controls")?
            .as_array()
            .context("The reply lists no controls")?
        {
            faces.insert(
                plain(required(item, "/component")?),
                required(item, "/label")?,
            );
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
        required(&committed, "/decision")?.is_null()
            && required(observer, "/decision")?.is_null()
            && field == required(observer, "/field")?,
        "Both seats must see the same completed field without a pending action"
    );
    let [sf_diamond, ny_diamond] = required(field, "/diamonds")?
        .as_array()
        .context("The field has no diamonds")?
        .as_slice()
    else {
        bail!("The field must have two diamonds");
    };
    let maris = required(&ny_drawn, "/rosters/1/hand/0")?;
    let foxx = required(&sf_drawn, "/rosters/0/hand/0")?;
    ensure!(
        *required(sf_diamond, "/score")? == 0
            && *required(ny_diamond, "/score")? == 0
            && *required(ny_diamond, "/bases")?
                == json!([{"card": maris, "speed": "average"}, null, null]),
        "Cancelling the home run must leave the acquired Maris on first at 0–0"
    );
    let threatened: Vec<(&Value, &Value)> = required(field, "/threatened")?
        .as_array()
        .context("The field lists no threats")?
        .iter()
        .map(|hit| Ok((required(hit, "/hit")?, required(hit, "/target/card")?)))
        .collect::<Result<_>>()?;
    ensure!(
        threatened == [(&json!("double"), foxx)],
        "Foxx's double must be the only pending threat"
    );
    buy_round::quit_all(seats)
}

/// What a recorded control is, read once from its name: the names and prefixes that
/// Python's `aim` and `replay_desktop` each tested, in `aim`'s order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control<'a> {
    /// `buy-first-sf`.
    BuyFirst,
    /// `inspect-slot-N`: offer N, counted from 1.
    InspectSlot(usize),
    /// `sign-…`.
    Sign,
    /// `pass`.
    Pass,
    /// `open-dugout-TEAM`.
    OpenDugout(&'a str),
    /// `close-dugout`.
    CloseDugout,
    /// `start-game-two`.
    StartGameTwo,
    /// `glove-hit-box-N`.
    GlovePreview(HitBox),
    /// `commit-glove-target`.
    CommitGlove,
    /// Any other name: a card on the table, by the identity after its first `-`.
    Card(&'a str),
}

impl<'a> Control<'a> {
    pub fn of(name: &'a str) -> Result<Self> {
        let unknown = || format!("No physical route to {name}");
        Ok(match name {
            "buy-first-sf" => Self::BuyFirst,
            "pass" => Self::Pass,
            "close-dugout" => Self::CloseDugout,
            "start-game-two" => Self::StartGameTwo,
            "commit-glove-target" => Self::CommitGlove,
            _ => {
                if let Some(slot) = name.strip_prefix("inspect-slot-") {
                    Self::InspectSlot(slot.parse().with_context(unknown)?)
                } else if name.starts_with("sign-") {
                    Self::Sign
                } else if let Some(team) = name.strip_prefix("open-dugout-") {
                    Self::OpenDugout(team)
                } else if name.starts_with("glove-hit-box-") {
                    let found = HitBox::BOTH.into_iter().find(|hit| hit.component() == name);
                    Self::GlovePreview(found.with_context(unknown)?)
                } else {
                    let (_, identity) = name.split_once('-').with_context(unknown)?;
                    Self::Card(identity)
                }
            }
        })
    }
}

/// One size's replay through the window: Python's `replay_desktop`, its evidence in
/// the run's directory for that size.
struct Window<'a> {
    run: Run<'a>,
    save: &'a Path,
    size: (u32, u32),
}

/// An open window and its seat, in the order Python's `windows` dict held them.
type Windows = Vec<(Team, Desktop)>;

/// What the replay measured on an earlier frame and reads again on a later one.
#[derive(Default)]
struct Measured {
    offer_faces: Option<Vec<FaceBox>>,
    selected_face: Option<FaceBox>,
    /// The eligible frame and its six replenished offers.
    demotion_market: Option<(RgbImage, Vec<Bounds>)>,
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
    fn small(&self) -> bool {
        self.size == SIZES[0]
    }

    /// Python's `open_window`: launch `seat`'s window, the observer's beside the
    /// chooser's at the small size, resize it and record its bounds.
    fn open(&self, team: Team, name: &str) -> Result<Desktop> {
        let (width, height) = self.size;
        let x = if self.small() && team == Team::Ny {
            i32::try_from(width)? + 32
        } else {
            0
        };
        let evidence = &self.run.evidence;
        let log = evidence.join(format!("{name}.log"));
        let desktop = self
            .run
            .launch_at(MODE, TITLE, self.save, &log, team.name(), (x, 0))?;
        desktop.resize_to(
            self.size,
            Some((x, 0)),
            &format!("actual {width} × {height} {} client", team.name()),
        )?;
        fs::write(
            evidence.join(format!("{name}-geometry.json")),
            format!(
                "{{\"bounds\": [{x}, 0, {}, {height}]}}\n",
                i64::from(x) + i64::from(width)
            ),
        )?;
        Ok(desktop)
    }

    fn capture(&self, desktop: &Desktop, name: &str, parts: &[Part]) -> Result<RgbImage> {
        desktop.capture_when(self.size, &self.run.evidence.join(name), parts, None)
    }

    fn capture_until(
        &self,
        desktop: &Desktop,
        name: &str,
        check: impl FnMut(&RgbImage) -> Option<&'static str>,
    ) -> Result<RgbImage> {
        desktop.capture_until(self.size, &self.run.evidence.join(name), check)
    }

    fn close_all(windows: &mut Windows) -> Result<()> {
        for (_, desktop) in windows.drain(..) {
            desktop.close()?;
        }
        Ok(())
    }

    fn find(windows: &Windows, team: Team) -> Option<&Desktop> {
        windows
            .iter()
            .find(|(open, _)| *open == team)
            .map(|(_, desktop)| desktop)
    }

    fn replay(&self, trace: &[Click]) -> Result<()> {
        let size = self.size;
        let stadium = stadium::geometry(size);
        let mut measured = Measured::default();
        let mut windows: Windows = vec![(Team::Sf, self.open(Team::Sf, "sf-desktop")?)];
        if self.small() {
            windows.push((Team::Ny, self.open(Team::Ny, "ny-desktop")?));
            let ny = &windows[1].1;
            ny.raise()?;
            let order = self.capture(ny, "ny-revenue.png", OBSERVER_READY)?;
            let before = digest(self.save)?;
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
            let control = Control::of(entry.target.name())?;
            if Self::find(&windows, entry.seat).is_none() {
                Self::close_all(&mut windows)?;
                let name = format!("{step:02}-{}-desktop", entry.seat.name());
                windows.push((entry.seat, self.open(entry.seat, &name)?));
            }
            let desktop = Self::find(&windows, entry.seat).context("the seat's window")?;
            desktop.raise()?;
            let named = |name: &str| format!("{step:02}-{name}.png");
            let before = digest(self.save)?;
            let target = self.aim(entry, control, desktop, &named, &mut measured, &stadium)?;
            if control == Control::StartGameTwo && self.small() {
                let observer = Self::find(&windows, Team::Ny).context("the observer's window")?;
                self.capture(observer, "ny-dugout-matchup.png", CLUB_PANEL)?;
                observer.click(point(size, 0.19, 0.72), 1)?;
                self.capture(observer, "ny-dugout-before-start.png", DUGOUT_FACES)?;
                ensure!(
                    digest(self.save)? == before,
                    "Reading SF's Dugout changed the save"
                );
                desktop.raise()?;
            }
            if matches!(control, Control::GlovePreview(_) | Control::CommitGlove) {
                desktop.click(target, 1)?;
            } else {
                desktop.press_directly(target)?;
            }
            let label = format!("{} / {}", entry.seat.name().to_uppercase(), entry.label);
            if let Target::Choice(_) = entry.target {
                wait_for(&label, TIMEOUT, || {
                    Ok((digest(self.save)? != before).then_some(()))
                })?;
            }
            ensure!(
                digest(self.save)? == entry.save_digest,
                "{label} ({}) diverged from the manager replay",
                entry.target.name()
            );

            match control {
                Control::OpenDugout(team) => {
                    let name = named(&format!("opened-dugout-{team}"));
                    self.capture(desktop, &name, DUGOUT_FACES)?;
                }
                Control::InspectSlot(slot) => {
                    let face = measured.selected_face.context("the selected offer")?;
                    let name = named(&format!("{}-offer-{slot}", entry.seat.name()));
                    self.capture_until(desktop, &name, |image| {
                        annotation(image, face, scale(size), PAPER, false)
                            .is_none()
                            .then_some("help")
                    })?;
                }
                Control::Sign => {
                    measured.offer_faces = None;
                    if entry.seat == Team::Sf {
                        self.capture(desktop, &named("foxx-refill"), PENDING_DEMOTION)?;
                        let index = windows
                            .iter()
                            .position(|(team, _)| *team == Team::Sf)
                            .context("the sf window")?;
                        let (_, closing) = windows.remove(index);
                        closing.close()?;
                        let resumed = self.open(Team::Sf, "sf-desktop-resumed")?;
                        windows.insert(index, (Team::Sf, resumed));
                        self.capture(
                            &windows[index].1,
                            "sf-resumed-pending-demotion.png",
                            PENDING_DEMOTION,
                        )?;
                        ensure!(
                            digest(self.save)? == entry.save_digest,
                            "Restart changed the pending demotion"
                        );
                    }
                }
                Control::GlovePreview(hit) => {
                    let selected = selection_shown(Some(hit));
                    let number = hit.number();
                    let name = named(&format!("glove-preview-{number}-pressed"));
                    self.capture(desktop, &name, selected)?;
                    desktop.move_pointer((5, 4))?;
                    let name = named(&format!("glove-preview-{number}"));
                    let preview = self.capture(desktop, &name, selected)?;
                    let live = live_glove.as_ref().context("the live Glove frame")?;
                    ensure!(
                        same_within(live, &preview, stadium.park),
                        "Previewing a Glove outcome changed the live stadium"
                    );
                }
                _ if entry.target.name() == "play-FA-065" => {
                    let pending = named("glove-pending");
                    live_glove = Some(self.capture(desktop, &pending, selection_shown(None))?);
                }
                _ => {}
            }
        }

        let last = trace.last().context("The manager replay pressed nothing")?;
        for team in [Team::Sf, Team::Ny] {
            let seat = team.name();
            if Self::find(&windows, team).is_none() {
                Self::close_all(&mut windows)?;
                windows.push((team, self.open(team, &format!("{seat}-desktop-committed"))?));
            }
            let desktop = Self::find(&windows, team).context("the seat's window")?;
            desktop.raise()?;
            let resolved = self.capture(desktop, &format!("{seat}-committed.png"), COMMITTED)?;
            check_park(&resolved, stadium.park)?;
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
        control: Control<'_>,
        desktop: &Desktop,
        named: &dyn Fn(&str) -> String,
        measured: &mut Measured,
        stadium: &stadium::Geometry,
    ) -> Result<(i64, i64)> {
        let (size, seat) = (self.size, entry.seat.name());
        let scale = scale(size);
        let identity = match control {
            Control::BuyFirst => {
                let control = point(size, 0.76, 0.80);
                self.capture(desktop, &named("purchase-order"), CHOOSER_READY)?;
                return Ok(control);
            }
            Control::InspectSlot(slot) => {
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
            Control::Sign => {
                let face = measured.selected_face.context("the selected offer")?;
                let sign = |image: &RgbImage| annotation(image, face, scale, GOLD, true);
                let render =
                    self.capture_until(desktop, &named(&format!("{seat}-signing")), |image| {
                        sign(image).is_none().then_some("sign")
                    })?;
                return sign(&render).context("the Sign action");
            }
            Control::Pass => {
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
            Control::OpenDugout(team) => {
                self.capture(desktop, &named("dugout-matchup"), CLUB_PANEL)?;
                return Ok(point(size, if team == "sf" { 0.19 } else { 0.81 }, 0.72));
            }
            Control::CloseDugout => {
                self.capture(desktop, &named("public-dugout"), DUGOUT_FACES)?;
                return Ok(point(size, 0.50, 0.87));
            }
            Control::StartGameTwo => {
                self.capture(desktop, &named("start-game-two"), CLUB_PANEL)?;
                return Ok(point(size, 0.50, 0.68));
            }
            Control::GlovePreview(hit) => {
                // Neither box before the first preview, the first before the second.
                let [first, second] = HitBox::BOTH;
                let before = (hit == second).then_some(first);
                let name = named(&format!("before-preview-{}", hit.number()));
                self.capture(desktop, &name, selection_shown(before))?;
                return Ok(hit.point(size, false));
            }
            Control::CommitGlove => {
                let second = HitBox::BOTH[1];
                let shown = selection_shown(Some(second));
                self.capture(desktop, &named("before-use-glove"), shown)?;
                return Ok(second.point(size, true));
            }
            Control::Card(identity) => identity,
        };

        let current = position(self.save)?;
        let club = required(&current, &format!("/clubs/{}", entry.seat.index()))?;
        let index_of = |cards: &Value| -> Result<usize> {
            cards
                .as_array()
                .context("The club lists no cards")?
                .iter()
                .position(|card| card["identity"] == identity)
                .with_context(|| format!("{identity} is not in the club's cards"))
        };
        let name = entry.target.name();
        if *required(&current, "/phase")? == "Demotion" {
            if let Target::Component(_) = entry.target {
                let index = index_of(required(club, "/in_play")?)?;
                let opened = self.capture(
                    desktop,
                    &named(&format!("{seat}-eligible")),
                    PENDING_DEMOTION,
                )?;
                let offers = secondary_offer_faces(&opened)
                    .context("the replenished offers")?
                    .into_iter()
                    .map(FaceBox::bounds)
                    .collect();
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
        let hand = required(club, "/hand")?;
        let held = hand.as_array().context("The club has no hand")?.len();
        let face = *stadium
            .hand_faces
            .get(index_of(hand)?)
            .context("The card is beyond the six hand faces")?;
        if let Target::Component(_) = entry.target {
            let shown = &stadium.hand_faces[..held.min(6)];
            let render = self.capture_until(desktop, &named(&format!("{seat}-hand")), |image| {
                failing(&[
                    ("lower board", field_frame_ready(image)),
                    ("hand faces", faces_visible(image, shown, stadium.scale)),
                ])
            })?;
            check_park(&render, stadium.park)?;
            return Ok(face.center());
        }
        let render = self.capture_until(desktop, &named(&format!("{seat}-play")), |image| {
            action_span(image, face, stadium.scale)
                .is_none()
                .then_some("play action")
        })?;
        let (start, end) = action_span(&render, face, stadium.scale).context("the play action")?;
        Ok((face.center().0, (start + end) / 2))
    }
}
