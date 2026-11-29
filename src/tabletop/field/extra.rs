use super::{Layout, club_name, hand, index, opening, pinch_hit, prompt};
use crate::tabletop::{
    Prints,
    card_focus::{Source, Target},
    card_help,
    controls::{CREAM, FIELD_LABEL, GOLD, INK, Input, Interface, PAPER, picture, text},
};
use baseball_highlights_unfolded::{Action, Decision, FieldView, Observation, Player, Seat};
use bevy::{picking::prelude::Pickable, prelude::*};
use unfolded_tabletop::seat::Name;

pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    prints: &Prints,
    ui: &Interface,
    dealing: bool,
) {
    let s = layout.scale;
    let heading = if dealing {
        "Dealing extra-inning hands".into()
    } else if ui.pinch_card.is_some() {
        "Commit a pinch hitter".into()
    } else {
        prompt(view, game)
    };
    line(
        root,
        layout.place(1130., 163., 744., 62.),
        heading,
        34. * s,
        CREAM,
    );
    opening::nav(root, layout, view);
    if dealing {
        return;
    }
    let committed = view.extra_commitments.expect("extra-inning commitments");
    if let Some(target) = ui.pinch_card {
        pinch_hit::draw(root, layout, view, prints, target);
    } else if let Some(Decision::PlayCard { hand, .. }) = &view.decision {
        line(
            root,
            layout.place(1130., 226., 744., 42.),
            if committed.contains(&true) {
                "Your opponent has committed. The cards reveal together."
            } else {
                "Both choices stay sealed until the joint reveal."
            },
            22. * s,
            FIELD_LABEL,
        );
        ticket(root, layout, view, hand, prints, ui);
    } else {
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let y = 352. + index(seat) as f32 * 244.;
            let sealed = committed[index(seat)];
            root.spawn((
                layout.place(1130., y, 744., 230.),
                BackgroundColor(PAPER),
                Pickable::IGNORE,
            ));
            let status = if sealed {
                "Committed face down"
            } else {
                "Choosing"
            };
            line(
                root,
                layout.place(1280., y + 29., 564., 50.),
                format!("{} / {status}", club_name(seat)),
                28. * s,
                INK,
            );
            if sealed {
                root.spawn((layout.place(1160., y + 28., 95., 132.), Pickable::IGNORE))
                    .with_children(|face| picture(face, prints.back.clone(), 95. * s, 132. * s));
            }
        }
    }
    if let Some(error) = &ui.error {
        line(
            root,
            layout.place(1130., 1000., 744., 35.),
            error.as_str(),
            19. * s,
            GOLD,
        );
    }
}

fn ticket(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    held: &[Player],
    prints: &Prints,
    ui: &Interface,
) {
    let s = layout.scale;
    for (slot, &player) in held.iter().enumerate() {
        hand::draw_face(
            root,
            s,
            layout.rect(1130. + slot as f32 * 162., 352., 137., 190.),
            player,
            prints,
            Target::new(view, Source::Hand(slot as u8, player.card)),
            Name::Component(format!("inspect-{}", player.card.identity)),
            format!("Select {}, position {}", player.name, slot + 1),
            true,
        );
    }
    let selected = opening::selected_card(view, ui.opening_card);
    root.spawn((
        layout.place(1130., 570., 744., 399.),
        BackgroundColor(PAPER),
        Pickable::IGNORE,
    ));
    if let Some(player) = selected.and_then(Player::describe) {
        root.spawn((layout.place(1154., 594., 233., 324.), Pickable::IGNORE))
            .with_children(|face| {
                picture(face, prints.front(player.card.identity), 233. * s, 324. * s)
            });
        line(
            root,
            layout.place(1412., 600., 427., 72.),
            player.name,
            31. * s,
            INK,
        );
    } else {
        line(
            root,
            layout.place(1154., 597., 679., 50.),
            "Select a player to commit.",
            28. * s,
            INK,
        );
    }
    opening::button(
        root,
        view,
        0,
        Name::Choice(selected.map_or_else(
            || "commit-extra".into(),
            |card| format!("commit-extra-{}", card.identity),
        )),
        "Commit from hand",
        selected.map(|card| Input::Submit(view.submission(Action::PlayCard { card }))),
        layout.place(1412., 700., 427., 64.),
        1.4 * s,
    );
    if let Some(target) = ui
        .opening_card
        .filter(|target| pinch_hit::options(view, *target).is_some())
    {
        opening::button(
            root,
            view,
            1,
            Name::Component("pinch-hit-options".into()),
            "Pinch hit…",
            Some(Input::OpenPinchHit(target)),
            layout.place(1412., 784., 427., 64.),
            1.4 * s,
        );
    }
}

pub(super) fn disclose(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    player: Player,
    prints: &Prints,
) {
    let s = layout.scale;
    let height = card_help::height(player, 1.9);
    root.spawn((
        card_help::frame(layout.place(653., 235., 438., height), s),
        BackgroundColor(CREAM),
        BorderColor::all(card_help::BORDER),
        Pickable::IGNORE,
    ))
    .with_children(|help| card_help::draw(help, prints, player, 1.4 * s));
}

fn line(
    root: &mut ChildSpawnerCommands,
    node: Node,
    label: impl Into<String>,
    size: f32,
    color: Color,
) {
    root.spawn((node, Pickable::IGNORE))
        .with_children(|line| text(line, label, size, color));
}
