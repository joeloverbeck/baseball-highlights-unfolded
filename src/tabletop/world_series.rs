//! The World Series result: the series' final position, the same for both seats apart
//! from the viewer label.
//!
//! Opening it and going back to the final play are views for one seat, never series
//! decisions. The page reads only the series results and standing.
use super::{
    Prints,
    between_games::{self, BACKGROUND},
    card_focus::{Part, Region, Source, Target},
    controls::{self, CREAM, FIELD_LABEL, GOLD, INK, Input, Selection, StageMetrics},
    field::club_name,
    ticket,
};
use baseball_highlights_unfolded::{GameResult, Observation, REQUIRED_WINS, Seat};
use bevy::{picking::prelude::Pickable, prelude::*};
use unfolded_tabletop::seat::Name as SeatName;

/// The selected design's frame: 1080 x 720 less the 38 px Press Box strip.
const FRAME: Vec2 = Vec2::new(1080., 682.);
/// The ticket is 1.85 times its design at (44, 136) in the frame.
const TICKET_SCALE: f32 = 1.85;
const TICKET_AT: Vec2 = Vec2::new(44., 136.);

const TALLY: Color = Color::srgb_u8(32, 56, 62);
const EMPTY_PIP: Color = Color::srgb_u8(94, 122, 116);
const LEAVE: Color = Color::srgb_u8(255, 194, 122);

/// The result page's board.
#[derive(Component, Clone)]
pub(super) struct Page;

/// A club's series-win tally; outlined for the World Series winner.
#[derive(Component, Clone)]
#[cfg_attr(not(test), allow(dead_code))] // Read by the headless result tests.
pub(super) struct Tally(pub(super) Seat);

/// One required win in a club's tally: filled once the club has won it.
#[derive(Component, Clone)]
#[cfg_attr(not(test), allow(dead_code))] // Read by the headless result tests.
pub(super) struct Pip {
    pub(super) seat: Seat,
    pub(super) won: bool,
}

/// The finished series: its winner, the winner's and loser's wins, and the deciding game.
struct Outcome {
    winner: Seat,
    wins: u8,
    losses: u8,
    deciding: GameResult,
}

impl Outcome {
    fn of(view: &Observation) -> Option<Self> {
        let winner = view.series_winner.filter(|_| view.series_over)?;
        let wins = view.standing?.wins;
        let deciding = *view.results.last()?;
        Some(Self {
            winner,
            wins: wins[side(winner)],
            losses: wins[side(winner.opponent())],
            deciding,
        })
    }
}

fn side(seat: Seat) -> usize {
    match seat {
        Seat::SanFrancisco => 0,
        Seat::NewYork => 1,
    }
}

/// The deciding game's Scorebook headline, as "New York wins the World Series, 6-4.";
/// None for any other game.
pub(super) fn desk_headline(view: &Observation) -> Option<String> {
    let outcome = Outcome::of(view)?;
    Some(format!(
        "{} wins the World Series, {}-{}.",
        club_name(outcome.winner),
        outcome.wins,
        outcome.losses
    ))
}

/// The series score and the deciding game, its Home club and score.
fn subline(outcome: &Outcome) -> String {
    let game = outcome.deciding;
    let winner = game.runs[side(game.winner)];
    let loser = game.runs[side(game.winner.opponent())];
    format!(
        "{} games to {} | decided in Game {} at {}, {winner}-{loser}",
        outcome.wins,
        outcome.losses,
        game.game,
        club_name(game.home),
    )
}

/// A club's pips and numerals.
fn club_color(seat: Seat) -> (Color, Color) {
    match seat {
        Seat::SanFrancisco => (Color::srgb_u8(227, 168, 87), Color::srgb_u8(227, 168, 87)),
        Seat::NewYork => (Color::srgb_u8(111, 169, 190), Color::srgb_u8(143, 195, 212)),
    }
}

/// Frame units to the parent's pixels.
#[derive(Clone, Copy)]
struct Frame {
    origin: Vec2,
    scale: f32,
}

