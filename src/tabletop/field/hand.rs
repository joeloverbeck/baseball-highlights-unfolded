//! The acting manager's hand. Inspection and Play use the same physical card.
use super::{BACKGROUND, HELP_TOP, Layout, index as seat_index, opening, position};
use crate::tabletop::{
    Prints, Session,
    card_focus::{self, Interaction, Part, RailFace, Region, Source, Target},
    card_help,
    controls::{self, CREAM, GOLD, INK, Input, picture, text},
};
use baseball_highlights_unfolded::{Action, Decision, Observation, Player};
use bevy::{picking::prelude::Pickable, prelude::*};
use serde_json::{Value, json};
use unfolded_tabletop::seat::Name;

const WIDTH: f32 = 222.;
const HEIGHT: f32 = 309.;
const ROW_STRIDE: f32 = 375.;
const OUTLINE: f32 = 6.;
const CLEARANCE: f32 = 14.;
const PLAY_HEIGHT: f32 = 32.;
const FRAME: Color = Color::srgb_u8(81, 107, 101);
const FOCUS: Color = Color::srgb_u8(255, 242, 205);

fn player(target: Target, view: &Observation) -> Option<(u8, Player)> {
    let Source::Hand(index, card) = target.source else {
        return None;
    };
    let player = if opening::on_opening_screen(view) {
        let held = view.rosters[seat_index(view.seat)]
            .hand
            .as_ref()?
            .get(usize::from(index))?;
        Player::describe(*held)?
    } else if let Some(Decision::PlayCard { hand, .. }) = &view.decision {
        *hand.get(usize::from(index))?
    } else {
        return None;
    };
    (target.matches(view) && player.card == card).then_some((index, player))
}

pub(in crate::tabletop) fn reading(view: &Observation, target: Option<Target>) -> Option<Value> {
    let (index, player) = player(target?, view)?;
    Some(json!({
        "position": index + 1,
        "card": player.card,
        "name": player.name,
        "symbols": card_help::symbols(player).collect::<Vec<_>>(),
    }))
}

pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    scale: f32,
    view: &Observation,
    hand: &[Player],
    prints: &Prints,
) {
    let rows_below_first = hand.len().saturating_sub(1) / 3;
    root.spawn((
        Node {
            height: px((HEIGHT + rows_below_first as f32 * ROW_STRIDE) * scale),
            ..default()
        },
        Pickable::IGNORE,
    ))
    .with_children(|grid| {
        for (index, &player) in hand.iter().enumerate() {
            let top_left = Vec2::new((index % 3) as f32 * 252., (index / 3) as f32 * ROW_STRIDE);
            let face = Rect::from_corners(
                top_left * scale,
                (top_left + Vec2::new(WIDTH, HEIGHT)) * scale,
            );
            draw_face(
                grid,
                scale,
                face,
                player,
                prints,
                Target::new(view, Source::Hand(index as u8, player.card)),
                Name::Component(format!("inspect-{}", player.card.identity)),
                format!("Inspect {}, position {}", player.name, index + 1),
                false,
            );
        }
    });
}

