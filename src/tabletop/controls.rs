use super::{
    Prints, Session, between_games, card_focus, equipment, field, manager, market, market_transfer,
    pins, play_motion, press_box, revenue, shelves, world_series,
};
use accesskit::{Action as AccessibleAction, Node as AccessibleNode, Role};
use baseball_highlights_unfolded::{
    Decision, Event, Observation, Player, Refusal, Seat, Submission,
};
use bevy::{
    a11y::{AccessibilityNode, ActionRequest},
    input_focus::{FocusCause, InputFocus},
    picking::{events::PointerClick, hover::Hovered, pointer::PointerButton, prelude::Pickable},
    prelude::*,
    window::PrimaryWindow,
};
use serde_json::json;
use unfolded_tabletop::seat::{self, Admission, Hit, Name as SeatName, Observed};

pub(super) const INK: Color = Color::srgb(0.14, 0.10, 0.07);
pub(super) const CREAM: Color = Color::srgb(0.97, 0.91, 0.80);
pub(super) const PAPER: Color = Color::srgb(0.92, 0.84, 0.69);
pub(super) const GOLD: Color = Color::srgb(0.96, 0.78, 0.48);
pub(super) const DARK: Color = Color::srgb(0.10, 0.16, 0.13);
pub(super) const FIELD_LABEL: Color = Color::srgb(0.81, 0.88, 0.77);

/// Stage-relative layout metrics shared by full-stage tabletop overlays (`revenue`, `between_games`).
#[derive(Clone, Copy)]
pub(super) struct StageMetrics {
    w: f32,
    h: f32,
    font_h: f32,
}

impl StageMetrics {
    pub(super) fn for_stage(stage_size: Vec2) -> Self {
        let w = stage_size.x.max(1.0);
        let h = stage_size.y.max(1.0);
        let font_h = h.min(w * (720.0 / 1080.0));
        Self { w, h, font_h }
    }

    pub(super) fn vw(self, percent: f32) -> Val {
        px(percent * self.w / 100.)
    }

    pub(super) fn vh(self, percent: f32) -> Val {
        px(percent * self.h / 100.)
    }

    pub(super) fn font_px(self, percent: f32) -> Val {
        px(percent * self.font_h / 100.)
    }