impl Frame {
    /// The design frame at the Press Box `ui_scale`, shrunk only to fit a narrower stage
    /// (the docked Press Box), and centred.
    fn on(stage: Vec2, ui_scale: f32) -> Self {
        let scale = ui_scale.min(stage.x / FRAME.x).min(stage.y / FRAME.y);
        Self {
            origin: ((stage - FRAME * scale) / 2.).max(Vec2::ZERO),
            scale,
        }
    }

    fn rect(self, x: f32, y: f32, width: f32, height: f32) -> Rect {
        let min = self.origin + Vec2::new(x, y) * self.scale;
        Rect::from_corners(min, min + Vec2::new(width, height) * self.scale)
    }

    fn place(self, x: f32, y: f32, width: f32, height: f32) -> Node {
        let rect = self.rect(x, y, width, height);
        Node {
            position_type: PositionType::Absolute,
            left: px(rect.min.x),
            top: px(rect.min.y),
            width: px(rect.width()),
            height: px(rect.height()),
            ..default()
        }
    }

    fn px(self, value: f32) -> Val {
        px(value * self.scale)
    }
}

fn words(
    parent: &mut ChildSpawnerCommands,
    frame: Frame,
    text: impl Into<String>,
    size: f32,
    color: Color,
) {
    parent.spawn((
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(size * frame.scale),
            ..default()
        },
        TextColor(color),
        TextLayout::no_wrap(),
        Pickable::IGNORE,
    ));
}

/// Draws the result over a stage of `stage_size` at the Press Box `ui_scale`, or the
/// Dugout `selection` opens.
pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    stage_size: Vec2,
    ui_scale: f32,
    view: &Observation,
    prints: &Prints,
    selection: Option<Selection>,
) {
    let Some(outcome) = Outcome::of(view) else {
        return;
    };
    let frame = Frame::on(stage_size, ui_scale);
    root.spawn((
        Node {
            width: percent(100.),
            height: percent(100.),
            ..default()
        },
        // The ticket's perforations are cut in this colour.
        BackgroundColor(BACKGROUND),
        Pickable::IGNORE,
    ))
    .with_children(|screen| {
        screen.spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: frame.px(5.),
                ..default()
            },
            BackgroundColor(GOLD),
            Pickable::IGNORE,
        ));
        screen
            .spawn((frame.place(28., 22., 1024., 14.), Pickable::IGNORE))
            .with_children(|line| {
                words(
                    line,
                    frame,
                    format!("Expert Series | {} manager", view.seat.abbreviation()),
                    12.,
                    FIELD_LABEL,
                )
            });
        screen
            .spawn((frame.place(28., 44., 1024., 43.), Pickable::IGNORE))
            .with_children(|line| {
                words(
                    line,
                    frame,
                    format!("{} wins the World Series", club_name(outcome.winner)),
                    36.,
                    CREAM,
                )
            });
        if let Some(reading) = between_games::inspection(view, selection) {
            let close =
                between_games::dugout(screen, StageMetrics::for_stage(stage_size), reading, prints);
            focusable(screen, view, close, 4, frame);
            return;
        }
        screen
            .spawn((frame.place(28., 98., 1024., 19.), Pickable::IGNORE))
            .with_children(|line| words(line, frame, subline(&outcome), 16., GOLD));
        if let Some(series) = ticket::Series::of(view) {
            let at = frame.rect(TICKET_AT.x, TICKET_AT.y, 0., 0.).min;
            let size = ticket::DESIGN * TICKET_SCALE * frame.scale;
            ticket::draw(screen, Rect::from_corners(at, at + size), series);
        }
        for (seat, left) in [(Seat::SanFrancisco, 180.), (Seat::NewYork, 560.)] {
            let wins = view
                .standing
                .map_or(0, |standing| standing.wins[side(seat)]);
            tally(screen, frame, seat, wins, seat == outcome.winner, left);
        }
        for (order, (name, label, input, x, y, height, color)) in [
            (
                "back-to-final-play",
                "Back to the final play",
                Input::BackToFinalPlay,
                330.,
                474.,
                40.,
                CREAM,
            ),
            (
                "leave-ballpark",
                "Leave the ballpark",
                Input::LeaveBallpark,
                550.,
                474.,
                40.,
                LEAVE,
            ),
            (
                "inspect-sf-dugout",
                "Inspect SF Dugout",
                Input::Inspect(Selection::Dugout(Seat::SanFrancisco)),
                330.,
                532.,
                34.,
                Color::NONE,
            ),
            (
                "inspect-ny-dugout",
                "Inspect NY Dugout",
                Input::Inspect(Selection::Dugout(Seat::NewYork)),
                550.,
                532.,
                34.,
                Color::NONE,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let outlined = color == Color::NONE;
            let id = controls::button(
                screen,
                SeatName::Component(name.into()),
                label,
                input,
                color,
                Node {
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    border: UiRect::all(frame.px(1.)),
                    ..frame.place(x, y, 200., height)
                },
            );
            screen
                .commands()
                .entity(id)
                .insert(BorderColor::all(if outlined { CREAM } else { color }))
                .with_children(|button| {
                    words(
                        button,
                        frame,
                        label,
                        if outlined { 12. } else { 13. },
                        if outlined { CREAM } else { INK },
                    )
                });
            focusable(screen, view, id, order as u8, frame);
        }
    });
}

