//! Joint pointer and keyboard focus for an actionable face and its disclosure.
use super::{
    Session,
    controls::{self, Input, Interface, Selection},
    field, market, press_box, revenue, world_series,
};
use baseball_highlights_unfolded::{Card, HitBox, Observation, Seat};
use bevy::{
    input::keyboard::{Key, KeyboardFocusLost, KeyboardInput},
    picking::{
        hover::{HoverMap, Hovered},
        pointer::PointerId,
        prelude::Pickable,
    },
    prelude::*,
    window::PrimaryWindow,
};
use std::time::Duration;
use unfolded_hover::Hover;
use unfolded_tabletop::seat;

const DWELL: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RailFace {
    Outgoing,
    OnDeck,
    SaveOnDeck,
    CleanupOnDeck,
}

impl RailFace {
    pub(super) fn component(self) -> seat::Name {
        seat::Name::Component(
            match self {
                Self::Outgoing => "inspect-pinch-outgoing",
                Self::OnDeck => "inspect-pinch-on-deck",
                Self::SaveOnDeck => "inspect-save-on-deck",
                Self::CleanupOnDeck => "inspect-unused-on-deck",
            }
            .into(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Hand(u8, Card),
    InPlay(u8, Card),
    GloveFace(u8, Card),
    ThreatDisc(Seat, HitBox),
    RailFace(RailFace, Card),
    GloveBox(HitBox),
    UseGlove,
    Offer(u8, Card),
    Finish,
    FieldControl(u8),
    Contribution(u8, Card),
    RunnerPin(Seat, u8, Card),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Target {
    revision: u64,
    seat: Seat,
    pub(super) source: Source,
}

impl Target {
    pub(super) fn new(view: &Observation, source: Source) -> Self {
        Self {
            revision: view.revision,
            seat: view.seat,
            source,
        }
    }

    pub(super) fn matches(self, view: &Observation) -> bool {
        self == Self::new(view, self.source)
    }

    fn order(self) -> (u8, u8) {
        match self.source {
            Source::Hand(index, _) | Source::InPlay(index, _) | Source::Contribution(index, _) => {
                (0, index)
            }
            Source::RailFace(face, _) => (0, face as u8),
            Source::Offer(slot, _) | Source::GloveFace(slot, _) => (1, slot),
            Source::ThreatDisc(seat, hit_box) => {
                let side = match seat {
                    Seat::SanFrancisco => 0,
                    Seat::NewYork => 1,
                };
                (1, 10 + side * 4 + hit_box.number)
            }
            Source::RunnerPin(seat, base, _) => {
                (1, 30 + base * 2 + u8::from(seat == Seat::NewYork))
            }
            Source::GloveBox(hit_box) => (2, hit_box.number),
            Source::Finish | Source::UseGlove => (3, 0),
            Source::FieldControl(index) => (3, index),
        }
    }

    fn has_help(self) -> bool {
        !matches!(
            self.source,
            Source::Finish | Source::GloveBox(_) | Source::UseGlove | Source::FieldControl(_)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Part {
    Face,
    Help,
    Action,
    Alternative,
    Gap,
}

#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub(super) struct Region {
    pub(super) target: Target,
    pub(super) part: Part,
}

#[derive(Resource, Default)]
pub(super) struct Interaction {
    hover: Hover<Target>,
    focus: Option<Region>,
    cursor: Option<Vec2>,
    pointer_ready: bool,
    keyboard: bool,
    clicked: Option<Region>,
    revision: Option<u64>,
}

impl Interaction {
    pub(super) fn clear_disclosure(&mut self) {
        self.hover.dismiss();
        self.focus = None;
        self.clicked = None;
    }

    pub(super) fn click(&mut self, region: Region) {
        self.clicked = Some(region);
    }

    pub(super) fn focus_accessible(&mut self, region: Region) {
        self.clicked = None;
        self.focus = Some(region);
        self.keyboard = true;
    }

    pub(super) fn waiting(&self) -> bool {
        self.hover.waiting()
    }

    pub(super) fn focus(&self) -> Option<Region> {
        self.focus
    }

    pub(super) fn keyboard_focus(&self) -> Option<Region> {
        self.focus.filter(|_| self.keyboard)
    }

    pub(super) fn visible(&self) -> Option<Target> {
        self.hover.visible().copied()
    }
}

pub(super) static KEYS: [seat::SeatKey; 5] = [
    key("Tab", KeyCode::Tab, Key::Tab, false),
    // The seat protocol sends one key. This logical key represents reverse Tab;
    // the desktop path receives a physical Tab with Shift held.
    key("Shift+Tab", KeyCode::Tab, Key::NavigatePrevious, false),
    key("Escape", KeyCode::Escape, Key::Escape, false),
    key("Enter", KeyCode::Enter, Key::Enter, true),
    key("Space", KeyCode::Space, Key::Space, false),
];

const fn key(name: &'static str, code: KeyCode, logical: Key, commits: bool) -> seat::SeatKey {
    seat::SeatKey {
        name,
        code,
        logical: seat::Logical::Named(logical),
        commits,
    }
}

fn move_focus(
    interaction: &mut Interaction,
    controls: &Query<(&Region, &Hovered, Option<&controls::Control>)>,
    shows_stadium: bool,
    reverse: bool,
) {
    let mut order: Vec<_> = controls
        .iter()
        .filter_map(|(region, _, control)| {
            (control.is_some()
                && (shows_stadium || !matches!(region.target.source, Source::RunnerPin(..))))
            .then_some(*region)
        })
        .collect();
    order.sort_by_key(|region| (region.target.order(), region.part));
    if reverse {
        order.reverse();
    }
    interaction.focus = interaction
        .focus
        .and_then(|focus| order.iter().position(|region| *region == focus))
        .and_then(|index| order.get(index + 1).copied())
        .or_else(|| order.first().copied());
    interaction.keyboard = true;
}

fn hovered_runner_pin(
    hover_map: Option<&HoverMap>,
    parents: &Query<&ChildOf>,
    regions: &Query<(&Region, &Hovered, Option<&controls::Control>)>,
    revision: u64,
) -> Option<Region> {
    if let Some(region) = regions.iter().find_map(|(region, hovered, _)| {
        (matches!(region.target.source, Source::RunnerPin(..))
            && region.target.revision == revision
            && hovered.get())
        .then_some(*region)
    }) {
        return Some(region);
    }
    let hits = hover_map?.get(&PointerId::Mouse)?;
    let mut ordered: Vec<_> = hits.iter().collect();
    ordered.sort_by(|(_, a), (_, b)| a.depth.total_cmp(&b.depth));
    for (&entity, _) in ordered {
        let mut cursor = Some(entity);
        while let Some(node) = cursor {
            if let Ok((region, _, _)) = regions.get(node)
                && matches!(region.target.source, Source::RunnerPin(..))
                && region.target.revision == revision
            {
                return Some(*region);
            }
            cursor = parents.get(node).ok().map(ChildOf::parent);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub(super) fn interact(
    session: ResMut<Session>,
    mut ui: ResMut<Interface>,
    mut interaction: ResMut<Interaction>,
    press_box_ui: Option<Res<press_box::PressBoxUi>>,
    time: Res<Time>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut shifts: Local<[bool; 2]>,
    mut keys: MessageReader<KeyboardInput>,
    mut focus_lost: MessageReader<KeyboardFocusLost>,
    mut exit: MessageWriter<AppExit>,
    hover_map: Option<Res<HoverMap>>,
    parents: Query<&ChildOf>,
    ui_nodes: Query<(), With<Node>>,
    layout: Query<
        (Option<&field::Layout>, Has<world_series::Page>),
        Or<(
            With<market::Layout>,
            With<field::Layout>,
            With<revenue::OrderPage>,
            With<world_series::Page>,
        )>,
    >,
    regions: Query<(&Region, &Hovered, Option<&controls::Control>)>,
) {
    let mut session = session;
    let board = layout.single();
    // Also true for the read-only readings of later decisions (`field::Layout`).
    let opening_desk = board
        .as_ref()
        .is_ok_and(|(field, _)| field.is_some_and(|layout| layout.opening));
    let shows_stadium = board
        .as_ref()
        .is_ok_and(|(field, _)| field.is_some_and(|layout| layout.shows_stadium(&ui)));
    // The World Series result keeps its keys while a Dugout is open, to close it.
    let series_result = board.as_ref().is_ok_and(|(_, page)| *page);
    let closes_inspection = opening_desk || series_result;
    let active = board.is_ok() && (closes_inspection || ui.selection.is_none());
    let revision = session.game.revision();
    let shown_revision = active.then_some(revision);
    if interaction.revision != shown_revision {
        *interaction = Interaction {
            cursor: window.cursor_position(),
            pointer_ready: interaction.revision.is_none(),
            revision: shown_revision,
            ..default()
        };
    }
    if let Some(focus) = interaction.focus
        && matches!(focus.target.source, Source::RunnerPin(..))
        && (!shows_stadium || !regions.iter().any(|(region, _, _)| *region == focus))
    {
        interaction.focus = None;
        interaction.hover.dismiss();
    }
    if !focus_lost.is_empty() {
        focus_lost.clear();
        *shifts = [false; 2];
    }

    let cursor = window.cursor_position();
    if cursor != interaction.cursor {
        interaction.cursor = cursor;
        interaction.pointer_ready = true;
        interaction.keyboard = false;
    }
    let over_ui = hover_map
        .as_deref()
        .and_then(|map| map.get(&PointerId::Mouse))
        .is_some_and(|hits| hits.keys().any(|entity| ui_nodes.contains(*entity)));
    let pointed_ui = regions
        .iter()
        .filter(|(region, hovered, _)| {
            !matches!(region.target.source, Source::RunnerPin(..))
                && region.target.revision == revision
                && hovered.get()
                && cursor.is_some()
                && interaction.pointer_ready
                && region.target.has_help()
        })
        .max_by_key(|(region, _, _)| region.part != Part::Gap)
        .map(|(region, _, _)| *region);
    let pointed = pointed_ui.or_else(|| {
        (shows_stadium && !over_ui && cursor.is_some() && interaction.pointer_ready)
            .then(|| hovered_runner_pin(hover_map.as_deref(), &parents, &regions, revision))
            .flatten()
    });
    let clicked = interaction
        .clicked
        .take()
        .filter(|region| shows_stadium || !matches!(region.target.source, Source::RunnerPin(..)));
    if let Some(region) = clicked {
        interaction.focus = Some(region);
        interaction.pointer_ready = true;
        interaction.keyboard = false;
    }
    let mut escape = false;
    let composer_blocking = press_box_ui
        .as_deref()
        .is_some_and(press_box::PressBoxUi::blocks_table_keys);
    for event in keys.read() {
        // Read modifiers in event order. A quick Shift+Tab may press and
        // release Shift within a single rendered frame.
        if matches!(event.key_code, KeyCode::ShiftLeft | KeyCode::ShiftRight) {
            shifts[usize::from(event.key_code == KeyCode::ShiftRight)] = event.state.is_pressed();
            continue;
        }
        if composer_blocking || !active || !event.state.is_pressed() || event.repeat {
            continue;
        }
        match event.key_code {
            KeyCode::Tab => {
                let reverse = event.logical_key == Key::NavigatePrevious || shifts.contains(&true);
                move_focus(&mut interaction, &regions, shows_stadium, reverse);
            }
            KeyCode::Escape => {
                // Escape closes visible help first, as on the hand; with
                // nothing shown it closes the opening desk's inspection (#104)
                // or clears a local Glove preview without touching the live board.
                if interaction.hover.visible().is_none() {
                    if closes_inspection && ui.selection.take().is_some() {
                        interaction.hover.dismiss();
                        interaction.focus = None;
                        return;
                    }
                    if ui.glove_target.take().is_some() {
                        interaction.hover.dismiss();
                        return;
                    }
                }
                escape = true;
                if let Some(focus) = &mut interaction.focus
                    && focus.target.has_help()
                {
                    focus.part = Part::Face;
                }
            }
            KeyCode::Enter | KeyCode::NumpadEnter => {
                interaction.keyboard = true;
                let focused_input = regions.iter().find_map(|(region, _, control)| {
                    (Some(*region) == interaction.focus)
                        .then(|| control.map(|control| &control.input))
                        .flatten()
                });
                match focused_input {
                    Some(Input::SelectOpeningCard(region)) => {
                        controls::select_opening_card(&session, &mut ui, region.target);
                    }
                    Some(Input::OpenPinchHit(target)) => {
                        controls::open_pinch_hit(&session, &mut ui, &mut interaction, *target);
                        return;
                    }
                    Some(Input::ClosePinchHit) => {
                        controls::close_pinch_hit(&mut ui, &mut interaction);
                        return;
                    }
                    Some(Input::Submit(action)) => {
                        controls::submit(&mut session, &mut ui, action.clone());
                        return;
                    }
                    Some(Input::RunnerTargets { revision, action }) => {
                        action.apply(*revision, &mut session, &mut ui);
                    }
                    Some(Input::Inspect(selection @ Selection::Glove(_))) => {
                        ui.inspect(*selection);
                    }
                    Some(Input::Inspect(selection)) => {
                        ui.inspect(*selection);
                        interaction.hover.dismiss();
                        interaction.focus = None;
                        return;
                    }
                    Some(Input::OpenSeriesResult) => {
                        ui.show_series_result(true);
                        interaction.clear_disclosure();
                        return;
                    }
                    Some(Input::BackToFinalPlay) => {
                        ui.show_series_result(false);
                        interaction.clear_disclosure();
                        return;
                    }
                    Some(Input::LeaveBallpark) => {
                        controls::leave_ballpark(&mut exit);
                        return;
                    }
                    Some(Input::Close) if closes_inspection => {
                        ui.selection = None;
                        interaction.hover.dismiss();
                        interaction.focus = None;
                        return;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if !active {
        return;
    }
    let target = if interaction.keyboard {
        interaction.focus.filter(|region| region.target.has_help())
    } else {
        clicked
            .filter(|region| region.target.has_help())
            .or(pointed)
    };
    let dwell = if interaction.keyboard || clicked.is_some() {
        Duration::ZERO
    } else {
        DWELL
    };
    interaction.hover.update(
        target.map(|region| region.target),
        true,
        time.delta(),
        dwell,
    );
    if escape {
        interaction.hover.dismiss();
    }
}

pub(super) fn bridge(root: &mut ChildSpawnerCommands, target: Target, node: Node) {
    root.spawn((
        node,
        Hovered::default(),
        Pickable::default(),
        Region {
            target,
            part: Part::Gap,
        },
    ));
}

#[cfg(test)]
mod tests;
