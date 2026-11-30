//! Interpret the marks on a displayed player face. The caller supplies any action.
use super::{
    Prints,
    controls::{INK, picture},
};
use baseball_highlights_unfolded::Player;
use bevy::{
    picking::prelude::Pickable,
    prelude::*,
    text::{FontWeight, LineHeight},
};
use serde::Serialize;

#[derive(Clone, Copy, Serialize)]
pub(super) struct Symbol {
    mark: &'static str,
    meaning: &'static str,
    #[serde(skip)]
    image: usize,
    #[serde(skip)]
    title: &'static str,
    #[serde(skip)]
    detail: &'static str,
}

const SLOW: Symbol = Symbol {
    mark: "S",
    meaning: "Slow runner. A runner already on base advances the hit distance when the path is clear.",
    image: 0,
    title: "Slow runner",
    detail: "From a base, advances the hit distance when the path is clear.",
};
const AVERAGE: Symbol = Symbol {
    mark: "A",
    meaning: "Average runner. A runner already on base advances the hit distance. A single brings this runner home from second.",
    image: 1,
    title: "Average runner",
    detail: "From a base, advances the hit distance. A single scores this runner from second.",
};
const FAST: Symbol = Symbol {
    mark: "F",
    meaning: "Fast runner. A runner already on base advances one extra base on a hit when the path is clear.",
    image: 2,
    title: "Fast runner",
    detail: "From a base, advances one extra base on a hit when the path is clear.",
};
const PINCH_HIT: Symbol = Symbol {
    mark: "PH",
    meaning: "Pinch hit. Discard this card from your hand to play your On Deck card or the unseen top of your Lineup.",
    image: 3,
    title: "Pinch hit",
    detail: "Discard this card from hand to play On Deck or the unseen top of your Lineup.",
};

pub(super) fn symbols(player: Player) -> impl Iterator<Item = Symbol> {
    let speed = match player.speed {
        "Slow" => SLOW,
        "Fast" => FAST,
        _ => AVERAGE,
    };
    [Some(speed), player.pinch_hitter.then_some(PINCH_HIT)]
        .into_iter()
        .flatten()
}

const PAPER: [Color; 2] = [Color::srgb_u8(248, 238, 217), Color::srgb_u8(237, 220, 186)];
const SYMBOL_WELL: [Color; 2] = [Color::srgb_u8(235, 219, 183), Color::srgb_u8(223, 200, 154)];
pub(super) const BORDER: Color = Color::srgb_u8(148, 121, 76);
const RULE: Color = Color::srgb_u8(185, 158, 108);
const FRAME_BORDER: f32 = 2.;
const ROW_PADDING: f32 = 2.;

/// The rule above each row after the first, before `scale`.
fn rule_width(index: usize) -> f32 {
    index as f32
}

pub(super) fn height(player: Player, scale: f32) -> f32 {
    if player.pinch_hitter {
        110. * scale
    } else {
        62. * scale
    }
}

pub(super) const COMPACT_ROW_HEIGHT: f32 = 30.;

pub(super) fn draw_compact(
    parent: &mut ChildSpawnerCommands,
    prints: &Prints,
    player: Player,
    scale: f32,
) {
    for (index, symbol) in symbols(player).enumerate() {
        parent
            .spawn((
                Node {
                    height: px(COMPACT_ROW_HEIGHT * scale),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    column_gap: px(8. * scale),
                    padding: UiRect::horizontal(px(8. * scale)),
                    border: UiRect::top(px(index as f32 * scale)),
                    ..default()
                },
                BackgroundColor(PAPER[index]),
                BorderColor::all(RULE),
                Pickable::IGNORE,
            ))
            .with_children(|row| {
                picture(
                    row,
                    prints.card_symbols[symbol.image].clone(),
                    18. * scale,
                    18. * scale,
                );
                row.spawn((
                    Text::new(symbol.title),
                    TextFont::from_font_size(13. * scale).with_font_weight(FontWeight::BOLD),
                    TextColor(INK),
                    Pickable::IGNORE,
                ));
                row.spawn((
                    Text::new(symbol.detail),
                    TextFont::from_font_size(11.5 * scale),
                    TextColor(INK),
                    Pickable::IGNORE,
                ));
            });
    }
}

pub(super) fn frame(node: Node, scale: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        border: UiRect::all(px(FRAME_BORDER * scale)),
        overflow: Overflow::clip(),
        ..node
    }
}

/// Rows sharing the frame's fixed height.
pub(super) fn draw(parent: &mut ChildSpawnerCommands, prints: &Prints, player: Player, scale: f32) {
    rows(parent, prints, player, scale, |_| (px(0.), px(0.)));
}

/// Rows for a frame of automatic height. While their explanations fit, the
/// rows divide `minimum`, the frame's height, exactly as `draw` divides a fixed
/// frame. A row whose explanation wraps further grows to hold it.
pub(super) fn draw_fitted(
    parent: &mut ChildSpawnerCommands,
    prints: &Prints,
    player: Player,
    scale: f32,
    minimum: f32,
) {
    // Each row starts from its padding and its rule, and the rest is shared.
    let count = symbols(player).count();
    let fixed = |index: usize| (2. * ROW_PADDING + rule_width(index)) * scale;
    let fixed_total = (0..count).map(fixed).sum::<f32>();
    let share = (minimum - 2. * FRAME_BORDER * scale - fixed_total) / count as f32;
    // A basis of 0 with an automatic minimum lets a row outgrow the frame, which
    // then clips it, so each row is sized from its content with the share as a floor.
    rows(parent, prints, player, scale, |index| {
        (Val::Auto, px(fixed(index) + share))
    });
}

fn rows(
    parent: &mut ChildSpawnerCommands,
    prints: &Prints,
    player: Player,
    scale: f32,
    size: impl Fn(usize) -> (Val, Val),
) {
    for (index, symbol) in symbols(player).enumerate() {
        let (flex_basis, min_height) = size(index);
        parent
            .spawn((
                Node {
                    flex_basis,
                    flex_grow: 1.,
                    min_height,
                    align_items: AlignItems::Center,
                    padding: UiRect::axes(px(8. * scale), px(ROW_PADDING * scale)),
                    column_gap: px(8. * scale),
                    border: UiRect::top(px(rule_width(index) * scale)),
                    ..default()
                },
                BackgroundColor(PAPER[index]),
                BorderColor::all(RULE),
                Pickable::IGNORE,
            ))
            .with_children(|line| {
                line.spawn((
                    Node {
                        width: px(38. * scale),
                        height: percent(87.),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        flex_shrink: 0.,
                        border_radius: BorderRadius::all(px(4. * scale)),
                        ..default()
                    },
                    BackgroundColor(SYMBOL_WELL[index]),
                    Pickable::IGNORE,
                ))
                .with_children(|well| {
                    picture(
                        well,
                        prints.card_symbols[symbol.image].clone(),
                        28. * scale,
                        28. * scale,
                    );
                });
                line.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.,
                    min_width: px(0.),
                    ..default()
                })
                .with_children(|copy| {
                    copy.spawn((
                        Text::new(symbol.title),
                        TextFont::from_font_size(15. * scale).with_font_weight(FontWeight::BOLD),
                        LineHeight::Px(17. * scale),
                        TextColor(INK),
                        Pickable::IGNORE,
                    ));
                    copy.spawn((
                        Text::new(symbol.detail),
                        TextFont::from_font_size(13. * scale),
                        LineHeight::Px(15. * scale),
                        TextColor(INK),
                        Pickable::IGNORE,
                    ));
                });
            });
    }
}