/// Puts the page's `order`th control in the keyboard order, with a focus outline.
fn focusable(
    screen: &mut ChildSpawnerCommands,
    view: &Observation,
    id: Entity,
    order: u8,
    frame: Frame,
) {
    screen.commands().entity(id).insert((
        Region {
            target: Target::new(view, Source::FieldControl(order)),
            part: Part::Action,
        },
        Outline::new(frame.px(2.), frame.px(2.), Color::NONE),
    ));
}

/// A club's series-win tally: one pip per required win, the winner's outlined.
fn tally(
    screen: &mut ChildSpawnerCommands,
    frame: Frame,
    seat: Seat,
    wins: u8,
    winner: bool,
    left: f32,
) {
    let (pip, numeral) = club_color(seat);
    screen
        .spawn((
            Tally(seat),
            Node {
                border: UiRect::all(frame.px(2.)),
                border_radius: BorderRadius::all(frame.px(4.)),
                ..frame.place(left, 342., 340., 110.)
            },
            BackgroundColor(TALLY),
            // The loser's edge is the panel itself, so both panels keep one size.
            BorderColor::all(if winner { GOLD } else { TALLY }),
            Pickable::IGNORE,
        ))
        .with_children(|tally| {
            // The tally's own frame: its children sit at design units from its corner.
            let inner = Frame {
                origin: Vec2::splat(-2. * frame.scale),
                scale: frame.scale,
            };
            tally
                .spawn((inner.place(16., 14., 250., 24.), Pickable::IGNORE))
                .with_children(|line| words(line, frame, club_name(seat), 20., CREAM));
            tally
                .spawn((
                    Node {
                        justify_content: JustifyContent::End,
                        ..inner.place(270., 8., 56., 58.)
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|line| words(line, frame, wins.to_string(), 48., numeral));
            for index in 0..REQUIRED_WINS {
                let won = index < wins;
                tally.spawn((
                    Pip { seat, won },
                    Node {
                        border: UiRect::all(frame.px(1.5)),
                        border_radius: BorderRadius::MAX,
                        ..inner.place(16. + 24. * f32::from(index), 56., 16., 16.)
                    },
                    BackgroundColor(if won { pip } else { Color::NONE }),
                    BorderColor::all(if won { pip } else { EMPTY_PIP }),
                    Pickable::IGNORE,
                ));
            }
            tally
                .spawn((inner.place(16., 84., 310., 14.), Pickable::IGNORE))
                .with_children(|line| {
                    if winner {
                        words(line, frame, "series wins | World Series winner", 12., GOLD);
                    } else {
                        words(line, frame, "series wins", 12., FIELD_LABEL);
                    }
                });
        });
}
