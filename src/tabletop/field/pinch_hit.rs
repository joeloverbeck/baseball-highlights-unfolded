//! The selected card and its two possible substitutes, beside the live field.

use super::{DIVIDER, Layout, PANEL, index, opening};
use crate::tabletop::{
    Prints,
    card_focus::{PinchFace, Source, Target},
    card_help,
    controls::{CREAM, FIELD_LABEL, GOLD, Input, Interface, picture, text},
};
use baseball_highlights_unfolded::{
    Action, Decision, Observation, PinchHitOptions, PinchHitSource, Player,
};
use bevy::{picking::prelude::Pickable, prelude::*};
use serde_json::{Value, json};
use unfolded_tabletop::seat::Name;

pub(in crate::tabletop) fn options(
    view: &Observation,
    target: Target,
) -> Option<(Player, PinchHitOptions)> {
    let Source::Hand(slot, card) = target.source else {
        return None;
    };
    let Some(Decision::PlayCard {
        hand,
        pinch_hit: Some(options),
    }) = &view.decision
    else {
        return None;
    };
    let player = *hand.get(usize::from(slot))?;
    (target.matches(view) && player.card == card && player.pinch_hitter)
        .then_some((player, *options))
}

pub(super) fn face(view: &Observation, ui: &Interface, target: Target) -> Option<Player> {
    let (outgoing, _) = options(view, ui.pinch_card?)?;
    let Source::PinchHitFace(role, card) = target.source else {
        return None;
    };
    let player = match role {
        PinchFace::Outgoing => outgoing,
        PinchFace::OnDeck => Player::describe(view.rosters[index(view.seat)].on_deck?)?,
    };
    (ui.selection.is_none() && target.matches(view) && player.card == card).then_some(player)
}

pub(in crate::tabletop) fn reading(
    view: &Observation,
    ui: &Interface,
    target: Option<Target>,
) -> Option<Value> {
    let player = face(view, ui, target?)?;
    Some(
        json!({"card": player.card, "name": player.name, "symbols": card_help::symbols(player).collect::<Vec<_>>() }),
    )
}

pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    prints: &Prints,
    target: Target,
) {
    let Some((outgoing, options)) = options(view, target) else {
        return;
    };
    let roster = &view.rosters[index(view.seat)];
    let on_deck = roster.on_deck.and_then(Player::describe);
    let s = layout.scale;
    let (left, top, stride, width, face_width, face_height, action_offset, type_scale) =
        if layout.opening {
            (339., 108., 242., 232., 174., 242., 303., 1.)
        } else {
            (1130., 345., 251., 242., 220., 306., 369., 1.4)
        };
    let action_height = 43. * type_scale;
    let card = outgoing.card;
    let submit = |action| Input::Submit(view.submission(action));
    let columns = [
        (
            "From your hand",
            Some((outgoing, PinchFace::Outgoing)),
            "play-normally",
            "Play normally",
            Some(submit(Action::PlayCard { card })),
        ),
        (
            "On Deck",
            on_deck.map(|player| (player, PinchFace::OnDeck)),
            "pinch-hit-on-deck",
            "Use On Deck",
            options.on_deck.then(|| {
                submit(Action::PinchHit {
                    card,
                    source: PinchHitSource::OnDeck,
                })
            }),
        ),
        (
            "Unseen Lineup",
            None,
            "pinch-hit-lineup",
            "Draw from Lineup",
            options.lineup.then(|| {
                submit(Action::PinchHit {
                    card,
                    source: PinchHitSource::Lineup,
                })
            }),
        ),
    ];
    for (slot, (heading, player, key, action_label, action)) in columns.into_iter().enumerate() {
        let x = left + slot as f32 * stride;
        let face = layout.rect(
            x + (width - face_width) / 2.,
            top + 44.,
            face_width,
            face_height,
        );
        root.spawn((
            Node {
                border: UiRect::top(px(3. * s)),
                ..layout.place(x, top, width, action_offset + action_height + 10.)
            },
            BackgroundColor(PANEL),
            BorderColor::all(if slot == 0 { GOLD } else { DIVIDER }),
            Pickable::IGNORE,
        ));
        root.spawn((
            layout.place(x + 10., top + 9., width - 20., 32.),
            Pickable::IGNORE,
        ))
        .with_children(|header| text(header, heading, 16. * type_scale * s, CREAM));
        if let Some((player, role)) = player {
            let key = match role {
                PinchFace::Outgoing => "inspect-pinch-outgoing",
                PinchFace::OnDeck => "inspect-pinch-on-deck",
            };
            super::hand::draw_face(
                root,
                s,
                face,
                player,
                prints,
                Target::new(view, Source::PinchHitFace(role, player.card)),
                Name::Component(key.into()),
                format!("Inspect {} ({heading})", player.name),
                false,
            );
        } else if slot == 2 && options.lineup {
            root.spawn((super::position(face), Pickable::IGNORE))
                .with_children(|back| {
                    picture(back, prints.back.clone(), face.width(), face.height());
                });
        } else {
            root.spawn((super::position(face), Pickable::IGNORE))
                .with_children(|empty| {
                    text(
                        empty,
                        if slot == 1 {
                            "No player On Deck"
                        } else {
                            "No player to draw"
                        },
                        15. * type_scale * s,
                        FIELD_LABEL,
                    );
                });
        }
        opening::button(
            root,
            view,
            7 + slot as u8,
            Name::Choice(key.into()),
            action_label,
            action,
            layout.place(x + 8., top + action_offset, width - 16., action_height),
            type_scale * s,
        );
    }
    let consequence = if roster.lineup == 0 && options.lineup {
        "Recycle the Dugout, draw, then discard the selected player."
    } else {
        "A substitution sends the selected player to the Dugout."
    };
    root.spawn((
        layout.place(
            left,
            top + action_offset + action_height + 13.,
            3. * stride - 10.,
            34.,
        ),
        Pickable::IGNORE,
    ))
    .with_children(|label| text(label, consequence, 15. * type_scale * s, FIELD_LABEL));
    let back_y = if layout.opening { 661. } else { 973. };
    opening::button(
        root,
        view,
        10,
        Name::Component("close-pinch-hit".into()),
        "Back to hand",
        Some(Input::ClosePinchHit),
        layout.place(left + 2. * stride + 6., back_y, width - 12., action_height),
        type_scale * s,
    );
}

pub(super) fn disclose(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    player: Player,
    prints: &Prints,
) {
    let (left, top, width, type_scale) = if layout.opening {
        (341., 510., 468., 1.)
    } else {
        (1132., 816., 666., 1.4)
    };
    let scale = layout.scale * type_scale;
    root.spawn((
        card_help::frame(
            layout.place(left, top, width, card_help::height(player, type_scale)),
            scale,
        ),
        BackgroundColor(CREAM),
        BorderColor::all(card_help::BORDER),
        Pickable::IGNORE,
    ))
    .with_children(|help| card_help::draw(help, prints, player, scale));
}
