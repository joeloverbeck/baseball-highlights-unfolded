//! The completed Buy Round and its public Dugouts.
use super::{
    Prints,
    controls::{self, CREAM, FIELD_LABEL, GOLD, INK, Input, Selection, StageMetrics},
    ticket,
};
use baseball_highlights_unfolded::{
    Action, Decision, Event, NextGame, Observation, Player, Roster, Seat,
};
use bevy::{picking::prelude::Pickable, prelude::*};
use serde::Serialize;
use unfolded_tabletop::seat::Name as SeatName;

pub(super) const BACKGROUND: Color = Color::srgb_u8(21, 40, 47);
const CLUB_PANEL: Color = Color::srgb_u8(36, 60, 64);
/// The ticket between games is 1.2 times its design, 14 px above the Press Box strip
/// (both scaled with the Press Box UI scale).
const TICKET_SCALE: f32 = 1.2;
const TICKET_MARGIN: f32 = 14.;

/// A club's panel between games.
#[derive(Component, Clone)]
#[cfg_attr(not(test), allow(dead_code))] // Read by the headless ticket tests.
pub(super) struct ClubPanel(pub(super) Seat);

#[derive(Serialize)]
pub(super) struct Inspection<'a> {
    seat: Seat,
    players: &'a [Player],
}

pub(super) fn inspection(
    view: &Observation,
    selection: Option<Selection>,
) -> Option<Inspection<'_>> {
    if view.next_game.is_none() && view.field.is_none() {
        return None;
    }
    let Selection::Dugout(seat) = selection? else {
        return None;
    };
    let roster = view.rosters.iter().find(|roster| roster.seat == seat)?;
    Some(Inspection {
        seat,
        players: &roster.dugout,
    })
}

fn club(seat: Seat) -> &'static str {
    match seat {
        Seat::SanFrancisco => "San Francisco",
        Seat::NewYork => "New York",
    }
}

fn text(
    parent: &mut ChildSpawnerCommands,
    m: StageMetrics,
    words: impl Into<String>,
    size: f32,
    color: Color,
) {
    parent.spawn((
        Text::new(words),
        TextFont {
            font_size: m.font(size),
            ..default()
        },
        TextColor(color),
        Pickable::IGNORE,
    ));
}

fn face(
    parent: &mut ChildSpawnerCommands,
    m: StageMetrics,
    player: Player,
    prints: &Prints,
    height: f32,
    width: f32,
) {
    parent.spawn((
        ImageNode::new(prints.front(player.card.identity)),
        Node {
            height: m.vh(height),
            max_width: m.vw(width),
            flex_shrink: 0.,
            ..default()
        },
        Pickable::IGNORE,
    ));
}

fn region(left: f32, top: f32, width: f32, height: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: percent(left),
        top: percent(top),
        width: percent(width),
        height: percent(height),
        ..default()
    }
}

fn button(
    parent: &mut ChildSpawnerCommands,
    m: StageMetrics,
    name: SeatName,
    label: impl Into<String>,
    input: Input,
    node: Node,
    pennant: Option<&Handle<Image>>,
) -> Entity {
    let label = label.into();
    let id = controls::button(
        parent,
        name,
        &label,
        input,
        if pennant.is_some() { GOLD } else { CREAM },
        Node {
            column_gap: m.font_px(1.2),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..node
        },
    );
    parent.commands().entity(id).with_children(|button| {
        if let Some(pennant) = pennant {
            button.spawn((
                ImageNode::new(pennant.clone()),
                Node {
                    width: m.font_px(5.5),
                    height: m.font_px(5.5),
                    ..default()
                },
                Pickable::IGNORE,
            ));
        }
        text(button, m, label, 2.25, INK);
    });
    id
}

