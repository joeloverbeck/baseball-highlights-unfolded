//! The opening Player ticket and read-only views beside the live field.
use super::{DIVIDER, Layout, PANEL, club_name, hand, index, position};
use crate::tabletop::{
    Prints,
    card_focus::{self, Part, Region, Source, Target},
    card_help,
    controls::{self, CREAM, FIELD_LABEL, GOLD, INK, Input, Selection, col, picture, text},
};
use baseball_highlights_unfolded::{Action, Decision, FieldView, Observation, Player, Seat};
use bevy::{picking::prelude::Pickable, prelude::*};
use unfolded_tabletop::seat::Name;

const LEFT: f32 = 1130.;
const PANEL_WIDTH: f32 = 744.;
const CARD_Y: f32 = 279.;
const CARD_W: f32 = 114.;
const CARD_H: f32 = 158.;
const TICKET_Y: f32 = 505.;
const TICKET_H: f32 = 391.;
const TICKET_FACE_W: f32 = 266.;
const TICKET_TEXT_X: f32 = LEFT + TICKET_FACE_W + 10.;

pub(in crate::tabletop) fn on_opening_screen(view: &Observation) -> bool {
    view.field.is_some()
        && view.standing.is_some_and(|standing| standing.game == 1)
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

fn button(
    root: &mut ChildSpawnerCommands,
    view: &Observation,
    target: Source,
    name: Name,
    words: &str,
    input: Input,
    node: Node,
    scale: f32,
) {
    let id = controls::button(
        root,
        name,
        words,
        input,
        if matches!(target, Source::Hand(..)) {
            GOLD
        } else {
            CREAM
        },
        Node {
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..node
        },
    );
    root.commands()
        .entity(id)
        .insert((
            Region {
                target: Target::new(view, target),
                part: Part::Action,
            },
            Outline::new(px(4. * scale), px(2. * scale), Color::NONE),
        ))
        .with_children(|button| text(button, words, 25. * scale, INK));
}

fn table_readings(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    selection: Option<Selection>,
) {
    let s = layout.scale;
    for roster in &view.rosters {
        let x = 39. + index(roster.seat) as f32 * 528.;
        root.spawn((
            Node {
                padding: UiRect::all(px(16. * s)),
                ..layout.place(x, 775., 506., 147.)
            },
            BackgroundColor(PANEL),
            Pickable::IGNORE,
        ))
        .with_children(|panel| {
            panel.spawn(col(6. * s)).with_children(|stats| {
                text(
                    stats,
                    format!("{} / IN PLAY", roster.seat.abbreviation()),
                    23. * s,
                    FIELD_LABEL,
                );
                text(stats, "No play yet", 28. * s, CREAM);
                text(
                    stats,
                    format!(
                        "Hand {}   Lineup {}   On Deck {}",
                        roster.hand_count, roster.lineup, roster.on_deck_count
                    ),
                    22. * s,
                    FIELD_LABEL,
                );
            });
        });
    }
    if selection.is_some() {
        return;
    }
    for (order, name, words, choice) in [
        (1, "inspect-buy-row", "Inspect Buy Row", Selection::BuyRow),
        (
            2,
            "inspect-sf-dugout",
            "SF Dugout",
            Selection::Dugout(Seat::SanFrancisco),
        ),
        (
            3,
            "inspect-ny-dugout",
            "NY Dugout",
            Selection::Dugout(Seat::NewYork),
        ),
        (4, "inspect-on-deck", "My On Deck", Selection::OnDeck),
    ] {
        button(
            root,
            view,
            Source::OpeningControl(order),
            Name::Component(name.into()),
            words,
            Input::Inspect(choice),
            layout.place(39. + f32::from(order - 1) * 264., 946., 242., 60.),
            s,
        );
    }
}

fn card_rect(layout: Layout, index: usize) -> Rect {
    layout.rect(LEFT + index as f32 * 126., CARD_Y, CARD_W, CARD_H)
}

fn draw_hand(root: &mut ChildSpawnerCommands, layout: Layout, view: &Observation, prints: &Prints) {
    let hand = view.rosters[index(view.seat)]
        .hand
        .as_deref()
        .unwrap_or_default();
    for (index, &card) in hand.iter().enumerate() {
        let player = Player::describe(card).expect("original starter");
        hand::draw_face(
            root,
            layout,
            card_rect(layout, index),
            player,
            prints,
            Target::new(view, Source::Hand(index as u8, card)),
            Name::Component(format!("inspect-{}", card.identity)),
            format!("Inspect {}, position {}", player.name, index + 1),
        );
    }
}

fn draw_buy_row(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    prints: &Prints,
) {
    for (index, offer) in view.offers.iter().enumerate() {
        let rect = card_rect(layout, index);
        hand::draw_face(
            root,
            layout,
            rect,
            offer.player,
            prints,
            Target::new(view, Source::Offer(offer.slot, offer.player.card)),
            Name::Component(format!("inspect-slot-{}", offer.slot)),
            format!(
                "Inspect {}, ${}, slot {}",
                offer.player.name, offer.cost, offer.slot
            ),
        );
        let price = Rect::from_corners(
            rect.min.with_y(rect.max.y),
            rect.max + Vec2::Y * 38. * layout.scale,
        );
        label(
            root,
            position(price),
            format!("${}", offer.cost),
            25. * layout.scale,
            CREAM,
        );
    }
}

pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    field: &FieldView,
    prints: &Prints,
    selection: Option<Selection>,
    error: Option<&str>,
) {
    let s = layout.scale;
    table_readings(root, layout, view, selection);
    root.spawn((
        Node {
            border: UiRect::all(px(2. * s)),
            border_radius: BorderRadius::all(px(10. * s)),
            ..layout.place(1109., 130., 789., 910.)
        },
        BackgroundColor(PANEL),
        BorderColor::all(DIVIDER),
        Pickable::IGNORE,
    ));
    let (heading, detail) = match selection {
        Some(Selection::BuyRow) => (
            "Buy Row".into(),
            format!("{} in the Free Agent Deck", view.free_agent_deck),
        ),
        Some(Selection::Dugout(seat)) => (
            format!("{} Dugout", seat.abbreviation()),
            "No players in the Dugout yet.".into(),
        ),
        Some(Selection::OnDeck) => (
            "My On Deck".into(),
            if view.rosters[index(view.seat)].on_deck_count == 0 {
                "No player On Deck.".into()
            } else {
                "Only you can inspect this player.".into()
            },
        ),
        _ => (
            prompt(view, field),
            if matches!(view.decision, Some(Decision::ArrangeOpening { .. })) {
                "Keep all six, or set one aside face down and draw a replacement.".into()
            } else {
                "Your opening hand".into()
            },
        ),
    };
    label(
        root,
        layout.place(LEFT, 155., PANEL_WIDTH, 60.),
        heading,
        34. * s,
        CREAM,
    );
    label(
        root,
        layout.place(LEFT, 216., PANEL_WIDTH, 52.),
        detail,
        24. * s,
        FIELD_LABEL,
    );
    match selection {
        Some(Selection::BuyRow) => draw_buy_row(root, layout, view, prints),
        Some(Selection::OnDeck) => {
            if let Some(player) = on_deck_inspection(view, selection) {
                ticket(root, layout, prints, player);
            }
        }
        Some(_) => {}
        None => draw_hand(root, layout, view, prints),
    }
    if selection.is_some() {
        button(
            root,
            view,
            Source::OpeningControl(5),
            Name::Component("close-inspection".into()),
            "Back to hand",
            Input::Close,
            layout.place(LEFT, 930., 292., 64.),
            s,
        );
    } else if matches!(view.decision, Some(Decision::ArrangeOpening { .. })) {
        button(
            root,
            view,
            Source::OpeningControl(0),
            Name::Choice("keep-six".into()),
            "Keep six",
            Input::Submit(view.submission(Action::KeepSix)),
            layout.place(TICKET_TEXT_X, 907., 298., 64.),
            s,
        );
    }
    if let Some(error) = error {
        label(
            root,
            layout.place(LEFT, 998., PANEL_WIDTH, 34.),
            error,
            21. * s,
            GOLD,
        );
    }
}

