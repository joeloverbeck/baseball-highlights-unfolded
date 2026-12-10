//! The opening hand and its read-only inspections.
use super::{Layout, VisiblePlayback, club_name, hand, index, position};
use crate::tabletop::{
    Prints,
    card_focus::{Part, Region, Source, Target},
    card_help,
    controls::{self, Input, Interface, Selection, col, picture, text},
    score_ribbon,
};
use accesskit::{Node as AccessibleNode, Role};
use baseball_highlights_unfolded::{
    Action, Card, Decision, Event, FieldView, Observation, Player, Seat,
};
use bevy::{a11y::AccessibilityNode, picking::prelude::Pickable, prelude::*};
use unfolded_tabletop::seat::Name;

pub(super) const BACKGROUND: Color = Color::srgb_u8(16, 38, 43);
pub(super) const SELECTED: Color = Color::srgb_u8(255, 197, 125);
pub(super) const POINTED: Color = Color::srgb_u8(167, 214, 201);
const HEADER: Color = Color::srgb_u8(12, 32, 36);
const PANEL: Color = Color::srgb_u8(23, 50, 56);
const EDGE: Color = Color::srgb_u8(53, 81, 87);
const PALE: Color = Color::srgb_u8(255, 244, 221);
const LABEL: Color = Color::srgb_u8(185, 208, 204);
const DISABLED: Color = Color::srgb_u8(38, 58, 61);
const PRICE: Color = Color::srgb_u8(40, 67, 71);

pub(super) fn is_series_game(view: &Observation) -> bool {
    view.standing.is_some() && matches!(view.events.first(), Some(Event::GameStarted { .. }))
}

pub(in crate::tabletop) fn on_opening_screen(view: &Observation) -> bool {
    view.field.is_some()
        && is_series_game(view)
        && view.rosters.iter().all(|roster| roster.in_play.is_empty())
}

pub(in crate::tabletop) fn on_deck_inspection(
    view: &Observation,
    selection: Option<Selection>,
) -> Option<Player> {
    if selection != Some(Selection::OnDeck) {
        return None;
    }
    Player::describe(view.rosters[index(view.seat)].on_deck?)
}

pub(in crate::tabletop) fn selected_card(
    view: &Observation,
    target: Option<Target>,
) -> Option<Card> {
    if !on_opening_screen(view) && view.extra_commitments.is_none() {
        return None;
    }
    let target = target.filter(|target| target.matches(view))?;
    let Source::Hand(slot, card) = target.source else {
        return None;
    };
    let Some(Decision::ArrangeOpening { hand } | Decision::PlayCard { hand, .. }) = &view.decision
    else {
        return None;
    };
    hand.get(usize::from(slot))
        .filter(|player| player.card == card)
        .map(|player| player.card)
}

pub(super) fn prompt(view: &Observation, field: &FieldView) -> String {
    match (&view.decision, view.opening_setup) {
        (Some(Decision::ArrangeOpening { .. }), _) => "Choose your On Deck card".into(),
        (_, Some(_)) => format!(
            "Waiting for {} to set its hand",
            view.seat.opponent().abbreviation()
        ),
        _ if field.acting == view.seat => "You open as Visitor".into(),
        _ => format!("{} opens as Visitor", club_name(field.acting)),
    }
}

fn label(
    root: &mut ChildSpawnerCommands,
    node: Node,
    words: impl Into<String>,
    size: f32,
    color: Color,
) {
    root.spawn((node, Pickable::IGNORE))
        .with_children(|root| text(root, words, size, color));
}

fn panel(root: &mut ChildSpawnerCommands, node: Node, scale: f32) {
    root.spawn((
        Node {
            border: UiRect::all(px(scale)),
            border_radius: BorderRadius::all(px(8. * scale)),
            ..node
        },
        BackgroundColor(PANEL),
        BorderColor::all(EDGE),
        Pickable::IGNORE,
    ));
}

const RUNS_SIZE: f32 = 19.;
const HOME_SIZE: f32 = 12.;
const PENNANT_SIZE: f32 = 18.;
/// Between the pennant and its **Home** label.
const PENNANT_GAP: f32 = 4.;
/// The runs row's box from x 288, ending short of the series wins at 639.
const ROW_WIDTH: f32 = 340.;

/// An entry in the opening header's runs row.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RunsEntry {
    Runs(Seat),
    Home,
}

