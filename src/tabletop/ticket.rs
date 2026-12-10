//! The World Series ticket: each game's Home club and both clubs' runs, and the series wins.
//!
//! The ticket reads only the series results and standing. Its caller places and scales it.
use super::{
    between_games::BACKGROUND,
    controls::{CREAM, INK, PAPER},
};
use baseball_highlights_unfolded::{GameResult, Observation, REQUIRED_WINS, Seat, Standing};
use bevy::{picking::prelude::Pickable, prelude::*};

/// The selected design's size, in design units.
pub(super) const DESIGN: Vec2 = Vec2::new(536., 100.);
/// The Expert format's longest series.
const GAMES: u8 = 2 * REQUIRED_WINS - 1;
const LABEL_WIDTH: f32 = 46.;
const GAME_WIDTH: f32 = 40.;
const WINS_LEFT: f32 = LABEL_WIDTH + GAME_WIDTH * GAMES as f32;
/// Top of the SF and NY rows; the header holds the game numbers and Home bands.
const ROWS: [f32; 2] = [40., 70.];
const ROW_HEIGHT: f32 = 30.;
/// Inset of a band or shaded cell inside its column.
const INSET: f32 = 3.;

/// Home labels are 11 px and runs 17 px at the between-games scale of 1.2.
const HOME_SIZE: f32 = 11. / 1.2;
const RUNS_SIZE: f32 = 17. / 1.2;

const LABEL: Color = Color::srgb_u8(90, 70, 50);
const RULE: Color = Color::srgb_u8(200, 176, 138);
/// Perforations and unplayed games.
const MUTED: Color = Color::srgb_u8(156, 138, 112);
/// The next game.
const AMBER: Color = Color::srgb_u8(154, 91, 18);

/// A club's Home band.
pub(super) fn band_color(seat: Seat) -> Color {
    match seat {
        Seat::SanFrancisco => Color::srgb_u8(71, 45, 33),
        Seat::NewYork => Color::srgb_u8(31, 67, 81),
    }
}

/// A club's shading of the runs it won with.
fn shade_color(seat: Seat) -> Color {
    match seat {
        Seat::SanFrancisco => Color::srgb_u8(230, 186, 123),
        Seat::NewYork => Color::srgb_u8(161, 187, 184),
    }
}

/// The whole ticket.
#[derive(Component, Clone)]
pub(super) struct Ticket;

/// A game column's number.
#[derive(Component, Clone)]
#[cfg_attr(not(test), allow(dead_code))] // Read by the headless ticket tests.
pub(super) struct GameNumber(pub(super) u8);

/// A game column's Home band; its child text names the Home club, if shown.
#[derive(Component, Clone)]
#[cfg_attr(not(test), allow(dead_code))] // Read by the headless ticket tests.
pub(super) struct Band(pub(super) u8);

/// One club's runs in one game; the node is shaded when the club won it.
#[derive(Component, Clone)]
#[cfg_attr(not(test), allow(dead_code))] // Read by the headless ticket tests.
pub(super) struct Runs {
    pub(super) game: u8,
    pub(super) seat: Seat,
}

/// A club's series wins, closing the ticket.
#[derive(Component, Clone)]
#[cfg_attr(not(test), allow(dead_code))] // Read by the headless ticket tests.
pub(super) struct Wins(pub(super) Seat);

/// What the ticket shows: the recorded finals, the series wins and the next game.
#[derive(Clone, Copy)]
pub(super) struct Series<'a> {
    results: &'a [GameResult],
    wins: [u8; 2],
    next: Option<Standing>,
}

impl<'a> Series<'a> {
    /// The series as `view` records it, once a game has started.
    pub(super) fn of(view: &'a Observation) -> Option<Self> {
        let standing = view.standing?;
        Some(Self {
            results: &view.results,
            wins: standing.wins,
            next: view.next_game.map(|next| next.standing),
        })
    }

    fn result(self, game: u8) -> Option<GameResult> {
        self.results
            .iter()
            .find(|result| result.game == game)
            .copied()
    }

    /// An unplayed game's Home club, alternating from the next game's. None once the
    /// series has no next game.
    fn later_home(self, game: u8) -> Option<Seat> {
        let next = self.next?;
        let later = game.checked_sub(next.game)?;
        Some(if later.is_multiple_of(2) {
            next.home
        } else {
            next.home.opponent()
        })
    }
}

/// How a game column reads.
#[derive(Clone, Copy)]
enum Column {
    Played(GameResult),
    Next(Seat),
    Later(Option<Seat>),
}

impl Column {
    fn number_color(self) -> Color {
        match self {
            Self::Played(_) => INK,
            Self::Next(_) => AMBER,
            Self::Later(_) => MUTED,
        }
    }
}

/// A club's place in the series' SF, NY order.
fn side(seat: Seat) -> usize {
    match seat {
        Seat::SanFrancisco => 0,
        Seat::NewYork => 1,
    }
}

/// A node at design units (`left`, `top`, `width`, `height`) inside the ticket, centring
/// its content.
fn at(s: f32, left: f32, top: f32, width: f32, height: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(left * s),
        top: px(top * s),
        width: px(width * s),
        height: px(height * s),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    }
}

fn words(text: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
        TextLayout::no_wrap(),
        Pickable::IGNORE,
    )
}

fn cell(ticket: &mut ChildSpawnerCommands, node: Node, content: impl Bundle) {
    ticket
        .spawn((node, Pickable::IGNORE))
        .with_children(|cell| {
            cell.spawn(content);
        });
}

