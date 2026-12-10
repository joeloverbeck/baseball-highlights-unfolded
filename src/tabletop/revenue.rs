//! Purchase-order view of each team's public In Play earnings.
use super::{
    Prints,
    card_focus::{Interaction, Part, Region, Source, Target},
    controls::{self, Board, CREAM, DARK, FIELD_LABEL, GOLD, INK, Input, StageMetrics},
};
use baseball_highlights_unfolded::{Action, Decision, Observation, Player, Revenue, Seat};
use bevy::{
    picking::{hover::Hovered, prelude::Pickable},
    prelude::*,
};
use unfolded_tabletop::seat::Name as SeatName;

const LEDGER: Color = Color::srgb(0.14, 0.23, 0.25);
const RULE: Color = Color::srgb(0.28, 0.39, 0.39);

#[derive(Component)]
pub(super) struct OrderPage;

#[derive(Component)]
pub(super) struct ContributionFace;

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

/// The plain outline of an empty Buy Row slot or Free Agent Deck.
fn outline(parent: &mut ChildSpawnerCommands, m: StageMetrics, height: f32) {
    parent.spawn((
        Node {
            height: m.vh(height),
            aspect_ratio: Some(1. / 1.393),
            margin: UiRect::all(m.vh(0.4)),
            border: UiRect::all(m.vh(0.25)),
            border_radius: BorderRadius::all(m.vh(0.6)),
            ..default()
        },
        BorderColor::all(FIELD_LABEL),
        Pickable::IGNORE,
    ));
}

fn face(
    parent: &mut ChildSpawnerCommands,
    m: StageMetrics,
    image: Handle<Image>,
    height: f32,
    max_width: f32,
) {
    parent.spawn((
        ImageNode::new(image),
        Node {
            height: m.vh(height),
            max_width: m.vw(max_width),
            ..default()
        },
        Pickable::IGNORE,
    ));
}

fn horizontal(m: StageMetrics, gap: f32) -> Node {
    Node {
        column_gap: m.vw(gap),
        align_items: AlignItems::Center,
        ..default()
    }
}

fn vertical(m: StageMetrics, gap: f32) -> Node {
    Node {
        row_gap: m.vh(gap),
        flex_direction: FlexDirection::Column,
        ..default()
    }
}