/// The runs row from left to right, each entry with its leading gap in design
/// units. The Home marker follows the home club's runs, so a wider score moves
/// it and everything after it along instead of running underneath.
fn runs_row(home: Seat) -> [(RunsEntry, f32); 3] {
    if home == Seat::SanFrancisco {
        [
            (RunsEntry::Runs(Seat::SanFrancisco), 0.),
            (RunsEntry::Home, 6.),
            (RunsEntry::Runs(Seat::NewYork), 18.),
        ]
    } else {
        // The approved NY Home spacing.
        [
            (RunsEntry::Runs(Seat::SanFrancisco), 0.),
            (RunsEntry::Runs(Seat::NewYork), 53.),
            (RunsEntry::Home, 5.),
        ]
    }
}

/// Mid-game read-only inspections reuse this header with live, possibly
/// two-digit, runs: see `reading` in `Layout::for_view`.
fn header(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    visible: &VisiblePlayback<'_>,
    prints: &Prints,
) {
    let s = layout.scale;
    let layout = layout.chrome();
    // Spread the score and series groups across a wider header.
    let spread = layout.span() / super::OPENING_DESIGN.x - 1.;
    let runs_x = 288. * spread;
    let series_x = 639. * spread;
    root.spawn((
        Node {
            border: UiRect::bottom(px(s)),
            ..layout.place(0., 0., layout.span(), 54.)
        },
        BackgroundColor(HEADER),
        BorderColor::all(Color::srgb_u8(141, 115, 82)),
        Pickable::IGNORE,
    ));
    let title = format!(
        "EXPERT / GAME {}",
        visible.standing.map_or(1, |standing| standing.game)
    );
    label(
        root,
        layout.place(19., 18., 220., 25.),
        title,
        14. * s,
        LABEL,
    );
    label(
        root,
        layout.place(288. + runs_x, 7., 140., 15.),
        "RUNS",
        11. * s,
        LABEL,
    );
    // Mid-game inspections reuse this header, so the row flows with the
    // scores' rendered widths.
    root.spawn((
        Node {
            align_items: AlignItems::FlexStart,
            ..layout.place(288. + runs_x, 20., ROW_WIDTH, 26.)
        },
        Pickable::IGNORE,
    ))
    .with_children(|row| {
        for (entry, gap) in runs_row(visible.field.home) {
            let entry_node = |top: f32| Node {
                margin: UiRect {
                    left: px(gap * s),
                    top: px(top * s),
                    ..default()
                },
                flex_shrink: 0.,
                ..default()
            };
            match entry {
                RunsEntry::Runs(team) => {
                    let runs = visible.scores[index(team)];
                    row.spawn((entry_node(2.), Pickable::IGNORE))
                        .with_children(|cell| {
                            cell.spawn((
                                score_ribbon::HeaderRuns(team),
                                Text::new(score_ribbon::header_runs_text(team, runs)),
                                TextFont::from_font_size(FontSize::Px(RUNS_SIZE * s)),
                                TextColor(PALE),
                                Pickable::IGNORE,
                            ));
                        });
                }
                RunsEntry::Home => {
                    row.spawn((entry_node(0.), Pickable::IGNORE))
                        .with_children(|marker| {
                            picture(
                                marker,
                                prints.pennant.clone(),
                                PENNANT_SIZE * s,
                                PENNANT_SIZE * s,
                            );
                            label(
                                marker,
                                Node {
                                    margin: UiRect {
                                        left: px(PENNANT_GAP * s),
                                        top: px(3. * s),
                                        ..default()
                                    },
                                    ..default()
                                },
                                "Home",
                                HOME_SIZE * s,
                                SELECTED,
                            );
                        });
                }
            }
        }
    });
    if let Some(standing) = visible.standing {
        label(
            root,
            layout.place(639. + series_x, 7., 151., 15.),
            "SERIES WINS",
            11. * s,
            LABEL,
        );
        label(
            root,
            layout.place(639. + series_x, 24., 151., 21.),
            format!("SF {}   NY {}", standing.wins[0], standing.wins[1]),
            14. * s,
            PALE,
        );
    }
    label(
        root,
        layout.place(layout.trailing(895.), 7., 165., 15.),
        "VIEWING",
        11. * s,
        LABEL,
    );
    label(
        root,
        layout.place(layout.trailing(895.), 23., 165., 23.),
        club_name(view.seat),
        16. * s,
        PALE,
    );
}

