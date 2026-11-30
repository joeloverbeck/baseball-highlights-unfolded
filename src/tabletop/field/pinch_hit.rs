//! The Dugout rail for pinch hitting and the Visitor Save.

use super::{DIVIDER, Layout, PANEL, index, opening};
use crate::tabletop::{
    Prints,
    card_focus::{RailFace, Source, Target},
    card_help,
    controls::{CREAM, FIELD_LABEL, GOLD, Input, Interface, picture, text},
};
use baseball_highlights_unfolded::{
    Action, Decision, Observation, Player, ResponseSource, ResponseSources,
};
use bevy::{picking::prelude::Pickable, prelude::*};
use serde_json::{Value, json};
use unfolded_tabletop::seat::Name;

pub(super) const LABEL: &str = "Pinch hit";
pub(super) const SHORT_LABEL: &str = "PH";
const DECLINE_SAVE_TEXT: &str = "Let Home's remaining hits resolve.";

pub(in crate::tabletop) fn options(
    view: &Observation,
    target: Target,
) -> Option<(Player, ResponseSources)> {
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
    let Source::RailFace(role, card) = target.source else {
        return None;
    };
    let player = match role {
        RailFace::Outgoing => options(view, ui.pinch_card?)?.0,
        RailFace::OnDeck => {
            options(view, ui.pinch_card?)?;
            Player::describe(view.rosters[index(view.seat)].on_deck?)?
        }
        RailFace::SaveOnDeck if matches!(view.decision, Some(Decision::VisitorSave { .. })) => {
            Player::describe(view.rosters[index(view.seat)].on_deck?)?
        }
        RailFace::SaveOnDeck => return None,
        RailFace::CleanupOnDeck => {
            let Some(Decision::PlaceOnDeck { card }) = view.decision else {
                return None;
            };
            Player::describe(card)?
        }
    };
    (ui.selection.is_none() && target.matches(view) && player.card == card).then_some(player)
}

enum Face {
    Player(Player, RailFace),
    Back,
    Text(&'static str),
}

fn lineup_face(available: bool) -> Face {
    if available {
        Face::Back
    } else {
        Face::Text("No player to draw")
    }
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
    let card = outgoing.card;
    let submit = |action| Input::Submit(view.submission(action));
    let columns = [
        (
            "From your hand",
            Face::Player(outgoing, RailFace::Outgoing),
            "play-normally",
            if view.extra_commitments.is_some() {
                "Commit from hand"
            } else {
                "Play normally"
            },
            Some(submit(Action::PlayCard { card })),
        ),
        (
            "On Deck",
            on_deck.map_or(Face::Text("No player On Deck"), |player| {
                Face::Player(player, RailFace::OnDeck)
            }),
            "pinch-hit-on-deck",
            "Use On Deck",
            options.on_deck.then(|| {
                submit(Action::PinchHit {
                    card,
                    source: ResponseSource::OnDeck,
                })
            }),
        ),
        (
            "Unseen Lineup",
            lineup_face(options.lineup),
            "pinch-hit-lineup",
            "Draw from Lineup",
            options.lineup.then(|| {
                submit(Action::PinchHit {
                    card,
                    source: ResponseSource::Lineup,
                })
            }),
        ),
    ];
    let consequence = if view.extra_commitments.is_some() {
        "Both choices stay sealed until the joint reveal."
    } else if roster.lineup == 0 && options.lineup {
        "Recycle the Dugout, draw, then discard the selected player."
    } else {
        "A substitution sends the selected player to the Dugout."
    };
    draw_rail(root, layout, view, prints, columns, consequence, true);
}

pub(super) fn draw_save(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    prints: &Prints,
    options: ResponseSources,
) {
    let on_deck = view.rosters[index(view.seat)]
        .on_deck
        .and_then(Player::describe);
    let submit = |action| Input::Submit(view.submission(action));
    let columns = [
        (
            "On Deck",
            on_deck.map_or(Face::Text("No player On Deck"), |player| {
                Face::Player(player, RailFace::SaveOnDeck)
            }),
            "visitor-save-on-deck",
            "Use On Deck",
            options.on_deck.then(|| {
                submit(Action::PlayVisitorSave {
                    source: ResponseSource::OnDeck,
                })
            }),
        ),
        (
            "Unseen Lineup",
            lineup_face(options.lineup),
            "visitor-save-lineup",
            "Draw from Lineup",
            options.lineup.then(|| {
                submit(Action::PlayVisitorSave {
                    source: ResponseSource::Lineup,
                })
            }),
        ),
        (
            "Decline",
            Face::Text(DECLINE_SAVE_TEXT),
            "decline-visitor-save",
            "Decline Save",
            Some(submit(Action::DeclineVisitorSave)),
        ),
    ];
    draw_rail(
        root,
        layout,
        view,
        prints,
        columns,
        "A Save card goes to the Dugout and earns $0.",
        false,
    );
}

fn draw_rail(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    prints: &Prints,
    columns: [(&str, Face, &str, &str, Option<Input>); 3],
    consequence: &str,
    back_to_hand: bool,
) {
    let s = layout.scale;
    let (left, top, stride, width, face_width, face_height, action_offset, type_scale) =
        if layout.opening {
            // Beside a widened park the columns narrow; faces keep the hand's size.
            let rail = layout.rail();
            let face_height = rail.face * 242. / 174.;
            (
                rail.left,
                108.,
                rail.column + 10.,
                rail.column,
                rail.face,
                face_height,
                61. + face_height,
                1.,
            )
        } else {
            (1130., 345., 251., 242., 220., 306., 369., 1.4)
        };
    let action_height = 43. * type_scale;
    for (slot, (heading, display, key, action_label, action)) in columns.into_iter().enumerate() {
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
        if let Face::Player(player, role) = display {
            super::hand::draw_face(
                root,
                s,
                face,
                player,
                prints,
                Target::new(view, Source::RailFace(role, player.card)),
                role.component(),
                format!("Inspect {} ({heading})", player.name),
                false,
            );
        } else if matches!(display, Face::Back) {
            root.spawn((super::position(face), Pickable::IGNORE))
                .with_children(|back| {
                    picture(back, prints.back.clone(), face.width(), face.height());
                });
        } else if let Face::Text(message) = display {
            root.spawn((super::position(face), Pickable::IGNORE))
                .with_children(|empty| {
                    text(empty, message, 15. * type_scale * s, FIELD_LABEL);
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
    if back_to_hand {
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
}

pub(super) fn disclose(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    player: Player,
    prints: &Prints,
    role: RailFace,
) {
    let (left, top, width, type_scale) = if layout.opening {
        let rail = layout.rail();
        (
            rail.left + 2.,
            510.,
            468.0_f32.min(3. * rail.column + 18.),
            1.,
        )
    } else if role == RailFace::CleanupOnDeck {
        (1416., 823., 435., 1.4)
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

#[cfg(test)]
mod tests {
    use super::{DECLINE_SAVE_TEXT, LABEL, SHORT_LABEL};
    use skrifa::{FontRef, MetadataProvider};

    #[test]
    fn decision_labels_have_glyphs_in_the_bundled_font() {
        let font = FontRef::new(bevy::text::DEFAULT_FONT_DATA).unwrap();
        let glyphs = font.charmap();
        for label in [LABEL, SHORT_LABEL, DECLINE_SAVE_TEXT] {
            for character in label.chars() {
                assert!(
                    glyphs.map(character).is_some(),
                    "{label:?} has no glyph for {character:?}"
                );
            }
        }
    }
}