#[allow(clippy::too_many_arguments)]
fn roster(
    root: &mut ChildSpawnerCommands,
    m: StageMetrics,
    roster: &Roster,
    view: &Observation,
    prints: &Prints,
    home: Seat,
    left: f32,
) {
    let seat = roster.seat;
    let earned = view
        .revenue
        .iter()
        .find(|revenue| revenue.seat == seat)
        .map_or(0, |r| r.total);
    let mut signings = view.events.iter().filter_map(|event| match *event {
        Event::Signed {
            seat: owner,
            card,
            paid,
            ..
        } if owner == seat => Some((card, paid)),
        _ => None,
    });
    let spent: u8 = signings.clone().map(|(_, paid)| paid).sum();
    let latest = signings
        .next_back()
        .and_then(|(card, _)| Player::describe(card));
    let demotions: Vec<_> = view
        .events
        .iter()
        .filter_map(|event| match *event {
            Event::Demoted { seat: owner, card } if owner == seat => Player::describe(card),
            _ => None,
        })
        .collect();
    let dugout = roster.dugout.len();

    root.spawn((
        ClubPanel(seat),
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: m.vh(0.75),
            border_radius: BorderRadius::all(m.vh(0.8)),
            padding: UiRect::axes(m.vw(1.2), m.vh(1.6)),
            ..region(left, 25., 31., 53.)
        },
        BackgroundColor(CLUB_PANEL),
        Pickable::IGNORE,
    ))
    .with_children(|panel| {
        text(panel, m, club(seat), 3.2, CREAM);
        text(
            panel,
            m,
            if seat == home { "Home" } else { "Visitor" },
            2.05,
            GOLD,
        );
        panel
            .spawn(Node {
                align_items: AlignItems::Center,
                column_gap: m.vw(1.25),
                height: m.vh(25.),
                ..default()
            })
            .with_children(|buying| {
                if let Some(player) = latest {
                    face(buying, m, player, prints, 23.5, 10.);
                }
                buying
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: m.vh(0.65),
                        min_width: px(0.),
                        ..default()
                    })
                    .with_children(|record| {
                        if let Some(player) = latest {
                            text(record, m, format!("Signed {}", player.name), 2.4, CREAM);
                        } else {
                            text(record, m, "No signings", 2.4, CREAM);
                        }
                        text(
                            record,
                            m,
                            format!("${earned} earned, ${spent} spent"),
                            1.95,
                            CREAM,
                        );
                        if earned > spent {
                            text(
                                record,
                                m,
                                format!("${} expired", earned - spent),
                                1.85,
                                FIELD_LABEL,
                            );
                        }
                        match demotions.as_slice() {
                            [player] => text(
                                record,
                                m,
                                format!("{} to Minor Leagues", player.name),
                                1.75,
                                FIELD_LABEL,
                            ),
                            several if !several.is_empty() => {
                                text(
                                    record,
                                    m,
                                    format!("{} to Minor Leagues", several.len()),
                                    1.75,
                                    FIELD_LABEL,
                                );
                            }
                            _ => {}
                        }
                    });
            });
        text(
            panel,
            m,
            format!(
                "{} in Lineup + {dugout} in Dugout = {} active",
                roster.lineup, roster.active
            ),
            1.75,
            CREAM,
        );
        button(
            panel,
            m,
            SeatName::Component(format!(
                "open-dugout-{}",
                seat.abbreviation().to_ascii_lowercase()
            )),
            format!("Inspect {} Dugout ({dugout} face up)", seat.abbreviation()),
            Input::Inspect(Selection::Dugout(seat)),
            region(4., 84., 92., 11.),
            None,
        );
    });
}

/// The ticket's place on a `stage` drawn at the Press Box `ui_scale`: centred, above the strip.
fn ticket_rect(stage: Vec2, ui_scale: f32) -> Rect {
    let size = ticket::DESIGN * TICKET_SCALE * ui_scale;
    let bottom = stage.y - TICKET_MARGIN * ui_scale;
    let left = (stage.x - size.x) / 2.;
    Rect::new(left, bottom - size.y, left + size.x, bottom)
}

fn matchup(
    root: &mut ChildSpawnerCommands,
    m: StageMetrics,
    view: &Observation,
    next: NextGame,
    prints: &Prints,
) {
    let home = next.standing.home;
    for (team, left) in view.rosters.iter().zip([2., 67.]) {
        roster(root, m, team, view, prints, home, left);
    }
    root.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: m.vh(1.),
            ..region(34., 34., 32., 27.)
        },
        Pickable::IGNORE,
    ))
    .with_children(|center| {
        let [sf, ny] = next.standing.wins;
        text(
            center,
            m,
            format!("Game {}", next.standing.game),
            7.2,
            CREAM,
        );
        text(center, m, format!("{} hosts", club(home)), 3.45, CREAM);
        text(
            center,
            m,
            format!("Series wins  SF {sf} | NY {ny}"),
            2.3,
            FIELD_LABEL,
        );
        if let Some(result) = view.current_result() {
            text(
                center,
                m,
                super::revenue::final_score(result.game, result.runs),
                2.3,
                FIELD_LABEL,
            );
        }
        text(
            center,
            m,
            format!("{} plays first", club(next.first_player)),
            2.3,
            FIELD_LABEL,
        );
    });
    if view.decision == Some(Decision::StartGame) {
        button(
            root,
            m,
            // Every game's start keeps this original name, which the seat tests press.
            SeatName::Choice("start-game-two".into()),
            format!("Start Game {}", next.standing.game),
            Input::Submit(view.submission(Action::StartGame)),
            region(39., 64., 22., 8.),
            Some(&prints.pennant),
        );
    } else if let Some(manager) = view.acting_manager {
        root.spawn((
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..region(34., 64., 32., 8.)
            },
            Pickable::IGNORE,
        ))
        .with_children(|wait| {
            text(
                wait,
                m,
                format!("Waiting for {} to start", club(manager)),
                2.25,
                GOLD,
            );
        });
    }
}