pub(super) fn button(
    root: &mut ChildSpawnerCommands,
    view: &Observation,
    order: u8,
    name: Name,
    words: &str,
    input: Option<Input>,
    node: Node,
    scale: f32,
) {
    let primary = matches!(
        &input,
        Some(Input::Submit(submission))
            if matches!(submission.action, Action::SetOnDeck { .. } | Action::PlayCard { .. } | Action::OpenBuyRound)
    ) || matches!(input, Some(Input::OpenSeriesResult));
    let node = Node {
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        border: UiRect::all(px(scale)),
        ..node
    };
    let color = if primary { SELECTED } else { PANEL };
    let ink = if primary { controls::INK } else { PALE };
    if let Some(input) = input {
        let id = controls::button(root, name, words, input, color, node);
        root.commands()
            .entity(id)
            .insert((
                Region {
                    target: Target::new(view, Source::FieldControl(order)),
                    part: Part::Action,
                },
                Outline::new(px(2. * scale), px(2. * scale), Color::NONE),
                BorderColor::all(if primary { SELECTED } else { EDGE }),
            ))
            .with_children(|button| text(button, words, 16. * scale, ink));
    } else {
        let mut accessible = AccessibleNode::new(Role::Button);
        accessible.set_label(words);
        accessible.set_disabled();
        root.spawn((
            Node {
                border_radius: BorderRadius::all(px(5. * scale)),
                ..node
            },
            BackgroundColor(DISABLED),
            BorderColor::all(EDGE),
            AccessibilityNode::from(accessible),
            Pickable::IGNORE,
        ))
        .with_children(|button| text(button, words, 16. * scale, LABEL));
    }
}

fn table_readings(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    market: bool,
) {
    let s = layout.scale;
    let readings = if market {
        layout.buy_row_rail(477., 153.)
    } else {
        layout.readings()
    };
    panel(root, position(readings), s);
    root.spawn((
        position(Rect::from_corners(
            readings.min + Vec2::new(11., 13.) * s,
            Vec2::new(readings.max.x - 11. * s, readings.min.y + 56. * s),
        )),
        Pickable::IGNORE,
    ))
    .with_children(|root| {
        root.spawn((col(3. * s), Pickable::IGNORE))
            .with_children(|stats| {
                for roster in &view.rosters {
                    text(
                        stats,
                        format!(
                            "{}  {} hand   {} Lineup   {} On Deck",
                            roster.seat.abbreviation(),
                            roster.hand_count,
                            roster.lineup,
                            roster.on_deck_count
                        ),
                        if market { 10.5 * s } else { 12. * s },
                        LABEL,
                    );
                }
            });
    });
}

pub(super) fn nav(root: &mut ChildSpawnerCommands, layout: Layout, view: &Observation) {
    nav_at(root, view, |i| {
        if layout.opening {
            let s = layout.scale;
            let readings = layout.readings();
            let width = (readings.width() / s - 34.) / 2.;
            let min = readings.min
                + Vec2::new(
                    11. + (i % 2) as f32 * (width + 8.),
                    64. + (i / 2) as f32 * 37.,
                ) * s;
            (
                position(Rect::from_corners(min, min + Vec2::new(width, 31.) * s)),
                s,
            )
        } else {
            (
                layout.place(1128. + i as f32 * 189., 283., 180., 46.),
                layout.scale * 1.4,
            )
        }
    });
}

pub(super) fn nav_at(
    root: &mut ChildSpawnerCommands,
    view: &Observation,
    place: impl Fn(usize) -> (Node, f32),
) {
    for (i, (name, label, selection)) in [
        ("inspect-buy-row", "Buy Row", Selection::BuyRow),
        ("inspect-on-deck", "My On Deck", Selection::OnDeck),
        (
            "inspect-sf-dugout",
            "SF Dugout",
            Selection::Dugout(Seat::SanFrancisco),
        ),
        (
            "inspect-ny-dugout",
            "NY Dugout",
            Selection::Dugout(Seat::NewYork),
        ),
    ]
    .into_iter()
    // Once the World Series is over only the Dugouts are left to read.
    .filter(|(_, _, selection)| !view.series_over || matches!(selection, Selection::Dugout(_)))
    .enumerate()
    {
        let (node, scale) = place(i);
        button(
            root,
            view,
            2 + i as u8,
            Name::Component(name.into()),
            label,
            Some(Input::Inspect(selection)),
            node,
            scale,
        );
    }
}