fn ticket(root: &mut ChildSpawnerCommands, layout: Layout, prints: &Prints, player: Player) {
    let s = layout.scale;
    root.spawn((
        Node {
            padding: UiRect::all(px(12. * s)),
            align_items: AlignItems::Center,
            ..layout.place(LEFT, TICKET_Y, TICKET_FACE_W, TICKET_H)
        },
        BackgroundColor(CREAM),
        Pickable::IGNORE,
    ))
    .with_children(|face| {
        face.spawn(Node {
            align_items: AlignItems::Center,
            ..col(5. * s)
        })
        .with_children(|plate| {
            picture(
                plate,
                prints.front(player.card.identity),
                237. * s,
                329. * s,
            );
            text(plate, player.name, 23. * s, INK);
        });
    });
    let detail_width = PANEL_WIDTH - TICKET_FACE_W - 10.;
    root.spawn((
        Node {
            padding: UiRect::all(px(13. * s)),
            ..layout.place(TICKET_TEXT_X, TICKET_Y, detail_width, 123.)
        },
        BackgroundColor(CREAM),
        Pickable::IGNORE,
    ))
    .with_children(|details| {
        details.spawn(col(3. * s)).with_children(|lines| {
            if !player.immediate_action.is_empty() {
                text(lines, player.immediate_action, 26. * s, INK);
            }
            if !player.threatened_hits.is_empty() {
                text(lines, player.threatened_hits.join(" · "), 22. * s, INK);
            }
        });
    });
    let help = layout.place(
        TICKET_TEXT_X,
        TICKET_Y + 127.,
        detail_width,
        if player.pinch_hitter { 185. } else { 98. },
    );
    root.spawn((
        card_help::frame(help, s),
        BackgroundColor(CREAM),
        BorderColor::all(card_help::BORDER),
        Pickable::IGNORE,
    ))
    .with_children(|help| card_help::draw(help, prints, player, 1.42 * s));
}

pub(super) fn disclose(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    target: Target,
    player: Player,
    prints: &Prints,
) {
    let strip = layout.rect(
        LEFT,
        CARD_Y + CARD_H - 1.,
        PANEL_WIDTH,
        TICKET_Y - CARD_Y - CARD_H + TICKET_H + 1.,
    );
    card_focus::bridge(root, target, position(strip));
    ticket(root, layout, prints, player);

    if let Source::Hand(_, card) = target.source
        && matches!(view.decision, Some(Decision::ArrangeOpening { .. }))
    {
        let s = layout.scale;
        button(
            root,
            view,
            target.source,
            Name::Choice(format!("set-on-deck-{}", card.identity)),
            "Set On Deck",
            Input::Submit(view.submission(Action::SetOnDeck { card })),
            layout.place(TICKET_TEXT_X, 825., 298., 64.),
            s,
        );
    }
}