fn market(root: &mut ChildSpawnerCommands, m: StageMetrics, view: &Observation, prints: &Prints) {
    root.spawn(Node {
        height: m.vh(35.),
        justify_content: JustifyContent::SpaceBetween,
        ..horizontal(m, 0.8)
    })
    .with_children(|market| {
        market
            .spawn(Node {
                align_items: AlignItems::Start,
                ..vertical(m, 0.6)
            })
            .with_children(|deck| {
                if view.free_agent_deck == 0 {
                    outline(deck, m, 18.);
                } else {
                    face(deck, m, prints.back.clone(), 18., 7.);
                }
                text(deck, m, "Free Agent Deck", 1.7, CREAM);
                let remaining = match view.free_agent_deck {
                    0 => "Empty".to_owned(),
                    count => format!("{count} remaining"),
                };
                text(deck, m, remaining, 1.6, FIELD_LABEL);
            });
        for offer in &view.offers {
            let Some(offer) = offer else {
                // A slot the empty Free Agent Deck could not refill.
                outline(market, m, 27.);
                continue;
            };
            market
                .spawn((
                    Node {
                        align_items: AlignItems::Start,
                        padding: UiRect::all(m.vh(0.4)),
                        ..vertical(m, 0.6)
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|offer_card| {
                    face(
                        offer_card,
                        m,
                        prints.front(offer.player.card.identity),
                        27.,
                        12.6,
                    );
                    text(offer_card, m, format!("${}", offer.cost), 2.0, CREAM);
                });
        }
    });
}

fn ledger(
    ledgers: &mut ChildSpawnerCommands,
    m: StageMetrics,
    view: &Observation,
    revenue: &Revenue,
) {
    let inspectable = view.final_runs.is_some();
    ledgers
        .spawn((
            Node {
                flex_basis: percent(0.),
                flex_grow: 1.,
                align_self: AlignSelf::Stretch,
                padding: UiRect::axes(m.vw(1.05), m.vh(1.1)),
                border_radius: BorderRadius::all(m.vh(0.75)),
                ..vertical(m, 0.85)
            },
            BackgroundColor(LEDGER),
        ))
        .with_children(|ledger| {
            ledger
                .spawn(Node {
                    justify_content: JustifyContent::SpaceBetween,
                    ..horizontal(m, 0.7)
                })
                .with_children(|heading| {
                    text(heading, m, club(revenue.seat), 2.75, CREAM);
                    text(heading, m, format!("${} earned", revenue.total), 2.45, GOLD);
                });
            ledger
                .spawn(Node {
                    align_items: AlignItems::Start,
                    ..horizontal(m, 1.0)
                })
                .with_children(|entries| {
                    let column_length = revenue.contributions.len().div_ceil(2).max(1);
                    for (side, contributions) in
                        revenue.contributions.chunks(column_length).enumerate()
                    {
                        entries
                            .spawn(Node {
                                flex_basis: percent(0.),
                                flex_grow: 1.,
                                ..vertical(m, 0.4)
                            })
                            .with_children(|column| {
                                for (index, entry) in contributions.iter().enumerate() {
                                    let player = Player::describe(entry.card)
                                        .expect("revenue entries are public");
                                    let node = Node {
                                        min_height: m.vh(if inspectable { 4.3 } else { 4.8 }),
                                        padding: UiRect::horizontal(m.vw(0.3)),
                                        border: UiRect::bottom(px(1.)),
                                        justify_content: JustifyContent::SpaceBetween,
                                        ..horizontal(m, 0.35)
                                    };
                                    let row = if inspectable {
                                        let index = index
                                            + side * column_length
                                            + usize::from(revenue.seat == Seat::NewYork)
                                                * view.revenue[0].contributions.len();
                                        let region = Region {
                                            target: Target::new(
                                                view,
                                                Source::Contribution(index as u8, entry.card),
                                            ),
                                            part: Part::Face,
                                        };
                                        let id = controls::button(
                                            column,
                                            SeatName::Component(format!(
                                                "revenue-{}-{}",
                                                entry.card.identity, entry.card.instance
                                            )),
                                            format!(
                                                "Inspect {} / ${} earned",
                                                player.name, entry.amount
                                            ),
                                            Input::ReadCard(region),
                                            LEDGER,
                                            node,
                                        );
                                        column.commands().entity(id).insert((
                                            region,
                                            Outline::new(px(2.), px(1.), Color::NONE),
                                        ));
                                        id
                                    } else {
                                        column.spawn((node, Pickable::IGNORE)).id()
                                    };
                                    column
                                        .commands()
                                        .entity(row)
                                        .insert(BorderColor::all(RULE))
                                        .with_children(|entry_row| {
                                            text(entry_row, m, player.name, 2.0, CREAM);
                                            text(
                                                entry_row,
                                                m,
                                                format!("+${}", entry.amount),
                                                2.0,
                                                GOLD,
                                            );
                                        });
                                }
                            });
                    }
                });
        });
}

pub(super) fn inspection(view: &Observation, target: Option<Target>) -> Option<Player> {
    let target = target.filter(|target| target.matches(view))?;
    let Source::Contribution(index, card) = target.source else {
        return None;
    };
    let contribution = view
        .revenue
        .iter()
        .flat_map(|team| &team.contributions)
        .nth(usize::from(index))?;
    (contribution.card == card)
        .then(|| Player::describe(card))
        .flatten()
}

pub(super) fn order_reason(view: &Observation) -> String {
    let chooser = view
        .order_chooser
        .expect("completed mini-game")
        .abbreviation();
    if view.revenue[0].total == view.revenue[1].total {
        format!("Revenue is tied. {chooser} lost and chooses who buys first.")
    } else {
        format!("{chooser} earned less and chooses who buys first.")
    }
}

pub(super) fn final_score(game: u8, [sf, ny]: [u16; 2]) -> String {
    let game = super::field::game_number_word(game);
    format!("Game {game} final  SF {sf} | NY {ny}")
}

pub(super) fn present(
    mut commands: Commands,
    order_page: Query<(Entity, &Board), With<OrderPage>>,
    interaction: Res<Interaction>,
    prints: Res<Prints>,
    mut rows: Query<(&Region, &UiGlobalTransform, &ComputedNode, &mut Outline)>,
    existing: Query<Entity, With<ContributionFace>>,
    mut shown: Local<Option<(Entity, Target)>>,
) {
    let page_entry = order_page.single().ok();
    let selected = page_entry
        .map(|(entity, _)| entity)
        .zip(interaction.visible())
        .filter(|(_, target)| matches!(target.source, Source::Contribution(..)));
    for (region, _, _, outline) in &mut rows {
        if matches!(region.target.source, Source::Contribution(..)) {
            let color = if interaction.keyboard_focus() == Some(*region)
                || selected.is_some_and(|(_, target)| region.target == target)
            {
                GOLD
            } else {
                Color::NONE
            };
            outline
                .map_unchanged(|outline| &mut outline.color)
                .set_if_neq(color);
        }
    }
    if *shown == selected {
        return;
    }
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    *shown = None;
    let Some((page, target)) = selected else {
        return;
    };
    let Some((_, board)) = page_entry else {
        return;
    };
    let stage = board.stage_size;
    let Source::Contribution(_, card) = target.source else {
        return;
    };
    let Some((_, transform, row, _)) = rows
        .iter()
        .find(|(region, _, row, _)| region.target == target && !row.is_empty())
    else {
        return;
    };
    let center = transform.translation * row.inverse_scale_factor;
    let half_row = row.size().x * row.inverse_scale_factor * 0.5;
    let height = stage.y * 0.28;
    let width = height / 1.393;
    let left = if center.x < stage.x * 0.5 {
        center.x + half_row
    } else {
        center.x - half_row - width
    };
    commands.entity(page).with_child((
        ContributionFace,
        GlobalZIndex(3),
        ImageNode::new(prints.front(card.identity)),
        Node {
            position_type: PositionType::Absolute,
            left: px(left.clamp(0., (stage.x - width).max(0.))),
            top: px((center.y - height * 0.72).clamp(0., (stage.y - height).max(0.))),
            width: px(width),
            height: px(height),
            ..default()
        },
        Region {
            target,
            part: Part::Gap,
        },
        Hovered::default(),
        Pickable::default(),
    ));
    *shown = selected;
}

fn purchase_order(root: &mut ChildSpawnerCommands, m: StageMetrics, view: &Observation) {
    root.spawn(Node {
        justify_content: JustifyContent::SpaceBetween,
        ..horizontal(m, 1.2)
    })
    .with_children(|footer| {
        text(footer, m, order_reason(view), 2.5, CREAM);
        if view.decision == Some(Decision::ChooseOrder) {
            footer.spawn(horizontal(m, 1.25)).with_children(|choices| {
                for first in [Seat::SanFrancisco, Seat::NewYork] {
                    let label = format!("{} buys first", first.abbreviation());
                    let id = controls::button(
                        choices,
                        SeatName::Choice(format!(
                            "buy-first-{}",
                            first.abbreviation().to_lowercase()
                        )),
                        &label,
                        Input::Submit(view.submission(Action::ChooseOrder { first })),
                        GOLD,
                        Node {
                            padding: UiRect::axes(m.vw(1.05), m.vh(1.1)),
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                    );
                    if view.final_runs.is_some() {
                        choices.commands().entity(id).insert((
                            Region {
                                target: Target::new(
                                    view,
                                    Source::FieldControl(u8::from(first == Seat::NewYork)),
                                ),
                                part: Part::Action,
                            },
                            Outline::new(px(2.), px(1.), Color::NONE),
                        ));
                    }
                    choices
                        .commands()
                        .entity(id)
                        .with_children(|choice| text(choice, m, label, 2.5, INK));
                }
            });
        }
    });
}

pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    stage_size: Vec2,
    view: &Observation,
    prints: &Prints,
    error: Option<&str>,
) {
    let m = StageMetrics::for_stage(stage_size);
    root.spawn((
        Node {
            width: percent(100.),
            height: percent(100.),
            padding: UiRect::axes(m.vw(1.8), m.vh(2.0)),
            ..vertical(m, 1.65)
        },
        BackgroundColor(DARK),
    ))
    .with_children(|page| {
        page.spawn(Node {
            justify_content: JustifyContent::SpaceBetween,
            ..horizontal(m, 1.0)
        })
        .with_children(|heading| {
            heading.spawn(vertical(m, 0.2)).with_children(|heading| {
                let series = view.current_result().map_or_else(
                    || "Expert / Game 1 Buy Round".into(),
                    |result| final_score(result.game, result.runs),
                );
                text(heading, m, series, 1.8, FIELD_LABEL);
                text(heading, m, "Who buys first?", 4.2, CREAM);
            });
            let manager = view.order_chooser.expect("completed mini-game");
            let chooser = club(manager);
            let status = if view.seat == manager {
                format!("Your decision / {chooser}")
            } else {
                format!("{} manager / Waiting for {chooser}", club(view.seat))
            };
            text(heading, m, status, 2.6, GOLD);
        });
        market(page, m, view, prints);
        page.spawn(Node {
            min_height: m.vh(28.),
            ..horizontal(m, 2.25)
        })
        .with_children(|ledgers| {
            for revenue in &view.revenue {
                ledger(ledgers, m, view, revenue);
            }
        });
        purchase_order(page, m, view);
        if let Some(error) = error {
            text(page, m, error, 2.0, GOLD);
        }
    });
}