fn draw_cards(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    prints: &Prints,
    market: bool,
) {
    if market {
        let (left, stride, first, second, width, height) = (58., 258., 97., 372., 195., 270.);
        for (i, offer) in view.offers.iter().enumerate() {
            let x = left + (i % 3) as f32 * stride;
            let y = if i < 3 { first } else { second };
            let face = layout.rect(x, y, width, height).inflate(2. * layout.scale);
            let Some(offer) = offer else {
                // The empty Free Agent Deck left this slot empty: a plain outline.
                root.spawn((
                    Node {
                        border: UiRect::all(px(2. * layout.scale)),
                        border_radius: BorderRadius::all(px(6. * layout.scale)),
                        ..position(face)
                    },
                    BorderColor::all(EDGE),
                    Pickable::IGNORE,
                ));
                continue;
            };
            hand::draw_face(
                root,
                layout.scale,
                face,
                offer.player,
                prints,
                Target::new(view, Source::Offer(offer.slot, offer.player.card)),
                Name::Component(format!("inspect-slot-{}", offer.slot)),
                format!(
                    "Inspect {}, ${}, slot {}",
                    offer.player.name, offer.cost, offer.slot
                ),
                false,
            );
            price(
                root,
                layout.price_badge(i % 3, i / 3),
                layout.scale,
                offer.cost,
            );
        }
    } else if let Some(hand) = &view.rosters[index(view.seat)].hand {
        let can_select = matches!(
            view.decision,
            Some(Decision::ArrangeOpening { .. } | Decision::PlayCard { .. })
        );
        for (i, &card) in hand.iter().enumerate() {
            let player = Player::describe(card).expect("opening player");
            hand::draw_face(
                root,
                layout.scale,
                layout.hand_face(i).inflate(2. * layout.scale),
                player,
                prints,
                Target::new(view, Source::Hand(i as u8, card)),
                Name::Component(format!("inspect-{}", card.identity)),
                format!(
                    "{} {}, position {}",
                    if can_select { "Select" } else { "Inspect" },
                    player.name,
                    i + 1
                ),
                can_select,
            );
        }
    }
}

fn price(root: &mut ChildSpawnerCommands, badge: Rect, s: f32, cost: u8) {
    root.spawn((
        Node {
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border_radius: BorderRadius::all(px(4. * s)),
            ..position(badge)
        },
        BackgroundColor(PRICE),
        Pickable::IGNORE,
    ))
    .with_children(|badge| text(badge, format!("${cost}"), 15. * s, SELECTED));
}