/// Draws the ticket over `rect`, in its parent's pixels; `rect`'s width sets the scale.
pub(super) fn draw(parent: &mut ChildSpawnerCommands, rect: Rect, series: Series<'_>) {
    let s = rect.width() / DESIGN.x;
    parent
        .spawn((
            Ticket,
            Node {
                position_type: PositionType::Absolute,
                left: px(rect.min.x),
                top: px(rect.min.y),
                width: px(DESIGN.x * s),
                height: px(DESIGN.y * s),
                border_radius: BorderRadius::all(px(3. * s)),
                ..default()
            },
            BackgroundColor(PAPER),
            Pickable::IGNORE,
        ))
        .with_children(|ticket| {
            paper(ticket, s);
            for (label, top, height, size, color) in [
                ("Game", 0., 20., 8.5, LABEL),
                ("Home", 20., 20., 8.5, LABEL),
                ("SF", ROWS[0], ROW_HEIGHT, 13.5, INK),
                ("NY", ROWS[1], ROW_HEIGHT, 13.5, INK),
            ] {
                cell(
                    ticket,
                    at(s, 0., top, LABEL_WIDTH, height),
                    words(label, size * s, color),
                );
            }
            for game in 1..=GAMES {
                let column = match (series.result(game), series.next) {
                    (Some(result), _) => Column::Played(result),
                    (None, Some(next)) if next.game == game => Column::Next(next.home),
                    (None, _) => Column::Later(series.later_home(game)),
                };
                column_cells(ticket, s, game, column);
            }
            let wins_width = DESIGN.x - WINS_LEFT;
            cell(
                ticket,
                at(s, WINS_LEFT, 0., wins_width, 20.),
                words("Wins", 10.5 * s, INK),
            );
            for (seat, top) in [Seat::SanFrancisco, Seat::NewYork].into_iter().zip(ROWS) {
                cell(
                    ticket,
                    at(s, WINS_LEFT, top, wins_width, ROW_HEIGHT),
                    (
                        Wins(seat),
                        words(series.wins[side(seat)].to_string(), 15.5 * s, INK),
                    ),
                );
            }
        });
}

fn column_cells(ticket: &mut ChildSpawnerCommands, s: f32, game: u8, column: Column) {
    let left = LABEL_WIDTH + GAME_WIDTH * f32::from(game - 1);
    cell(
        ticket,
        at(s, left, 0., GAME_WIDTH, 20.),
        (
            GameNumber(game),
            words(game.to_string(), 10.5 * s, column.number_color()),
        ),
    );
    let (home, fill, outline, color) = match column {
        Column::Played(result) => (
            Some(result.home),
            band_color(result.home),
            Color::NONE,
            CREAM,
        ),
        Column::Next(home) => (Some(home), Color::NONE, AMBER, AMBER),
        Column::Later(home) => (home, Color::NONE, Color::NONE, MUTED),
    };
    ticket
        .spawn((
            Band(game),
            Node {
                border: UiRect::all(px(s)),
                border_radius: BorderRadius::all(px(2. * s)),
                ..at(s, left + INSET, 20.5, GAME_WIDTH - 2. * INSET, 17.)
            },
            BackgroundColor(fill),
            BorderColor::all(outline),
            Pickable::IGNORE,
        ))
        .with_children(|band| {
            if let Some(home) = home {
                band.spawn(words(
                    format!("at {}", home.abbreviation()),
                    HOME_SIZE * s,
                    color,
                ));
            }
        });
    for (seat, top) in [Seat::SanFrancisco, Seat::NewYork].into_iter().zip(ROWS) {
        let (runs, fill, color) = match column {
            Column::Played(result) => (
                result.runs[side(seat)].to_string(),
                if result.winner == seat {
                    shade_color(seat)
                } else {
                    Color::NONE
                },
                INK,
            ),
            Column::Next(_) | Column::Later(_) => ("-".into(), Color::NONE, MUTED),
        };
        ticket
            .spawn((
                Runs { game, seat },
                Node {
                    border_radius: BorderRadius::all(px(2. * s)),
                    ..at(
                        s,
                        left + INSET,
                        top + 2.5,
                        GAME_WIDTH - 2. * INSET,
                        ROW_HEIGHT - 5.,
                    )
                },
                BackgroundColor(fill),
                Pickable::IGNORE,
            ))
            .with_children(|cell| {
                cell.spawn(words(runs, RUNS_SIZE * s, color));
            });
    }
}

/// The paper's rules, the dashed column lines and the perforations on both edges.
fn paper(ticket: &mut ChildSpawnerCommands, s: f32) {
    for top in ROWS {
        ticket.spawn((
            at(s, 0., top - 0.5, DESIGN.x, 1.),
            BackgroundColor(RULE),
            Pickable::IGNORE,
        ));
    }
    for line in 0..=GAMES {
        let x = LABEL_WIDTH + GAME_WIDTH * f32::from(line);
        for dash in 0..15u8 {
            ticket.spawn((
                at(s, x - 0.5, 6. + 6. * f32::from(dash), 1., 3.),
                BackgroundColor(MUTED),
                Pickable::IGNORE,
            ));
        }
        for y in [0., DESIGN.y] {
            ticket.spawn((
                Node {
                    border_radius: BorderRadius::MAX,
                    ..at(s, x - 4., y - 4., 8., 8.)
                },
                BackgroundColor(BACKGROUND),
                Pickable::IGNORE,
            ));
        }
    }
}