pub(super) fn draw_face(
    root: &mut ChildSpawnerCommands,
    scale: f32,
    face: Rect,
    player: Player,
    prints: &Prints,
    target: Target,
    name: Name,
    label: String,
    can_select: bool,
) {
    let s = scale;
    let region = Region {
        target,
        part: Part::Face,
    };
    // The read-only desk puts the price beside the face. Keep its hover
    // outline inside the card frame so it has its own space.
    let (outline_width, outline_offset) = if matches!(target.source, Source::Offer(..)) {
        (3. * s, -3. * s)
    } else {
        (4. * s, 2. * s)
    };
    let frame = if matches!(target.source, Source::RailFace(RailFace::Outgoing, _)) {
        opening::SELECTED
    } else {
        FRAME
    };
    let button = controls::button(
        root,
        name,
        label,
        if can_select {
            Input::SelectOpeningCard(region)
        } else {
            Input::ReadCard(region)
        },
        BACKGROUND,
        Node {
            border: UiRect::all(px(2. * s)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..position(face)
        },
    );
    root.commands()
        .entity(button)
        .insert((
            region,
            BorderColor::all(frame),
            Outline::new(px(outline_width), px(outline_offset), Color::NONE),
        ))
        .with_children(|button| {
            picture(
                button,
                prints.front(player.card.identity),
                face.width() - 4. * s,
                face.height() - 4. * s,
            );
        });
}

#[derive(Component)]
pub(in crate::tabletop) struct Disclosure;

#[derive(Component)]
pub(in crate::tabletop) struct PlayButton;

fn disclose(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    target: Target,
    face: Rect,
    player: Player,
    prints: &Prints,
) {
    let s = layout.scale;
    let can_pinch_hit = super::pinch_hit::options(view, target).is_some();
    let gap = (OUTLINE + CLEARANCE) * s;
    let play_top = face.max.y + gap;
    let height = card_help::height(player, 1.9);
    let help = layout.rect(653., HELP_TOP, 464., height);
    // Use the gaps beside and beneath the hand to connect to the reading
    // without covering a base or intercepting another player's card.
    let overlap = 1.;
    let hand_edge = layout.rect(1130., 0., 0., 0.).min.x;
    for rect in [
        Rect::from_corners(
            face.min.with_y(face.max.y - overlap),
            face.max.with_y(play_top + overlap),
        ),
        Rect::from_corners(
            Vec2::new(help.max.x - overlap, face.max.y + OUTLINE * s),
            Vec2::new(face.min.x + overlap, play_top + overlap),
        ),
        Rect::from_corners(
            Vec2::new(help.max.x - overlap, help.min.y),
            Vec2::new(hand_edge + overlap, play_top + overlap),
        ),
    ] {
        card_focus::bridge(root, target, position(rect));
    }
    let region = Region {
        target,
        part: Part::Help,
    };
    let read = controls::button(
        root,
        Name::Component(format!("hand-help-{}", player.card.identity)),
        format!("{}'s card symbols", player.name),
        Input::ReadCard(region),
        CREAM,
        card_help::frame(position(help), s),
    );
    root.commands()
        .entity(read)
        .insert((
            region,
            BorderColor::all(card_help::BORDER),
            Outline::new(px(3. * s), px(0.), Color::NONE),
        ))
        .with_children(|help| card_help::draw(help, prints, player, 1.45 * s));

    let play = controls::button(
        root,
        Name::Choice(format!("play-{}", player.card.identity)),
        format!("Play {}", player.name),
        Input::Submit(view.submission(Action::PlayCard { card: player.card })),
        GOLD,
        Node {
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border: UiRect::all(px(3. * s)),
            ..position(Rect::from_corners(
                face.min.with_y(play_top),
                face.max
                    .with_x(if can_pinch_hit {
                        face.min.x + face.width() * 0.60
                    } else {
                        face.max.x
                    })
                    .with_y(play_top + PLAY_HEIGHT * s),
            ))
        },
    );
    root.commands()
        .entity(play)
        .insert((
            Region {
                target,
                part: Part::Action,
            },
            PlayButton,
            BorderColor::all(GOLD),
        ))
        .with_children(|play| text(play, "Play", 23. * s, INK));

    if can_pinch_hit {
        let alternative = controls::button(
            root,
            Name::Component("pinch-hit-options".into()),
            super::pinch_hit::LABEL,
            Input::OpenPinchHit(target),
            GOLD,
            Node {
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(px(3. * s)),
                ..position(Rect::from_corners(
                    Vec2::new(face.min.x + face.width() * 0.63, play_top),
                    face.max.with_y(play_top + PLAY_HEIGHT * s),
                ))
            },
        );
        root.commands()
            .entity(alternative)
            .insert((
                Region {
                    target,
                    part: Part::Alternative,
                },
                PlayButton,
                BorderColor::all(GOLD),
            ))
            .with_children(|button| text(button, super::pinch_hit::SHORT_LABEL, 23. * s, INK));
    }
}

pub(in crate::tabletop) fn present(
    mut commands: Commands,
    layout: Query<(Entity, &Layout)>,
    interaction: Res<Interaction>,
    session: Res<Session>,
    ui: Res<controls::Interface>,
    prints: Res<Prints>,
    mut existing: Query<(&Region, &ComputedNode, &UiGlobalTransform, &mut Outline)>,
    mut play_buttons: Query<(&Region, &mut BorderColor), With<PlayButton>>,
    disclosures: Query<Entity, With<Disclosure>>,
    mut shown: Local<Option<(Entity, Target, Option<Rect>)>>,
) {
    let board = layout.single().ok();
    let opening = board.is_some_and(|(_, layout)| layout.opening);
    let visible = interaction.visible().filter(|target| match target.source {
        Source::Hand(..) => ui.selection.is_none() && ui.pinch_card.is_none(),
        Source::RailFace(..) => ui.selection.is_none(),
        Source::Offer(..) => opening && ui.selection == Some(controls::Selection::BuyRow),
        _ => false,
    });
    let next = board.zip(visible).and_then(|((entity, layout), target)| {
        let face = if !layout.opening && !layout.extra && matches!(target.source, Source::Hand(..))
        {
            let (_, node, transform, _) = existing.iter().find(|(region, node, _, _)| {
                region.target == target && region.part == Part::Face && !node.is_empty()
            })?;
            let scale = node.inverse_scale_factor;
            Some(Rect::from_center_size(
                transform.translation * scale,
                node.size() * scale,
            ))
        } else {
            None
        };
        Some((entity, target, face))
    });
    if *shown != next {
        *shown = next;
        for entity in &disclosures {
            commands.entity(entity).despawn();
        }
        if let Some((root, target, face)) = next
            && let Ok((_, layout)) = layout.get(root)
        {
            let view = session.game.observe(session.seat);
            let focused = match target.source {
                Source::Offer(..) => target.offer(&view).map(|offer| offer.player),
                Source::RailFace(..) => super::pinch_hit::face(&view, &ui, target),
                _ => player(target, &view).map(|(_, player)| player),
            };
            if let Some(player) = focused {
                commands.entity(root).with_children(|root| {
                    root.spawn((
                        Disclosure,
                        Node {
                            position_type: PositionType::Absolute,
                            width: percent(100.),
                            height: percent(100.),
                            ..default()
                        },
                        ZIndex(2),
                        Pickable::IGNORE,
                    ))
                    .with_children(|layer| {
                        if let Source::RailFace(role, _) = target.source {
                            super::pinch_hit::disclose(layer, *layout, player, &prints, role);
                        } else if layout.opening {
                            opening::disclose(layer, *layout, target, player, &prints);
                        } else if view.extra_commitments.is_some() {
                            super::extra::disclose(layer, *layout, player, &prints);
                        } else if let Some(face) = face {
                            disclose(layer, *layout, &view, target, face, player, &prints);
                        }
                    });
                });
            }
        }
    }
    for (region, _, _, outline) in &mut existing {
        if matches!(
            region.target.source,
            Source::Hand(..) | Source::FieldControl(_) | Source::RailFace(..)
        ) || (opening && matches!(region.target.source, Source::Offer(..)))
        {
            let opening_selected =
                region.part == Part::Face && Some(region.target) == ui.opening_card;
            let pinch_selected = matches!(
                region.target.source,
                Source::RailFace(RailFace::Outgoing, _)
            );
            let color = if opening_selected {
                opening::SELECTED
            } else if interaction.keyboard_focus() == Some(*region) {
                FOCUS
            } else if pinch_selected {
                opening::SELECTED
            } else if region.part == Part::Face && Some(region.target) == visible {
                if opening { opening::POINTED } else { GOLD }
            } else {
                Color::NONE
            };
            outline
                .map_unchanged(|outline| &mut outline.color)
                .set_if_neq(color);
        }
    }
    for (region, mut border) in &mut play_buttons {
        let color = if interaction.keyboard_focus() == Some(*region) {
            FOCUS
        } else {
            GOLD
        };
        border.set_if_neq(BorderColor::all(color));
    }
}