/// Draws the opening hand and its inspections. Later game-one positions (pinch
/// hit, extra inning, extra pair, runner choice) also draw their Buy Row, On Deck
/// and Dugout inspections here: see `reading` in `Layout::for_view`.
pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    visible: &VisiblePlayback<'_>,
    prints: &Prints,
    ui: &Interface,
) {
    let field = visible.field;
    let s = layout.scale;
    let market = ui.selection == Some(Selection::BuyRow);
    header(root, layout, view, visible, prints);
    table_readings(root, layout, view, market);
    let title = match ui.selection {
        Some(Selection::BuyRow) => "Buy Row".to_owned(),
        Some(Selection::Dugout(seat)) => format!("{} Dugout", seat.abbreviation()),
        Some(Selection::OnDeck) => "My On Deck".to_owned(),
        None if ui.pinch_card.is_some() => "Pinch hit".to_owned(),
        _ => prompt(view, field),
    };
    let (x, width) = if market {
        (24., 710.)
    } else {
        (layout.content_x(), layout.content_width())
    };
    label(root, layout.place(x, 63., width, 35.), title, 24. * s, PALE);
    if market {
        let deck = layout.buy_row_rail(70., 62.);
        panel(root, position(deck), s);
        let chrome = layout.chrome();
        let inset = deck.min.x / s + 17.;
        label(
            root,
            chrome.place(inset, 81., 215., 22.),
            "Free Agent Deck",
            17. * s,
            PALE,
        );
        label(
            root,
            chrome.place(inset, 105., 215., 18.),
            match view.free_agent_deck {
                0 => "Empty".to_owned(),
                count => format!("{count} cards"),
            },
            12. * s,
            LABEL,
        );
    } else {
        label(
            root,
            layout.place(19., 80., layout.park_column() + 2., 25.),
            crate::tabletop::harbor::NAME,
            16. * s,
            PALE,
        );
        root.spawn((
            Node {
                border: UiRect::all(px(s)),
                ..position(layout.stadium().inflate(s))
            },
            BorderColor::all(EDGE),
            Pickable::IGNORE,
        ));
        root.spawn((
            layout.place(layout.divider_x(), 66., 1., 564.),
            BackgroundColor(EDGE),
            Pickable::IGNORE,
        ));
    }

    root.spawn((
        Node {
            border: UiRect::top(px(s)),
            ..layout.chrome().place(0., 647., layout.span(), 73.)
        },
        BorderColor::all(EDGE),
        BackgroundColor(HEADER),
        Pickable::IGNORE,
    ));
    match ui.selection {
        Some(Selection::Dugout(seat)) => {
            let dugout = &view.rosters[index(seat)].dugout;
            if dugout.is_empty() {
                label(
                    root,
                    layout.place(layout.content_x(), 110., layout.content_width(), 48.),
                    "No players in the Dugout yet.",
                    16. * s,
                    LABEL,
                );
            }
            for (i, player) in dugout.iter().enumerate() {
                let face = dugout_face(layout, dugout.len(), i);
                root.spawn((position(face), Pickable::IGNORE))
                    .with_children(|picture_node| {
                        picture(
                            picture_node,
                            prints.front(player.card.identity),
                            face.width(),
                            face.height(),
                        )
                    });
            }
        }
        Some(Selection::OnDeck) => {
            if let Some(player) = on_deck_inspection(view, ui.selection) {
                let f = layout.face_scale();
                let face = layout.rect(layout.content_x(), 109., 260. * f, 361. * f);
                root.spawn((position(face), Pickable::IGNORE))
                    .with_children(|picture_node| {
                        picture(
                            picture_node,
                            prints.front(player.card.identity),
                            face.width(),
                            face.height(),
                        )
                    });
            } else {
                label(
                    root,
                    layout.place(layout.content_x(), 110., layout.content_width(), 48.),
                    "No player On Deck.",
                    16. * s,
                    LABEL,
                );
            }
        }
        None if let Some(target) = ui.pinch_card => {
            super::pinch_hit::draw(root, layout, view, prints, target)
        }
        _ => draw_cards(root, layout, view, prints, market),
    }

    if ui.selection.is_some() {
        button(
            root,
            view,
            6,
            Name::Component("close-inspection".into()),
            if field.runner_choice.is_some() {
                "Back to runners"
            } else if ui.pinch_card.is_some() {
                "Back to pinch hit"
            } else if field.glove_pending {
                "Back to Glove"
            } else if view.game_one_end
                == Some(baseball_highlights_unfolded::GameOneEnd::VisitorSave)
            {
                "Back to Save"
            } else if view.game_one_end.is_some()
                || (view.extra_commitments.is_some() && view.decision.is_none())
                || field.extra_pair.is_some()
            {
                "Back to field"
            } else {
                "Back to hand"
            },
            Some(Input::Close),
            layout
                .chrome()
                .place(layout.trailing(879.), 661., 184., 42.),
            s,
        );
    } else {
        nav(root, layout, view);
        let card = selected_card(view, ui.opening_card);
        let pinch_card = ui
            .opening_card
            .filter(|target| super::pinch_hit::options(view, *target).is_some());
        let action = match view.decision {
            Some(Decision::ArrangeOpening { .. }) => Some((
                "set-on-deck",
                "Set On Deck",
                card.map(|card| Action::SetOnDeck { card }),
            )),
            Some(Decision::PlayCard { .. }) => {
                Some(("play", "Play", card.map(|card| Action::PlayCard { card })))
            }
            _ => None,
        };
        if let Some((key, label, action)) = action.filter(|_| ui.pinch_card.is_none()) {
            button(
                root,
                view,
                0,
                Name::Choice(
                    card.map_or_else(|| key.into(), |card| format!("{key}-{}", card.identity)),
                ),
                label,
                action.map(|action| Input::Submit(view.submission(action))),
                layout
                    .chrome()
                    .place(layout.trailing(700.), 661., 167., 42.),
                s,
            );
        }
        if let Some(target) = pinch_card.filter(|_| ui.pinch_card.is_none()) {
            button(
                root,
                view,
                1,
                Name::Component("pinch-hit-options".into()),
                super::pinch_hit::LABEL,
                Some(Input::OpenPinchHit(target)),
                layout
                    .chrome()
                    .place(layout.trailing(879.), 661., 184., 42.),
                s,
            );
        }
        if matches!(view.decision, Some(Decision::ArrangeOpening { .. })) {
            button(
                root,
                view,
                1,
                Name::Choice("keep-six".into()),
                "Keep six",
                Some(Input::Submit(view.submission(Action::KeepSix))),
                layout
                    .chrome()
                    .place(layout.trailing(879.), 661., 184., 42.),
                s,
            );
        }
    }
    if let Some(error) = &ui.error {
        label(
            root,
            // The message ends where the footer actions begin.
            layout
                .chrome()
                .place(19., 664., layout.trailing(679.) - 19., 48.),
            error.as_str(),
            15. * s,
            SELECTED,
        );
    }
}