    pub(super) fn font(self, percent: f32) -> FontSize {
        FontSize::Px(percent * self.font_h / 100.)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Selection {
    BuyRow,
    OnDeck,
    Dugout(Seat),
    History,
    Glove(card_focus::Target),
}

#[derive(Resource, Default)]
pub struct Interface {
    /// The open inspection page: the buy row, On Deck, a Dugout or the history.
    pub(super) selection: Option<Selection>,
    pub(super) runner_bases: [bool; 3],
    pub(super) glove_target: Option<card_focus::Target>,
    /// The card selected in a private hand before Commit from hand: the opening hand
    /// or an extra-inning hand (`Input::SelectOpeningCard`). Selecting one ends card
    /// motion.
    pub(super) opening_card: Option<card_focus::Target>,
    /// The hand card whose pinch-hit options are open.
    pub(super) pinch_card: Option<card_focus::Target>,
    pub(super) error: Option<String>,
    /// This seat is looking at the World Series result rather than the deciding game's
    /// final desk. A view, not a series decision: it is never saved or sent.
    pub(super) series_result: bool,
}

impl Interface {
    /// The table as it opens on `view`: a finished series opens on its result.
    pub(super) fn opening(view: &Observation) -> Self {
        Self {
            series_result: view.series_over,
            ..default()
        }
    }

    /// Shows the World Series result (`true`) or the deciding game's final desk.
    pub(super) fn show_series_result(&mut self, shown: bool) {
        self.series_result = shown;
        self.selection = None;
        self.error = None;
    }

    pub(super) fn inspect(&mut self, selection: Selection) {
        if let Selection::Glove(target) = selection {
            self.glove_target = Some(target);
        } else {
            self.selection = Some(selection);
        }
        self.error = None;
    }

    pub(super) fn reset_for(&mut self, view: &Observation) {
        let opening = field::opening::on_opening_screen(view) || view.extra_commitments.is_some();
        let opening_card = self.opening_card.and_then(|selected| {
            let current = card_focus::Target::new(view, selected.source);
            field::opening::selected_card(view, Some(current)).map(|_| current)
        });
        *self = Self {
            selection: self.selection.filter(|selection| {
                opening
                    && matches!(
                        selection,
                        Selection::BuyRow | Selection::Dugout(_) | Selection::OnDeck
                    )
            }),
            runner_bases: [false; 3],
            glove_target: None,
            opening_card,
            pinch_card: self.pinch_card.and_then(|target| {
                let current = card_focus::Target::new(view, target.source);
                field::pinch_hit::options(view, current).map(|_| current)
            }),
            error: None,
            series_result: self.series_result && view.series_over,
        };
    }
}

#[derive(Clone)]
pub(super) enum Input {
    Inspect(Selection),
    RunnerTargets {
        revision: u64,
        action: field::runner_targets::RowAction,
    },
    ReadCard(card_focus::Region),
    SelectOpeningCard(card_focus::Region),
    OpenPinchHit(card_focus::Target),
    ClosePinchHit,
    Submit(Submission),
    Close,
    PressBoxToggle,
    PressBoxMute,
    PressBoxFocusComposer,
    PressBoxSend,
    PressBoxScroll(f32),
    PressBoxRetry(u64),
    PressBoxDismiss(u64),
    /// Open the World Series result from the deciding game's final desk.
    OpenSeriesResult,
    /// Go back from the World Series result to the deciding game's final desk.
    BackToFinalPlay,
    /// Close the game after the World Series.
    LeaveBallpark,
}

#[derive(Component, Clone)]
pub(super) struct Control {
    name: SeatName,
    label: String,
    pub(super) input: Input,
    color: Color,
}

impl Control {
    pub(super) fn new(name: SeatName, label: String, input: Input, color: Color) -> Self {
        Self {
            name,
            label,
            input,
            color,
        }
    }

    pub(super) fn disc(name: SeatName, label: String, input: Input) -> Self {
        Self::new(name, label, input, Color::NONE)
    }

    #[cfg(test)]
    pub(super) fn name(&self) -> &SeatName {
        &self.name
    }

    #[cfg(test)]
    pub(super) fn label(&self) -> &str {
        &self.label
    }
}

pub(super) fn accessible_button(label: &str) -> AccessibilityNode {
    let mut accessible = AccessibleNode::new(Role::Button);
    accessible.set_label(label);
    accessible.add_action(AccessibleAction::Click);
    AccessibilityNode::from(accessible)
}

#[derive(Component, Clone)]
pub struct Board {
    pub(super) revision: u64,
    pub(super) stage_size: Vec2,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn click(
    event: On<PointerClick>,
    controls: Query<(&Control, Option<&card_focus::Region>)>,
    mut session: ResMut<Session>,
    mut ui: ResMut<Interface>,
    mut card_focus: ResMut<card_focus::Interaction>,
    mut runtime: Option<ResMut<manager::ManagerRuntime>>,
    mut press_box_ui: Option<ResMut<press_box::PressBoxUi>>,
    mut exit: MessageWriter<AppExit>,
) {
    if event.button != PointerButton::Primary {
        return;
    }
    let Ok((control, region)) = controls.get(event.entity) else {
        return;
    };
    activate(
        control,
        region,
        &mut session,
        &mut ui,
        &mut card_focus,
        runtime.as_deref_mut(),
        press_box_ui.as_deref_mut(),
        &mut exit,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn accessibility(
    mut requests: MessageReader<ActionRequest>,
    controls: Query<(&Control, Option<&card_focus::Region>)>,
    mut session: ResMut<Session>,
    mut ui: ResMut<Interface>,
    mut card_focus: ResMut<card_focus::Interaction>,
    mut runtime: Option<ResMut<manager::ManagerRuntime>>,
    mut press_box_ui: Option<ResMut<press_box::PressBoxUi>>,
    mut exit: MessageWriter<AppExit>,
) {
    for request in requests.read() {
        if request.action == AccessibleAction::Click
            && let Some(entity) = Entity::try_from_bits(request.target_node.0)
            && let Ok((control, region)) = controls.get(entity)
        {
            activate(
                control,
                region,
                &mut session,
                &mut ui,
                &mut card_focus,
                runtime.as_deref_mut(),
                press_box_ui.as_deref_mut(),
                &mut exit,
            );
            if let Some(region) = region {
                card_focus.focus_accessible(*region);
            }
        }
    }
}

pub(super) fn accessibility_focus(
    card_focus: Res<card_focus::Interaction>,
    press_box_ui: Option<Res<press_box::PressBoxUi>>,
    controls: Query<(Entity, &card_focus::Region), With<Control>>,
    composers: Query<Entity, With<press_box::ComposerBox>>,
    mut focus: ResMut<InputFocus>,
) {
    let next = if press_box_ui
        .as_deref()
        .is_some_and(|pb| pb.composer_focused)
    {
        composers.single().ok()
    } else {
        card_focus.keyboard_focus().and_then(|active| {
            controls
                .iter()
                .find_map(|(entity, region)| (active == *region).then_some(entity))
        })
    };
    if focus.get() != next {
        if let Some(entity) = next {
            focus.set(entity, FocusCause::Navigated);
        } else {
            // Bevy still routes keys to the window with no focused control.
            focus.clear();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn activate(
    control: &Control,
    region: Option<&card_focus::Region>,
    session: &mut ResMut<Session>,
    ui: &mut ResMut<Interface>,
    card_focus: &mut ResMut<card_focus::Interaction>,
    runtime: Option<&mut manager::ManagerRuntime>,
    mut press_box_ui: Option<&mut press_box::PressBoxUi>,
    exit: &mut MessageWriter<AppExit>,
) {
    if !matches!(
        control.input,
        Input::PressBoxFocusComposer | Input::PressBoxToggle
    ) && let Some(pb) = press_box_ui.as_deref_mut()
    {
        press_box::blur_composer(pb);
    }
    match &control.input {
        Input::PressBoxFocusComposer => {
            if let Some(pb) = press_box_ui {
                press_box::focus_composer(pb);
            }
        }
        Input::PressBoxToggle => {
            if let Some(pb) = press_box_ui {
                press_box::toggle_open(pb);
            }
        }
        Input::PressBoxMute => {
            if let (Some(pb), Some(rt)) = (press_box_ui, runtime) {
                press_box::toggle_mute(&session.as_ref().game, rt, pb);
            }
        }
        Input::PressBoxSend => {
            if let (Some(pb), Some(rt)) = (press_box_ui, runtime) {
                press_box::send_draft(&session.as_ref().game, rt, pb);
            }
        }
        Input::PressBoxScroll(delta) => {
            if let Some(pb) = press_box_ui {
                press_box::scroll_by(pb, *delta);
            }
        }
        Input::PressBoxRetry(exchange_id) => {
            if let (Some(pb), Some(rt)) = (press_box_ui, runtime) {
                press_box::retry_exchange(&session.as_ref().game, rt, pb, *exchange_id);
            }
        }
        Input::PressBoxDismiss(exchange_id) => {
            if let (Some(pb), Some(rt)) = (press_box_ui, runtime) {
                press_box::dismiss_exchange(&session.as_ref().game, rt, pb, *exchange_id);
            }
        }
        Input::Inspect(selection) => {
            ui.inspect(*selection);
            if let Some(region) = region {
                card_focus.click(*region);
            }
        }
        Input::RunnerTargets { revision, action } => action.apply(*revision, session, ui),
        Input::ReadCard(region) => card_focus.click(*region),
        Input::SelectOpeningCard(region) => {
            select_opening_card(session, ui, region.target);
            card_focus.click(*region);
        }
        Input::OpenPinchHit(target) => open_pinch_hit(session, ui, card_focus, *target),
        Input::ClosePinchHit => close_pinch_hit(ui, card_focus),
        Input::Close => {
            ui.selection = None;
            ui.error = None;
        }
        Input::Submit(submission) => submit(session, ui, submission.clone()),
        Input::OpenSeriesResult => {
            ui.show_series_result(true);
            card_focus.clear_disclosure();
        }
        Input::BackToFinalPlay => {
            ui.show_series_result(false);
            card_focus.clear_disclosure();
        }
        Input::LeaveBallpark => leave_ballpark(exit),
    }
}

/// Closes the game as closing its window does.
pub(super) fn leave_ballpark(exit: &mut MessageWriter<AppExit>) {
    exit.write(AppExit::Success);
}

pub(super) fn open_pinch_hit(
    session: &Session,
    ui: &mut Interface,
    interaction: &mut card_focus::Interaction,
    target: card_focus::Target,
) {
    let view = session.game.observe(session.seat);
    if ui.selection.is_none() && field::pinch_hit::options(&view, target).is_some() {
        ui.pinch_card = Some(target);
        ui.error = None;
        interaction.clear_disclosure();
    }
}

pub(super) fn close_pinch_hit(ui: &mut Interface, interaction: &mut card_focus::Interaction) {
    if let Some(target) = ui.pinch_card.take() {
        interaction.clear_disclosure();
        interaction.click(card_focus::Region {
            target,
            part: card_focus::Part::Face,
        });
    }
}

pub(super) fn select_opening_card(
    session: &Session,
    ui: &mut Interface,
    target: card_focus::Target,
) {
    let view = session.game.observe(session.seat);
    if ui.selection.is_none() && field::opening::selected_card(&view, Some(target)).is_some() {
        ui.opening_card = Some(target);
        ui.error = None;
    }
}

pub(super) fn submit(session: &mut Session, ui: &mut Interface, submission: Submission) {
    if session.seat != submission.seat {
        ui.error = Some("This decision belongs to the other manager.".into());
        return;
    }
    match session.game.submit(submission) {
        Ok(()) => {
            *ui = Interface::default();
        }
        Err(error) => ui.error = Some(error.to_string()),
    }
}

#[allow(clippy::type_complexity)]
pub fn hover(
    mut buttons: Query<
        (&Hovered, &Control, &mut BackgroundColor),
        (
            Changed<Hovered>,
            Without<card_focus::Region>,
            Without<press_box::ComposerBox>,
        ),
    >,
) {
    for (hovered, control, mut color) in &mut buttons {
        color.0 = if hovered.get() { GOLD } else { control.color };
    }
}

pub(super) fn col(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(gap),
        ..default()
    }
}

pub(super) fn row(gap: f32) -> Node {
    Node {
        column_gap: px(gap),
        ..default()
    }
}

pub(super) fn text(
    parent: &mut ChildSpawnerCommands,
    words: impl Into<String>,
    size: f32,
    color: Color,
) {
    parent.spawn((
        Text::new(words),
        Label,
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
        Pickable::IGNORE,
    ));
}

pub(super) fn picture(
    parent: &mut ChildSpawnerCommands,
    handle: Handle<Image>,
    width: f32,
    height: f32,
) {
    parent.spawn((
        ImageNode::new(handle),
        Node {
            width: px(width),
            height: px(height),
            flex_shrink: 0.,
            ..default()
        },
        Pickable::IGNORE,
    ));
}

pub(super) fn button(
    parent: &mut ChildSpawnerCommands,
    name: SeatName,
    label: impl Into<String>,
    input: Input,
    color: Color,
    node: Node,
) -> Entity {
    let label = label.into();
    let mut accessible = AccessibleNode::new(Role::Button);
    accessible.set_label(label.as_str());
    accessible.add_action(AccessibleAction::Click);
    parent
        .spawn((
            Pickable::default(),
            Node {
                border_radius: BorderRadius::all(px(5.)),
                ..node
            },
            BackgroundColor(color),
            Hovered::default(),
            AccessibilityNode::from(accessible),
            Control {
                name,
                label,
                input,
                color,
            },
        ))
        .observe(click)
        .id()
}

pub(super) fn short_button(
    parent: &mut ChildSpawnerCommands,
    name: SeatName,
    label: String,
    input: Input,
    color: Color,
) {
    let id = button(
        parent,
        name,
        label.clone(),
        input,
        color,
        Node {
            padding: UiRect::axes(px(12.), px(8.)),
            justify_content: JustifyContent::Center,
            ..default()
        },
    );
    parent
        .commands()
        .entity(id)
        .with_children(|button| text(button, label, 16., INK));
}

pub(super) fn history(parent: &mut ChildSpawnerCommands, view: &Observation, scale: f32) {
    parent
        .spawn((
            Node {
                width: percent(100.),
                height: percent(100.),
                padding: UiRect::all(px(12. * scale)),
                border_radius: BorderRadius::all(px(6. * scale)),
                ..col(7. * scale)
            },
            BackgroundColor(PAPER),
        ))
        .with_children(|panel| {
            text(panel, "Buy Round history", 20. * scale, INK);
            panel
                .spawn(Node {
                    flex_grow: 1.,
                    min_height: px(0.),
                    overflow: Overflow::clip_y(),
                    ..col(5. * scale)
                })
                .with_children(|history| {
                    for event in buy_events(view) {
                        text(history, event_text(event), 14. * scale, INK);
                    }
                });
            short_button(
                panel,
                SeatName::Component("close-history".into()),
                "Close history".into(),
                Input::Close,
                CREAM,
            );
        });
}

pub(super) fn buy_events(view: &Observation) -> impl Iterator<Item = Event> + '_ {
    view.events.iter().copied().filter(|event| {
        matches!(
            event,
            Event::OrderChosen { .. }
                | Event::Signed { .. }
                | Event::Demoted { .. }
                | Event::Passed { .. }
        )
    })
}

pub(super) fn event_text(event: Event) -> String {
    match event {
        Event::OrderChosen { chooser, first } => format!(
            "{} chose {} to buy first.",
            chooser.abbreviation(),
            first.abbreviation(),
        ),
        Event::Signed {
            seat,
            card,
            slot,
            paid,
            replacement,
        } => {
            let player = Player::describe(card).expect("a signed player is public");
            let refill = match replacement {
                Some(replacement) => {
                    let reveal = Player::describe(replacement).expect("a refill is public");
                    format!("{} entered the same slot.", reveal.name)
                }
                None => format!("The Free Agent Deck is empty, so slot {slot} stays empty."),
            };
            format!(
                "{} signed {} for ${paid}. {refill}",
                seat.abbreviation(),
                player.name,
            )
        }
        Event::Demoted { seat, card } => {
            let player = Player::describe(card).expect("a demoted player was public");
            format!(
                "{} sent {} (${} revenue) to the Minor Leagues.",
                seat.abbreviation(),
                player.name,
                player.revenue,
            )
        }
        Event::Passed { seat, unspent } => format!(
            "{} finished buying. ${unspent} expired.",
            seat.abbreviation(),
        ),
        _ => unreachable!("only Buy Round events reach the Buy Round panel"),
    }
}

fn refresh_session(session: &mut Mut<Session>) -> Result<bool, Refusal> {
    let advanced = session.bypass_change_detection().game.refresh()?;
    if advanced {
        session.set_changed();
    }
    Ok(advanced)
}

pub fn refresh(
    time: Res<Time>,
    mut elapsed: Local<std::time::Duration>,
    session: ResMut<Session>,
    mut ui: ResMut<Interface>,
) {
    *elapsed += time.delta();
    if *elapsed < std::time::Duration::from_millis(250) {
        return;
    }
    *elapsed = std::time::Duration::ZERO;
    let mut session: Mut<Session> = session.into();
    if matches!(refresh_session(&mut session), Ok(true)) {
        ui.reset_for(&session.game.observe(session.seat));
    }
}

#[derive(Default, PartialEq)]
pub(super) struct DrawKey {
    stage_min: Vec2,
    stage_size: Vec2,
    title: Option<&'static str>,
    outcome_held: bool,
    event_limit: usize,
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    session: Res<Session>,
    ui: Res<Interface>,
    prints: Res<Prints>,
    mut images: Option<ResMut<Assets<Image>>>,
    mut glove_textures: Local<field::glove::Textures>,
    existing: Query<Entity, With<Board>>,
    window: Single<&Window, With<PrimaryWindow>>,
    shuffle: Option<Res<super::shuffle::Playback>>,
    play_motion: Option<Res<play_motion::Playback>>,
    manager_runtime: Option<Res<manager::ManagerRuntime>>,
    press_box_ui: Option<Res<press_box::PressBoxUi>>,
    mut last_layout: Local<DrawKey>,
) {
    let window_size = Vec2::new(window.width(), window.height());
    let manager_active = manager_runtime.is_some();
    let press_box_open = press_box_ui.as_deref().is_some_and(|pb| pb.open);
    let (stage_rect, _, _) = press_box::stage_rect(window_size, manager_active, press_box_open);
    let size = stage_rect.size();
    let shuffle = shuffle.as_deref();
    let play_motion = play_motion.as_deref();
    let title = shuffle
        .and_then(super::shuffle::Playback::title)
        .or_else(|| play_motion.and_then(play_motion::Playback::title));
    let outcome_held = super::score_ribbon::outcome_held(play_motion, shuffle);
    let view = session.game.observe(session.seat);
    let event_limit = field::visible_event_limit(&view, shuffle, play_motion);
    let layout = DrawKey {
        stage_min: stage_rect.min,
        stage_size: size,
        title,
        outcome_held,
        event_limit,
    };
    if !session.is_changed() && !ui.is_changed() && *last_layout == layout {
        return;
    }
    *last_layout = layout;
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    if ui.series_result && view.series_over {
        commands
            .spawn((
                Board {
                    revision: view.revision,
                    stage_size: size,
                },
                world_series::Page,
                Node {
                    width: px(size.x),
                    height: px(size.y),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|root| {
                world_series::draw(
                    root,
                    size,
                    press_box::ui_scale(window_size),
                    &view,
                    &prints,
                    ui.selection,
                )
            });
        return;
    }
    if let Some(position) = &view.field {
        field::draw(
            &mut commands,
            field::Layout::for_view(size, &view, &ui),
            &view,
            position,
            &prints,
            images.as_deref_mut(),
            &mut glove_textures,
            &ui,
            shuffle,
            play_motion,
        );
        return;
    }
    let mut board = commands.spawn((
        Board {
            revision: view.revision,
            stage_size: size,
        },
        Node {
            width: px(size.x),
            height: px(size.y),
            ..col(0.)
        },
        Pickable::IGNORE,
    ));
    if let Some(next_game) = view.next_game {
        board.with_children(|root| {
            between_games::draw(
                root,
                size,
                press_box::ui_scale(window_size),
                &view,
                next_game,
                &prints,
                ui.selection,
                ui.error.as_deref(),
            )
        });
    } else if view.first_buyer.is_none() {
        if view.final_runs.is_some() {
            board.insert(revenue::OrderPage);
        }
        board.with_children(|root| revenue::draw(root, size, &view, &prints, ui.error.as_deref()));
    } else {
        let layout = market::Layout::for_stage(size, &view, manager_active);
        board.insert((layout, market::background()));
        board.with_children(|root| market::draw(root, layout, &view, &prints, &ui));
    }
}

pub struct AgentTable;

fn controls(world: &mut World) -> Vec<(Entity, Control)> {
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .map(|(e, control)| (e, control.clone()))
        .collect()
}

fn viewport(world: &mut World) -> Option<Vec2> {
    world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(world)
        .ok()
        .map(|window| Vec2::new(window.width(), window.height()))
}

fn control_target(
    world: &mut World,
    entity: Entity,
    viewport: Option<Vec2>,
) -> Option<seat::UiTarget> {
    if let Some(target) = seat::ui_target(world, entity, viewport) {
        return Some(target);
    }
    let (position, on_screen) = shelves::disc_target(world, entity, viewport)
        .or_else(|| pins::pin_target(world, entity))?;
    Some(seat::UiTarget {
        position,
        on_screen,
    })
}

impl seat::Game for AgentTable {
    fn observe(&self, world: &mut World) -> Observed {
        let (view, refreshed) = {
            let mut session = world.resource_mut::<Session>();
            let refreshed = refresh_session(&mut session);
            (session.game.observe(session.seat), refreshed)
        };
        if matches!(refreshed, Ok(true)) {
            world.resource_mut::<Interface>().reset_for(&view);
        }
        let refresh_error = refreshed.is_err();
        let viewport = viewport(world);
        let ui = world.resource::<Interface>();
        let selection = ui.selection;
        let dugout_inspection = between_games::inspection(&view, selection);
        let round_history = (selection == Some(Selection::History) && view.field.is_none())
            .then(|| buy_events(&view).map(event_text).collect::<Vec<_>>());
        let interaction = world.resource::<card_focus::Interaction>();
        let market_inspection = market::reading(&view, interaction.visible());
        let hand_inspection = field::hand::reading(&view, interaction.visible());
        let glove_inspection = field::glove::reading(&view, interaction.visible());
        let threat_inspection = shelves::reading(&view, interaction.visible());
        let rail_inspection = field::pinch_hit::reading(&view, ui, interaction.visible());
        let (pinch_hit_inspection, visitor_save_inspection, cleanup_inspection) =
            match view.decision {
                Some(Decision::VisitorSave { .. }) => (None, rail_inspection, None),
                Some(Decision::PlaceOnDeck { .. }) => (None, None, rail_inspection),
                _ => (rail_inspection, None, None),
            };
        let on_deck_inspection = field::opening::on_deck_inspection(&view, selection);
        let revenue_inspection = revenue::inspection(&view, interaction.visible());
        let runner_inspection = pins::reading(&view, interaction.visible());
        let focus = interaction.focus();
        let cards_in_motion = world.resource::<market_transfer::Playback>().moving();
        let runners_in_motion = world
            .get_resource::<play_motion::Playback>()
            .is_some_and(play_motion::Playback::moving);
        let observation = serde_json::to_value(&view).expect("public observation serializes");
        let manager_active = world.get_resource::<manager::ManagerRuntime>().is_some();
        let press_box_open = world
            .get_resource::<press_box::PressBoxUi>()
            .is_some_and(|pb| pb.open);
        let stage_size = viewport.map(|size| {
            press_box::stage_rect(size, manager_active, press_box_open)
                .0
                .size()
        });
        let stadium = view
            .field
            .as_ref()
            .zip(stage_size)
            .and_then(|(game, size)| {
                let layout = field::Layout::for_view(size, &view, ui);
                if !layout.shows_stadium(ui) {
                    return None;
                }
                let rect = layout.stadium();
                Some(json!({
                    "viewport": [rect.min.x, rect.min.y, rect.width(), rect.height()],
                    "prompt": field::prompt(&view, game),
                    "threat": field::threat_summary(game),
                    "recent_plays": field::recent_plays(&view),
                }))
            });
        let press_box_json = viewport.and_then(|window_size| {
            let runtime = world.get_resource::<manager::ManagerRuntime>()?;
            let pb = world.get_resource::<press_box::PressBoxUi>()?;
            let session = world.resource::<Session>();
            Some(press_box::observe_json(
                window_size,
                &session.game,
                session.seat,
                runtime,
                pb,
            ))
        });
        let mut focused = None;
        let all_controls = controls(world);
        if let Some(active_focus) = focus {
            for &(entity, ref control) in &all_controls {
                if world.get::<card_focus::Region>(entity).copied() == Some(active_focus) {
                    let (component, choice) = match &control.name {
                        SeatName::Component(name) => (Some(name.clone()), None),
                        SeatName::Choice(name) => (None, Some(name.clone())),
                    };
                    focused = Some(json!({
                        "component": component,
                        "choice": choice,
                        "label": control.label,
                    }));
                    break;
                }
            }
        }
        let controls: Vec<_> = all_controls
            .into_iter()
            .filter_map(|(entity, control)| {
                let target = control_target(world, entity, viewport)?;
                let (component, choice) = match control.name {
                    SeatName::Component(name) => (Some(name), None),
                    SeatName::Choice(name) => (None, Some(name)),
                };
                Some(json!({"component": component, "choice": choice, "label": control.label,
                    "position": [target.position.x, target.position.y], "on_screen": target.on_screen }))
            })
            .collect();
        let mut table = json!({
            "controls": controls, "focus": focused,
            "supported_keys": card_focus::KEYS.iter().map(|key| key.name).collect::<Vec<_>>(),
            "market_inspection": market_inspection, "cards_in_motion": cards_in_motion,
            "runners_in_motion": runners_in_motion,
            "stadium": stadium, "hand_inspection": hand_inspection,
            "glove_inspection": glove_inspection,
            "threat_inspection": threat_inspection,
            "pinch_hit_inspection": pinch_hit_inspection,
            "visitor_save_inspection": visitor_save_inspection,
            "cleanup_inspection": cleanup_inspection,
            "revenue_inspection": revenue_inspection,
            "runner_inspection": runner_inspection,
            "round_history": round_history,
            "refresh_error": refresh_error,
            "dugout_inspection": dugout_inspection,
            "on_deck_inspection": on_deck_inspection,
        });
        if let Some(pb) = press_box_json {
            table["press_box"] = pb;
        }
        Observed { observation, table }
    }

    fn revision(&self, world: &mut World) -> u64 {
        let session = world.resource::<Session>();
        session.game.revision()
    }

    fn resolve(&self, world: &mut World, name: &SeatName) -> Result<Vec<Vec2>, String> {
        let viewport = viewport(world);
        let entity = controls(world)
            .into_iter()
            .find(|(_, control)| control.name == *name)
            .ok_or("The named control is unavailable.")?
            .0;
        let target = control_target(world, entity, viewport)
            .filter(|target| target.on_screen)
            .ok_or("The control is outside the table view.")?;
        Ok(vec![target.position])
    }

    fn identify(&self, world: &mut World, entity: Entity) -> Hit {
        let mut node = Some(entity);
        while let Some(entity) = node {
            if let Some(control) = world.get::<Control>(entity) {
                return Hit {
                    name: Some(control.name.clone()),
                    description: json!({ "label": control.label }),
                };
            }
            node = world.get::<ChildOf>(entity).map(ChildOf::parent);
        }
        Hit {
            name: None,
            description: json!({ "surface": if world.resource::<Session>().game.has_field() {
                "Field"
            } else {
                "Buy Round"
            } }),
        }
    }

    fn unsettled(&self, world: &mut World) -> Vec<String> {
        let revision = self.revision(world);
        let Some(window_size) = viewport(world) else {
            return vec!["Table layout".into()];
        };
        let manager_active = world.get_resource::<manager::ManagerRuntime>().is_some();
        let press_box_open = world
            .get_resource::<press_box::PressBoxUi>()
            .is_some_and(|pb| pb.open);
        let expected_stage = press_box::stage_rect(window_size, manager_active, press_box_open)
            .0
            .size();
        let layout = world.query::<&Board>().iter(world).any(|board| {
            board.revision == revision
                && (board.stage_size - expected_stage).length_squared() < 0.25
        });
        if !layout || !press_box::shell_ready(world, window_size) {
            return vec!["Table layout".into()];
        }
        if world.resource::<card_focus::Interaction>().waiting() {
            return vec!["Card help".into()];
        }
        if world.resource::<market_transfer::Playback>().moving() {
            return vec!["Card transfer".into()];
        }
        if world
            .get_resource::<play_motion::Playback>()
            .is_some_and(play_motion::Playback::moving)
        {
            return vec!["Base running".into()];
        }
        if world
            .get_resource::<super::manager::ManagerRuntime>()
            .is_some_and(super::manager::ManagerRuntime::waiting)
        {
            return vec!["Opposing manager".into()];
        }
        Vec::new()
    }

    fn focus(&self, world: &mut World) -> seat::Focus {
        let Some(focus) = world.resource::<card_focus::Interaction>().focus() else {
            return seat::Focus::Nothing;
        };
        for (entity, control) in controls(world) {
            if world.get::<card_focus::Region>(entity).copied() == Some(focus) {
                return seat::Focus::Control {
                    choice: match control.name {
                        SeatName::Choice(name) => Some(name),
                        SeatName::Component(_) => None,
                    },
                    label: control.label,
                };
            }
        }
        seat::Focus::Nothing
    }

    fn keys(&self) -> &[seat::SeatKey] {
        &card_focus::KEYS
    }

    fn interrupts(&self, world: &mut World, input: seat::Interrupt<'_>) -> bool {
        if matches!(
            input,
            seat::Interrupt::Key("Tab" | "Shift+Tab" | "Escape" | "Space")
                | seat::Interrupt::Activate(SeatName::Component(_))
        ) {
            return true;
        }
        // Legal manager decisions are never blocked by base-running animation.
        matches!(input, seat::Interrupt::Activate(SeatName::Choice(_)))
            && world
                .get_resource::<play_motion::Playback>()
                .is_some_and(play_motion::Playback::moving)
            && !world.resource::<market_transfer::Playback>().moving()
            && !world.resource::<card_focus::Interaction>().waiting()
    }

    fn admission(&self, world: &World) -> Admission {
        if let Some(super::harbor::Park::Failed(error)) =
            world.get_resource::<super::harbor::Park>()
        {
            return Admission::Refused(error.clone());
        }
        if let Some(pins::Pins::Failed(error)) = world.get_resource::<pins::Pins>() {
            return Admission::Refused(error.clone());
        }
        if let Some(shelves::Shelves::Failed(error)) = world.get_resource::<shelves::Shelves>() {
            return Admission::Refused(error.clone());
        }
        if let Some(equipment::Equipment::Failed(error)) =
            world.get_resource::<equipment::Equipment>()
        {
            return Admission::Refused(error.clone());
        }
        match (
            world.get_resource::<super::harbor::Park>(),
            world.get_resource::<pins::Pins>(),
            world.get_resource::<shelves::Shelves>(),
            world.get_resource::<equipment::Equipment>(),
        ) {
            (
                Some(super::harbor::Park::Ready(_)),
                Some(pins::Pins::Ready(_)),
                Some(shelves::Shelves::Ready(_)),
                Some(equipment::Equipment::Ready(_)),
            ) => Admission::Admitted,
            _ => Admission::Checking,
        }
    }
}

#[cfg(test)]
mod buy_round_press_box_tests;
#[cfg(test)]
mod extra_press_box_tests;
#[cfg(test)]
mod runner_tests;
#[cfg(test)]
mod seat_tests;
#[cfg(test)]
mod two_games_press_box_tests;
