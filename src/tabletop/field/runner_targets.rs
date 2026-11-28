//! Scorebook rows for the occupied opposing bases. The selection stays local
//! to the acting seat until the manager commits the whole subset.
use super::{BASES, Layout, index, opening};
use crate::tabletop::{
    Prints, Session,
    card_focus::{Part, Region, Source, Target},
    controls::{self, DARK, GOLD, INK, Input, Interface, PAPER, col, picture, text},
};
use baseball_highlights_unfolded::{
    Action, Decision, FieldView, Observation, Player, RunnerRemoval,
};
use bevy::{picking::prelude::Pickable, prelude::*};
use unfolded_tabletop::seat::Name;

#[derive(Clone, Copy)]
pub(in crate::tabletop) enum RowAction {
    Toggle(usize),
    Commit,
}

impl RowAction {
    // More than one activation can arrive between two draws of the board.
    // Resolve each against the current local selection, at the displayed revision.
    pub(in crate::tabletop) fn apply(
        self,
        revision: u64,
        session: &mut Session,
        ui: &mut Interface,
    ) {
        if session.game.revision() != revision || ui.selection.is_some() {
            return;
        }
        let view = session.game.observe(session.seat);
        let Some(Decision::RemoveRunners { effect, eligible }) = view.decision else {
            return;
        };
        match self {
            Self::Toggle(base) => {
                let selected = &mut ui.runner_bases;
                if eligible[base]
                    && (selected[base] || selected.iter().filter(|b| **b).count() < effect.limit())
                {
                    selected[base] = !selected[base];
                    ui.error = None;
                }
            }
            Self::Commit => {
                let submission = view.submission(Action::RemoveRunners {
                    bases: ui.runner_bases,
                });
                controls::submit(session, ui, submission);
            }
        }
    }
}

pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    effect: RunnerRemoval,
    prints: &Prints,
    ui: &Interface,
) {
    let s = layout.scale;
    let diamond = &game.diamonds[index(game.batting)];
    let eligible = effect.eligible(diamond);
    let acting = matches!(view.decision, Some(Decision::RemoveRunners { .. }));
    let bases = ui.runner_bases;
    let count = bases.iter().filter(|chosen| **chosen).count();
    if view.standing.is_some_and(|standing| standing.game == 1) {
        opening::nav(root, layout, view);
    }
    let instruction = match effect {
        RunnerRemoval::PickOff { count: 1 } => "Remove up to one opposing runner.".into(),
        RunnerRemoval::PickOff { count } => format!("Remove up to {count} opposing runners."),
        RunnerRemoval::DoublePlay => "Remove up to two Slow or Average opposing runners.".into(),
    };
    root.spawn((layout.place(1130., 352., 744., 58.), Pickable::IGNORE))
        .with_children(|panel| text(panel, instruction, 24. * s, controls::CREAM));
    for (slot, (base, runner)) in diamond
        .bases
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(i, r)| r.map(|runner| (i, runner)))
        .enumerate()
    {
        let player = Player::describe(runner.card).expect("public base runner");
        let selected = bases[base];
        let at_limit = count >= effect.limit();
        let status = if selected {
            "Selected"
        } else if !eligible[base] {
            "Ineligible"
        } else if at_limit {
            "Limit reached"
        } else {
            "Eligible"
        };
        let caption = format!(
            "{} base  /  {}  /  {status}",
            BASES[base],
            runner.speed.label()
        );
        let node = Node {
            align_items: AlignItems::Center,
            column_gap: px(22. * s),
            padding: UiRect::horizontal(px(18. * s)),
            border: UiRect::all(px(4. * s)),
            ..layout.place(1130., 425. + slot as f32 * 130., 744., 121.)
        };
        let color = if selected { GOLD } else { PAPER };
        let row = if acting && eligible[base] && (selected || !at_limit) {
            let row = controls::button(
                root,
                Name::Component(format!("runner-base-{}", base + 1)),
                format!("{caption} / {}", player.name),
                Input::RunnerTargets {
                    revision: view.revision,
                    action: RowAction::Toggle(base),
                },
                color,
                node,
            );
            root.commands().entity(row).insert((
                Region {
                    target: Target::new(view, Source::FieldControl(10 + slot as u8)),
                    part: Part::Action,
                },
                Outline::new(px(4. * s), px(2. * s), Color::NONE),
            ));
            row
        } else {
            root.spawn((node, BackgroundColor(color), Pickable::IGNORE))
                .id()
        };
        root.commands()
            .entity(row)
            .insert(BorderColor::all(if selected { DARK } else { PAPER }))
            .with_children(|row| {
                picture(row, prints.front(runner.card.identity), 70. * s, 97. * s);
                row.spawn((col(4. * s), Pickable::IGNORE))
                    .with_children(|labels| {
                        text(labels, caption, 24. * s, INK);
                        text(labels, player.name, 32. * s, INK);
                    });
            });
    }
    if acting {
        let label = match count {
            0 => "Keep all runners".into(),
            1 => "Remove one runner".into(),
            n => format!("Remove {n} runners"),
        };
        let commit = controls::button(
            root,
            Name::Choice("commit-runner-targets".into()),
            &label,
            Input::RunnerTargets {
                revision: view.revision,
                action: RowAction::Commit,
            },
            GOLD,
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..layout.place(1130., 844., 744., 80.)
            },
        );
        root.commands()
            .entity(commit)
            .insert((
                Region {
                    target: Target::new(view, Source::FieldControl(14)),
                    part: Part::Action,
                },
                Outline::new(px(4. * s), px(2. * s), Color::NONE),
            ))
            .with_children(|button| text(button, label, 32. * s, DARK));
    }
}