fn dugout_face(layout: Layout, count: usize, index: usize) -> Rect {
    if count <= 6 {
        return layout.hand_face(index);
    }
    let columns = if count <= 8 { 4 } else { 5 };
    let rows = count.div_ceil(columns);
    let gap = 14.;
    let available_w = layout.content_width() - gap * (columns - 1) as f32;
    let available_h = (630. - 109.) - gap * (rows - 1) as f32;
    let aspect = 174. / 242.;
    let width = (available_w / columns as f32).min((available_h / rows as f32) * aspect);
    let height = width / aspect;
    let col = (index % columns) as f32;
    let row = (index / columns) as f32;
    layout.rect(
        layout.content_x() + col * (width + gap),
        109. + row * (height + gap),
        width,
        height,
    )
}

pub(super) fn disclose(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    target: Target,
    player: Player,
    prints: &Prints,
) {
    let rows = if player.pinch_hitter { 2 } else { 1 };
    let scale = 0.9 * layout.scale;
    let frame = |node| {
        (
            card_help::frame(node, scale),
            BackgroundColor(controls::CREAM),
            BorderColor::all(card_help::BORDER),
            Pickable::IGNORE,
        )
    };
    match target.source {
        Source::Hand(index, _) => {
            root.spawn(frame(position(layout.hand_help(index, rows))))
                .with_children(|help| card_help::draw(help, prints, player, scale));
        }
        Source::Offer(slot, _) => {
            let (node, minimum) = layout.buy_row_help(slot, rows);
            root.spawn(frame(node))
                .with_children(|help| card_help::draw_fitted(help, prints, player, scale, minimum));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HOME_SIZE, PENNANT_GAP, PENNANT_SIZE, ROW_WIDTH, RUNS_SIZE, RunsEntry, runs_row,
        score_ribbon::header_runs_text,
    };
    use baseball_highlights_unfolded::Seat;

    /// Bevy's default Fira Mono advances each glyph 0.6 em.
    fn width(words: &str, size: f32) -> f32 {
        0.6 * size * words.chars().count() as f32
    }

    /// Lays the runs row out from x 288 as the header's flex row does, returning
    /// each entry's horizontal extent in design units.
    fn extents(home: Seat, runs: u16) -> Vec<(RunsEntry, f32, f32)> {
        let mut x = 288.;
        let mut placed = Vec::new();
        for (entry, gap) in runs_row(home) {
            let left = x + gap;
            let right = left
                + match entry {
                    RunsEntry::Runs(team) => width(&header_runs_text(team, runs), RUNS_SIZE),
                    RunsEntry::Home => PENNANT_SIZE + PENNANT_GAP + width("Home", HOME_SIZE),
                };
            placed.push((entry, left, right));
            x = right;
        }
        placed
    }

    #[test]
    fn the_home_marker_follows_its_club_clear_of_both_scores_at_any_score() {
        for home in [Seat::SanFrancisco, Seat::NewYork] {
            for runs in [0, 10, 16] {
                let row = extents(home, runs);
                let at = row.iter().position(|(entry, ..)| *entry == RunsEntry::Home);
                let at = at.expect("the row shows the Home marker");
                assert_eq!(row[at - 1].0, RunsEntry::Runs(home), "{home:?} {row:?}");
                assert!(row[at].1 - row[at - 1].2 >= 4., "{home:?} {runs} {row:?}");
                if let Some(next) = row.get(at + 1) {
                    assert!(next.1 - row[at].2 >= 12., "{home:?} {runs} {row:?}");
                }
                // The row stays inside its box, clear of the series wins.
                assert!(row[2].2 <= 288. + ROW_WIDTH, "{home:?} {runs} {row:?}");
            }
        }
    }

    #[test]
    fn single_digit_runs_keep_the_approved_and_measured_places() {
        let lefts = |home| extents(home, 0).iter().map(|e| e.1).collect::<Vec<_>>();
        // NY Home: the approved opening header.
        assert_eq!(lefts(Seat::NewYork), [288., 398., 460.]);
        // SF Home: the places measured natively on the first #97 candidate.
        let sf = lefts(Seat::SanFrancisco);
        assert_eq!(sf[..2], [288., 351.]);
        assert!((sf[2] - 420.).abs() < 0.5, "{sf:?}");
    }
}