/// A club's public Dugout over the whole stage; returns its Close Dugout button.
pub(super) fn dugout(
    root: &mut ChildSpawnerCommands,
    m: StageMetrics,
    reading: Inspection<'_>,
    prints: &Prints,
) -> Entity {
    root.spawn((
        Node {
            justify_content: JustifyContent::Center,
            ..region(2., 15., 96., 8.)
        },
        Pickable::IGNORE,
    ))
    .with_children(|title| {
        text(
            title,
            m,
            format!(
                "{} Dugout ({} face up)",
                club(reading.seat),
                reading.players.len()
            ),
            3.5,
            CREAM,
        );
    });
    root.spawn((
        Node {
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceEvenly,
            ..region(4., 26., 92., 52.)
        },
        Pickable::IGNORE,
    ))
    .with_children(|faces| {
        let width = 88. / reading.players.len().max(5) as f32;
        for &player in reading.players {
            faces
                .spawn((
                    Node {
                        width: m.vw(width),
                        min_width: px(0.),
                        padding: UiRect::all(m.vh(0.75)),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: m.vh(0.85),
                        ..default()
                    },
                    BackgroundColor(CLUB_PANEL),
                    Pickable::IGNORE,
                ))
                .with_children(|tile| {
                    face(tile, m, player, prints, 43., width - 1.5);
                    text(tile, m, player.name, 1.95, CREAM);
                });
        }
    });
    button(
        root,
        m,
        SeatName::Component("close-dugout".into()),
        "Close Dugout",
        Input::Close,
        region(38., 84., 24., 6.),
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    stage_size: Vec2,
    ui_scale: f32,
    view: &Observation,
    next: NextGame,
    prints: &Prints,
    selection: Option<Selection>,
    error: Option<&str>,
) {
    let m = StageMetrics::for_stage(stage_size);
    let reading = inspection(view, selection);
    let history = reading.is_none() && selection == Some(Selection::History);
    // The desk itself, with no Dugout or history open.
    let desk = reading.is_none() && !history;
    root.spawn((
        Node {
            width: percent(100.),
            height: percent(100.),
            ..default()
        },
        BackgroundColor(BACKGROUND),
        Pickable::IGNORE,
    ))
    .with_children(|screen| {
        screen.spawn((
            region(0., 0., 100., 0.7),
            BackgroundColor(GOLD),
            Pickable::IGNORE,
        ));
        screen
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: m.vh(0.8),
                    ..region(2., 3., 78., 13.)
                },
                Pickable::IGNORE,
            ))
            .with_children(|heading| {
                text(
                    heading,
                    m,
                    format!("Expert Series | {} manager", view.seat.abbreviation()),
                    1.9,
                    FIELD_LABEL,
                );
                text(heading, m, "Buy Round complete", 4.5, CREAM);
                if desk {
                    text(
                        heading,
                        m,
                        "The remaining In Play cards move to each club's face-up Dugout at the end of buying.",
                        1.95,
                        FIELD_LABEL,
                    );
                }
            });
        if let Some(reading) = reading {
            dugout(screen, m, reading, prints);
        } else if history {
            screen
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: m.vh(1.3),
                        ..region(4., 20., 92., 60.)
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|history| {
                    for event in controls::buy_events(view) {
                        text(history, m, controls::event_text(event), 2.4, CREAM);
                    }
                });
            button(
                screen,
                m,
                SeatName::Component("close-history".into()),
                "Close history",
                Input::Close,
                region(38., 84., 24., 6.),
                None,
            );
        } else {
            matchup(screen, m, view, next, prints);
            if let Some(series) = ticket::Series::of(view) {
                ticket::draw(screen, ticket_rect(stage_size, ui_scale), series);
            }
            button(
                screen,
                m,
                SeatName::Component("round-history".into()),
                "Round history",
                Input::Inspect(Selection::History),
                region(83., 4., 15., 5.),
                None,
            );
        }
        if let Some(error) = error {
            // On the desk the ticket holds the bottom, so the notice sits under the start action.
            let notice = if desk {
                Node {
                    justify_content: JustifyContent::Center,
                    ..region(34., 73., 32., 6.)
                }
            } else {
                region(2., 93., 96., 5.)
            };
            screen
                .spawn((notice, Pickable::IGNORE))
                .with_children(|notice| text(notice, m, error, 2.05, GOLD));
        }
    });
}
