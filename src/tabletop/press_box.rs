//! Combined Press Box UI for playing against an opposing manager (#267).
//!
//! Strictly opt-in to `ManagerRuntime`: when `ManagerRuntime` is absent, this module
//! reserves `(0, 0)` and mounts nothing so solo, two-seat, and all existing native routes
//! stay pixel-identical.

use super::{
    Session,
    controls::{self, CREAM, DARK, FIELD_LABEL, GOLD, INK, Input, PAPER},
    manager::ManagerRuntime,
};
use baseball_highlights_unfolded::{
    Game, GameOneEnd, Seat,
    manager::{ChatMessage, LONGEST_MESSAGE, PendingExchange, Speaker, provider_display_label},
};
use bevy::{
    ecs::system::SystemParam,
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
        mouse::MouseScrollUnit,
    },
    picking::prelude::Pickable,
    prelude::*,
    text::LineBreak,
    window::PrimaryWindow,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use unfolded_tabletop::seat::Name as SeatName;

const DOCK_BG: Color = Color::srgb_u8(24, 42, 48);
const DOCK_HEADER_BG: Color = Color::srgb_u8(33, 55, 62);
const DOCK_BORDER: Color = Color::srgb_u8(168, 134, 78);
const COMPOSER_UNFOCUSED_BORDER: Color = Color::srgb_u8(86, 112, 114);
// Bevy clamps this request to the bottom using the current frame's text layout.
const COMPOSER_SCROLL_END: f32 = f32::MAX;
const HUMAN_BUBBLE_BG: Color = Color::srgb_u8(46, 68, 72);
const MANAGER_BUBBLE_BG: Color = Color::srgb_u8(236, 224, 198);
const PLAY_TURN_BG: Color = Color::srgb_u8(198, 152, 74);
const WAIT_PILL_BG: Color = Color::srgb_u8(54, 78, 84);
const TALK_READY_BG: Color = Color::srgb_u8(49, 98, 79);
const TALK_UNREAD_BG: Color = Color::srgb_u8(56, 118, 128);
const TALK_WAIT_BG: Color = Color::srgb_u8(146, 108, 44);
const TALK_UNCERTAIN_BG: Color = Color::srgb_u8(158, 74, 52);
const TALK_MUTED_BG: Color = Color::srgb_u8(86, 86, 84);
const UNCERTAIN_BANNER_BG: Color = Color::srgb_u8(74, 42, 36);
const NOTICE_COLOR: Color = Color::srgb_u8(244, 180, 122);
const PRESS_BOX_LAYER: i32 = 20;
const SCROLL_STEP: f32 = 96.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct ShellKey {
    min_x: i32,
    min_y: i32,
    width: i32,
    height: i32,
    scale_hundredths: i32,
    expanded: bool,
}

impl ShellKey {
    fn from_rect(rect: Rect, scale: f32, expanded: bool) -> Self {
        Self {
            min_x: rect.min.x.round() as i32,
            min_y: rect.min.y.round() as i32,
            width: rect.width().round() as i32,
            height: rect.height().round() as i32,
            scale_hundredths: (scale * 100.0).round() as i32,
            expanded,
        }
    }
}

pub(super) fn ui_scale(window_size: Vec2) -> f32 {
    (window_size.x / 1080.0).min(window_size.y / 720.0).max(1.0)
}

/// Separate UI state for the Combined Press Box so `Board` respawns and baseball commits
/// never lose Press Box state, and Press Box updates never respawn `Board` or disturb `card_focus`.
#[derive(Resource)]
pub(super) struct PressBoxUi {
    pub(super) open: bool,
    pub(super) composer_focused: bool,
    pub(super) draft: String,
    composer_scroll: f32,
    draft_edited: bool,
    pub(super) scroll_offset: f32,
    pub(super) max_scroll: f32,
    pub(super) pinned_to_bottom: bool,
    pub(super) unread_replies: usize,
    pub(super) last_visible_count: usize,
    pub(super) notice: Option<String>,
    consumed_keys_this_frame: bool,
    initialized_visible: bool,
    seen_manager_messages: BTreeSet<u64>,
    rendered_shell: Option<ShellKey>,
    rendered_transcript_ids: Vec<u64>,
    rendered_uncertain_ids: Vec<u64>,
}

impl Default for PressBoxUi {
    fn default() -> Self {
        Self {
            open: false,
            composer_focused: false,
            draft: String::new(),
            composer_scroll: COMPOSER_SCROLL_END,
            draft_edited: false,
            scroll_offset: 0.0,
            max_scroll: 0.0,
            pinned_to_bottom: true,
            unread_replies: 0,
            last_visible_count: 0,
            notice: None,
            consumed_keys_this_frame: false,
            initialized_visible: false,
            seen_manager_messages: BTreeSet::new(),
            rendered_shell: None,
            rendered_transcript_ids: Vec::new(),
            rendered_uncertain_ids: Vec::new(),
        }
    }
}

impl PressBoxUi {
    /// True while the composer owns keyboard input (including the frame Escape blurs it).
    pub(super) fn blocks_table_keys(&self) -> bool {
        self.composer_focused || self.consumed_keys_this_frame
    }
}

/// Top-level marker for the Press Box UI container (strictly outside `Board`).
#[derive(Component)]
pub(super) struct PressBoxRoot;

/// Marker on the clickable composer input box so hover styling & accessibility focus recognize it.
#[derive(Component)]
pub(super) struct ComposerBox;

#[derive(Component)]
pub(super) struct PlayStatusText;

#[derive(Component)]
pub(super) struct PlayStatusPill;

#[derive(Component)]
pub(super) struct TalkStatusText;

#[derive(Component)]
pub(super) struct TalkStatusPill;

#[derive(Component)]
pub(super) struct MuteButtonLabel;

#[derive(Component)]
pub(super) struct ToggleButtonLabel;

#[derive(Component)]
pub(super) struct TranscriptViewport;

#[derive(Component)]
pub(super) struct TranscriptList;

#[derive(Component)]
pub(super) struct ComposerDraftText;

#[derive(Component)]
pub(super) struct ComposerHintText;

#[derive(Component)]
pub(super) struct NoticeText;

#[derive(Component)]
pub(super) struct UncertainBanner;

/// Reserve stage and Press Box dock rectangles before placing cameras, cards, and pointer targets.
///
/// Returns `(stage_rect, dock_rect, compact_only)`.
pub(super) fn stage_rect(
    window_size: Vec2,
    manager_active: bool,
    open: bool,
) -> (Rect, Option<Rect>, bool) {
    let w = window_size.x.max(0.0);
    let h = window_size.y.max(0.0);
    if !manager_active {
        return (Rect::new(0.0, 0.0, w, h), None, false);
    }
    let scale = ui_scale(window_size);
    let strip_h = (38.0 * scale).min(h);
    let compact_stage = Rect::new(0.0, 0.0, w, (h - strip_h).max(0.0));
    let compact_dock = Rect::new(0.0, (h - strip_h).max(0.0), w, h);
    if !open {
        return (compact_stage, Some(compact_dock), false);
    }
    let dock_w = (280.0 * scale).min(w * 0.28);
    if w - dock_w < 760.0 {
        return (compact_stage, Some(compact_dock), true);
    }
    let stage = Rect::new(0.0, 0.0, w - dock_w, h);
    let dock = Rect::new(w - dock_w, 0.0, w, h);
    (stage, Some(dock), false)
}

pub(super) struct StatusSummary {
    pub(super) choice_connected: bool,
    pub(super) talk_connected: bool,
    pub(super) muted: bool,
    pub(super) unread_replies: usize,
    pub(super) waiting_on_play: bool,
    pub(super) waiting_on_talk: bool,
    pub(super) has_uncertain: bool,
    pub(super) play_status: String,
    pub(super) talk_status: String,
    pub(super) human_turn: bool,
}

pub(super) fn status_summary(
    game: &Game,
    human_seat: Seat,
    runtime: &ManagerRuntime,
    unread_replies: usize,
) -> StatusSummary {
    status_summary_with_hold(game, human_seat, runtime, unread_replies, false)
}

fn status_summary_with_hold(
    game: &Game,
    human_seat: Seat,
    runtime: &ManagerRuntime,
    unread_replies: usize,
    outcome_held: bool,
) -> StatusSummary {
    let opponent = human_seat.opponent();
    let human_obs = game.observe(human_seat);
    let decided_held =
        outcome_held && matches!(human_obs.game_one_end, Some(GameOneEnd::Decided { .. }));
    let human_has_decision = !decided_held && human_obs.decision.is_some();
    let opponent_has_decision = !decided_held && game.observe(opponent).decision.is_some();
    let choice_connected = runtime.choice_connected();
    let talk_connected = runtime.talk_connected();
    let record = runtime.record();
    let has_uncertain = !runtime.uncertain_exchanges().is_empty();
    let waiting_on_play = !human_has_decision && opponent_has_decision;
    let waiting_on_talk = !record.muted && !record.pending_exchanges.is_empty();
    let series_complete = !outcome_held && human_obs.series_over;

    let joined_word = if choice_connected {
        "joined"
    } else {
        "not joined"
    };
    let play_status = if decided_held {
        "Play: Play in progress".to_owned()
    } else if human_has_decision {
        "Play: Your turn".to_owned()
    } else if waiting_on_play {
        format!(
            "Play: Waiting on {} ({joined_word})",
            opponent.abbreviation()
        )
    } else if series_complete {
        match human_obs.standing {
            Some(standing) => format!(
                "Play: Final (SF {} - NY {})",
                standing.wins[0], standing.wins[1]
            ),
            None => "Play: Series complete".to_owned(),
        }
    } else {
        format!("Play: {} ({joined_word})", opponent.abbreviation())
    };

    let talk_status = if record.muted {
        "Talk: Muted".to_owned()
    } else if has_uncertain {
        "Talk: Delivery uncertain".to_owned()
    } else if waiting_on_talk {
        "Talk: Waiting on reply".to_owned()
    } else if unread_replies > 0 {
        format!("Talk: Unread ({unread_replies})")
    } else if !talk_connected {
        "Talk: Not joined".to_owned()
    } else {
        "Talk: Ready".to_owned()
    };

    StatusSummary {
        choice_connected,
        talk_connected,
        muted: record.muted,
        unread_replies,
        waiting_on_play,
        waiting_on_talk,
        has_uncertain,
        play_status,
        talk_status,
        human_turn: human_has_decision,
    }
}

/// Normalizes Press Box text into printable ASCII supported by Bevy's built-in
/// default typeface, preserving Baseball's `|` separator for middle dots before
/// delegating typographic ASCII normalization to `unfolded_tabletop::drawable_text::ascii`.
fn drawable_text(value: &str) -> String {
    let with_pipes = value
        .replace(" · ", " | ")
        .replace("· ", " | ")
        .replace(" ·", " | ")
        .replace('·', " | ");
    unfolded_tabletop::drawable_text::ascii(&with_pipes)
}

fn rect_json(rect: Rect) -> Value {
    json!([rect.min.x, rect.min.y, rect.width(), rect.height()])
}

pub(super) fn observe_json(
    window_size: Vec2,
    game: &Game,
    human_seat: Seat,
    runtime: &ManagerRuntime,
    ui: &PressBoxUi,
) -> Value {
    let (stage, dock, compact_only) = stage_rect(window_size, true, ui.open);
    let summary = status_summary(game, human_seat, runtime, ui.unread_replies);
    let record = runtime.record();
    let visible = runtime.visible_transcript();
    let uncertain = runtime.uncertain_exchanges();
    json!({
        "open": ui.open,
        "compact_only": compact_only,
        "stage_rect": rect_json(stage),
        "dock_rect": dock.map(rect_json),
        "muted": record.muted,
        "composer_focused": ui.composer_focused,
        "draft": ui.draft,
        "scroll_offset": ui.scroll_offset,
        "max_scroll": ui.max_scroll,
        "pinned_to_bottom": ui.pinned_to_bottom,
        "unread_replies": ui.unread_replies,
        "choice_connected": summary.choice_connected,
        "talk_connected": summary.talk_connected,
        "waiting_on_play": summary.waiting_on_play,
        "waiting_on_talk": summary.waiting_on_talk,
        "play_status": summary.play_status,
        "talk_status": summary.talk_status,
        "visible_transcript": visible,
        "pending_exchanges": record.pending_exchanges,
        "uncertain_exchanges": uncertain,
        "manager": record.manager,
        "notice": ui.notice,
    })
}

pub(super) fn shell_ready(world: &World, window_size: Vec2) -> bool {
    let Some(runtime) = world.get_resource::<ManagerRuntime>() else {
        return true;
    };
    let Some(ui) = world.get_resource::<PressBoxUi>() else {
        return false;
    };
    let (_, Some(dock), compact_only) = stage_rect(window_size, true, ui.open) else {
        return false;
    };
    let scale = ui_scale(window_size);
    let expected = ShellKey::from_rect(dock, scale, ui.open && !compact_only);
    let uncertain_ids: Vec<u64> = runtime
        .uncertain_exchanges()
        .into_iter()
        .map(|ex| ex.exchange_id)
        .collect();
    ui.rendered_shell == Some(expected) && ui.rendered_uncertain_ids == uncertain_ids
}

pub(super) fn toggle_open(ui: &mut PressBoxUi) {
    ui.open = !ui.open;
    if !ui.open {
        ui.composer_focused = false;
    } else if ui.pinned_to_bottom {
        ui.unread_replies = 0;
    }
    ui.notice = None;
}

pub(super) fn focus_composer(ui: &mut PressBoxUi) {
    if ui.open {
        ui.composer_focused = true;
        ui.notice = None;
    }
}

pub(super) fn blur_composer(ui: &mut PressBoxUi) {
    ui.composer_focused = false;
}

pub(super) fn toggle_mute(game: &Game, runtime: &mut ManagerRuntime, ui: &mut PressBoxUi) {
    let target = !runtime.record().muted;
    match runtime.set_muted(game, target) {
        Ok(()) => ui.notice = None,
        Err(error) => ui.notice = Some(error),
    }
}

pub(super) fn send_draft(game: &Game, runtime: &mut ManagerRuntime, ui: &mut PressBoxUi) {
    if ui.draft.trim().is_empty() {
        ui.notice = Some("Write a message before sending.".into());
        return;
    }
    match runtime.human_say(game, &ui.draft) {
        Ok(_exchange_id) => {
            ui.draft.clear();
            ui.draft_edited = true;
            ui.notice = None;
            ui.pinned_to_bottom = true;
            ui.unread_replies = 0;
        }
        Err(error) => ui.notice = Some(error),
    }
}

pub(super) fn retry_exchange(
    game: &Game,
    runtime: &mut ManagerRuntime,
    ui: &mut PressBoxUi,
    exchange_id: u64,
) {
    match runtime.retry_exchange(game, exchange_id) {
        Ok(()) => ui.notice = None,
        Err(error) => ui.notice = Some(error),
    }
}

pub(super) fn dismiss_exchange(
    game: &Game,
    runtime: &mut ManagerRuntime,
    ui: &mut PressBoxUi,
    exchange_id: u64,
) {
    match runtime.dismiss_exchange(game, exchange_id) {
        Ok(()) => ui.notice = None,
        Err(error) => ui.notice = Some(error),
    }
}

pub(super) fn scroll_by(ui: &mut PressBoxUi, delta: f32) {
    if ui.max_scroll <= 0.5 {
        ui.scroll_offset = 0.0;
        ui.pinned_to_bottom = true;
        if ui.open {
            ui.unread_replies = 0;
        }
        return;
    }
    ui.scroll_offset = (ui.scroll_offset + delta).clamp(0.0, ui.max_scroll);
    ui.pinned_to_bottom = ui.scroll_offset >= ui.max_scroll - 2.0;
    if ui.open && ui.pinned_to_bottom {
        ui.unread_replies = 0;
    }
}

/// Composer keyboard handling in `PreUpdate`, strictly after `InputSystems` and before
/// `InputFocusSystems::Dispatch`. Captures keys ONLY while `composer_focused == true`.
pub(super) fn keyboard(
    mut events: MessageReader<KeyboardInput>,
    keys: Option<ResMut<ButtonInput<KeyCode>>>,
    runtime: Option<ResMut<ManagerRuntime>>,
    session: Option<Res<Session>>,
    press_box: Option<ResMut<PressBoxUi>>,
) {
    let Some(mut ui) = press_box else {
        for _ in events.read() {}
        return;
    };
    ui.consumed_keys_this_frame = false;
    let (Some(mut runtime), Some(session)) = (runtime, session) else {
        ui.composer_focused = false;
        for _ in events.read() {}
        return;
    };
    if !ui.open {
        ui.composer_focused = false;
        for _ in events.read() {}
        return;
    }
    if !ui.composer_focused {
        for _ in events.read() {}
        return;
    }

    let modified = keys.as_deref().is_some_and(|keys| {
        [
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ]
        .into_iter()
        .any(|key| keys.pressed(key))
    });

    for event in events.read() {
        if event.state != ButtonState::Pressed {
            continue;
        }
        match &event.logical_key {
            Key::Escape => {
                ui.composer_focused = false;
                break;
            }
            Key::Enter if !event.repeat => {
                send_draft(&session.game, &mut runtime, &mut ui);
            }
            Key::Enter | Key::Tab | Key::NavigatePrevious => {}
            Key::Backspace => {
                if ui.draft.pop().is_some() {
                    ui.draft_edited = true;
                }
                ui.notice = None;
            }
            key if !modified => {
                let typed = event
                    .text
                    .as_deref()
                    .map(str::to_owned)
                    .or_else(|| match key {
                        Key::Character(text) => Some(text.to_string()),
                        Key::Space => Some(" ".into()),
                        _ => None,
                    });
                for ch in typed.iter().flat_map(|text| text.chars()) {
                    if !ch.is_control() && ui.draft.chars().count() < LONGEST_MESSAGE {
                        ui.draft.push(ch);
                        ui.draft_edited = true;
                        ui.notice = None;
                    }
                }
            }
            _ => {}
        }
    }
    ui.consumed_keys_this_frame = true;
    if let Some(mut keys) = keys {
        // Clear edge transitions (`just_pressed`/`just_released`) without wiping `pressed`
        // so held Control/Alt/Super modifiers survive across frames while `blocks_table_keys()`
        // keeps gameplay hotkeys suppressed.
        keys.clear();
    }
}

/// Track newly arrived visible manager messages for unread counting and enforce compact-only blur.
pub(super) fn sync(
    runtime: Option<Res<ManagerRuntime>>,
    press_box: Option<ResMut<PressBoxUi>>,
    window: Single<&Window, With<PrimaryWindow>>,
) {
    let (Some(runtime), Some(mut ui)) = (runtime, press_box) else {
        return;
    };
    let size = Vec2::new(window.width(), window.height());
    let (_, _, compact_only) = stage_rect(size, true, ui.open);
    if !ui.open || compact_only {
        ui.composer_focused = false;
    }

    let visible = runtime.visible_transcript();
    if !ui.initialized_visible {
        for msg in &visible {
            if msg.speaker == Speaker::Manager {
                ui.seen_manager_messages.insert(msg.message_id);
            }
        }
        ui.last_visible_count = visible.len();
        ui.initialized_visible = true;
        return;
    }

    let mut newly_arrived_manager = 0usize;
    for msg in &visible {
        if msg.speaker == Speaker::Manager && ui.seen_manager_messages.insert(msg.message_id) {
            newly_arrived_manager += 1;
        }
    }
    ui.last_visible_count = visible.len();
    let expanded_at_bottom = ui.open && !compact_only && ui.pinned_to_bottom;
    if expanded_at_bottom {
        ui.unread_replies = 0;
    } else if newly_arrived_manager > 0 {
        ui.unread_replies += newly_arrived_manager;
    }
}

fn wheel_delta(event: &PointerScroll) -> f32 {
    match event.unit {
        MouseScrollUnit::Line => -event.y * 32.0,
        MouseScrollUnit::Pixel => -event.y,
    }
}

fn on_composer_scroll(
    event: On<PointerScroll>,
    mut ui: ResMut<PressBoxUi>,
    boxes: Query<&ComputedNode, With<ComposerBox>>,
) {
    let Ok(node) = boxes.get(event.entity) else {
        return;
    };
    let max_scroll = (node.content_size().y - node.padding_box().height()).max(0.0)
        * node.inverse_scale_factor();
    let offset = ui.composer_scroll.min(max_scroll);
    ui.composer_scroll = (offset + wheel_delta(&event)).clamp(0.0, max_scroll);
}

fn on_transcript_scroll(
    event: On<PointerScroll>,
    mut ui: ResMut<PressBoxUi>,
    mut viewports: Query<(&mut ScrollPosition, &ComputedNode), With<TranscriptViewport>>,
) {
    let Ok((mut scroll, computed)) = viewports.single_mut() else {
        return;
    };
    let max_scroll = ((computed.content_size().y - computed.size().y).max(0.0))
        * computed.inverse_scale_factor();
    ui.max_scroll = max_scroll;
    scroll_by(&mut ui, wheel_delta(&event));
    scroll.y = ui.scroll_offset;
}

/// Synchronize `max_scroll` and `ScrollPosition` right after `UiSystems::Layout`.
pub(super) fn sync_scroll(
    runtime: Option<Res<ManagerRuntime>>,
    press_box: Option<ResMut<PressBoxUi>>,
    mut viewports: Query<(&mut ScrollPosition, &ComputedNode), With<TranscriptViewport>>,
) {
    let (Some(_), Some(mut ui)) = (runtime, press_box) else {
        return;
    };
    let Ok((mut scroll, computed)) = viewports.single_mut() else {
        return;
    };
    let max_scroll = ((computed.content_size().y - computed.size().y).max(0.0))
        * computed.inverse_scale_factor();
    ui.max_scroll = max_scroll;
    if ui.pinned_to_bottom {
        ui.scroll_offset = max_scroll;
        if ui.open {
            ui.unread_replies = 0;
        }
    } else {
        ui.scroll_offset = ui.scroll_offset.clamp(0.0, max_scroll);
    }
    if (scroll.y - ui.scroll_offset).abs() > 0.25 {
        scroll.y = ui.scroll_offset;
    }
}

fn spawn_message_bubble(parent: &mut ChildSpawnerCommands, msg: &ChatMessage, s: f32) {
    let is_manager = msg.speaker == Speaker::Manager;
    let (bg, header_color, body_color, accent) = if is_manager {
        (MANAGER_BUBBLE_BG, DARK, INK, GOLD)
    } else {
        (HUMAN_BUBBLE_BG, GOLD, CREAM, FIELD_LABEL)
    };
    parent
        .spawn((
            Node {
                width: percent(100.),
                min_height: px(46. * s),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(3. * s),
                padding: UiRect::all(px(8. * s)),
                border: UiRect::left(px(3. * s)),
                border_radius: BorderRadius::all(px(5. * s)),
                ..default()
            },
            BackgroundColor(bg),
            BorderColor::all(accent),
            Pickable::IGNORE,
        ))
        .with_children(|bubble| {
            bubble.spawn((
                Text::new(format!(
                    "{} ({}) | Rev {}",
                    drawable_text(&msg.name),
                    msg.club.abbreviation(),
                    msg.baseball_revision
                )),
                TextFont {
                    font_size: FontSize::Px(11. * s),
                    ..default()
                },
                TextColor(header_color),
                Pickable::IGNORE,
            ));
            bubble.spawn((
                Text::new(drawable_text(&msg.text)),
                TextLayout::linebreak(LineBreak::WordOrCharacter),
                TextFont {
                    font_size: FontSize::Px(13. * s),
                    ..default()
                },
                TextColor(body_color),
                Pickable::IGNORE,
            ));
        });
}

fn populate_uncertain_banner(
    banner: &mut ChildSpawnerCommands,
    uncertain: &[&PendingExchange],
    s: f32,
) {
    let Some(first) = uncertain.first() else {
        return;
    };
    let reason = drawable_text(
        first
            .uncertain_reason
            .as_deref()
            .unwrap_or("Delivery uncertain after interruption."),
    );
    let label = if uncertain.len() > 1 {
        format!(
            "Uncertain delivery (Ex #{}, +{} more): {reason}",
            first.exchange_id,
            uncertain.len() - 1
        )
    } else {
        format!("Uncertain delivery (Ex #{}): {reason}", first.exchange_id)
    };
    banner
        .spawn((
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                row_gap: px(5. * s),
                padding: UiRect::all(px(7. * s)),
                border: UiRect::all(px(1.5 * s)),
                border_radius: BorderRadius::all(px(5. * s)),
                ..default()
            },
            BackgroundColor(UNCERTAIN_BANNER_BG),
            BorderColor::all(NOTICE_COLOR),
            Pickable::IGNORE,
        ))
        .with_children(|card| {
            card.spawn((
                Text::new(label),
                TextLayout::linebreak(LineBreak::WordOrCharacter),
                TextFont {
                    font_size: FontSize::Px(11.5 * s),
                    ..default()
                },
                TextColor(CREAM),
                Pickable::IGNORE,
            ));
            card.spawn((
                Node {
                    width: percent(100.),
                    column_gap: px(6. * s),
                    align_items: AlignItems::Center,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|actions| {
                let retry_id = controls::button(
                    actions,
                    SeatName::Component("press-box-retry".into()),
                    "Retry",
                    Input::PressBoxRetry(first.exchange_id),
                    GOLD,
                    Node {
                        padding: UiRect::axes(px(10. * s), px(4. * s)),
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                );
                actions.commands().entity(retry_id).with_children(|btn| {
                    controls::text(btn, "Retry", 12. * s, INK);
                });

                let dismiss_id = controls::button(
                    actions,
                    SeatName::Component("press-box-dismiss".into()),
                    "Dismiss",
                    Input::PressBoxDismiss(first.exchange_id),
                    PAPER,
                    Node {
                        padding: UiRect::axes(px(10. * s), px(4. * s)),
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                );
                actions.commands().entity(dismiss_id).with_children(|btn| {
                    controls::text(btn, "Dismiss", 12. * s, INK);
                });
            });
        });
}

#[allow(clippy::too_many_arguments)]
fn spawn_compact_strip(
    commands: &mut Commands,
    dock: Rect,
    s: f32,
    identity: &str,
    summary: &StatusSummary,
    muted: bool,
    compact_only: bool,
    uncertain: &[&PendingExchange],
) {
    let mute_label = if muted { "Unmute" } else { "Mute" };
    let toggle_label = if compact_only {
        "Compact"
    } else {
        "Open Press Box"
    };
    commands
        .spawn((
            PressBoxRoot,
            GlobalZIndex(PRESS_BOX_LAYER),
            Node {
                position_type: PositionType::Absolute,
                left: px(dock.min.x),
                top: px(dock.min.y),
                width: px(dock.width()),
                height: px(dock.height()),
                padding: UiRect::axes(px(12. * s), px(4. * s)),
                border: UiRect::top(px(2. * s)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                column_gap: px(10. * s),
                ..default()
            },
            BackgroundColor(DOCK_BG),
            BorderColor::all(DOCK_BORDER),
            Pickable::default(),
        ))
        .with_children(|strip| {
            strip
                .spawn((
                    Node {
                        align_items: AlignItems::Center,
                        column_gap: px(10. * s),
                        overflow: Overflow::clip(),
                        flex_shrink: 1.,
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|left| {
                    left.spawn((
                        Node {
                            padding: UiRect::axes(px(8. * s), px(3. * s)),
                            border_radius: BorderRadius::all(px(4. * s)),
                            flex_shrink: 0.,
                            ..default()
                        },
                        BackgroundColor(INK),
                        Pickable::IGNORE,
                    ))
                    .with_children(|badge| {
                        controls::text(badge, "PRESS BOX", 12. * s, GOLD);
                    });

                    controls::text(left, identity, 13. * s, CREAM);

                    left.spawn((
                        PlayStatusPill,
                        Node {
                            padding: UiRect::axes(px(8. * s), px(3. * s)),
                            border_radius: BorderRadius::all(px(4. * s)),
                            flex_shrink: 0.,
                            ..default()
                        },
                        BackgroundColor(if summary.human_turn {
                            PLAY_TURN_BG
                        } else {
                            WAIT_PILL_BG
                        }),
                        Pickable::IGNORE,
                    ))
                    .with_children(|pill| {
                        pill.spawn((
                            PlayStatusText,
                            Text::new(summary.play_status.clone()),
                            // Layout rounds the chip to whole pixels, which at fractional
                            // scales leaves it narrower than its one-line text (#313).
                            TextLayout::no_wrap(),
                            TextFont {
                                font_size: FontSize::Px(12. * s),
                                ..default()
                            },
                            TextColor(if summary.human_turn { INK } else { CREAM }),
                            Pickable::IGNORE,
                        ));
                    });

                    left.spawn((
                        TalkStatusPill,
                        Node {
                            padding: UiRect::axes(px(8. * s), px(3. * s)),
                            border_radius: BorderRadius::all(px(4. * s)),
                            flex_shrink: 0.,
                            ..default()
                        },
                        BackgroundColor(talk_pill_color(summary)),
                        Pickable::IGNORE,
                    ))
                    .with_children(|pill| {
                        pill.spawn((
                            TalkStatusText,
                            Text::new(summary.talk_status.clone()),
                            // Layout rounds the chip to whole pixels, which at fractional
                            // scales leaves it narrower than its one-line text (#313).
                            TextLayout::no_wrap(),
                            TextFont {
                                font_size: FontSize::Px(12. * s),
                                ..default()
                            },
                            TextColor(CREAM),
                            Pickable::IGNORE,
                        ));
                    });
                });

            strip
                .spawn((
                    Node {
                        align_items: AlignItems::Center,
                        column_gap: px(8. * s),
                        flex_shrink: 0.,
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|right| {
                    if let Some(first) = uncertain.first() {
                        let retry_id = controls::button(
                            right,
                            SeatName::Component("press-box-retry".into()),
                            "Retry",
                            Input::PressBoxRetry(first.exchange_id),
                            GOLD,
                            Node {
                                padding: UiRect::axes(px(10. * s), px(5. * s)),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                        );
                        right.commands().entity(retry_id).with_children(|btn| {
                            controls::text(btn, "Retry", 13. * s, INK);
                        });

                        let dismiss_id = controls::button(
                            right,
                            SeatName::Component("press-box-dismiss".into()),
                            "Dismiss",
                            Input::PressBoxDismiss(first.exchange_id),
                            PAPER,
                            Node {
                                padding: UiRect::axes(px(10. * s), px(5. * s)),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                        );
                        right.commands().entity(dismiss_id).with_children(|btn| {
                            controls::text(btn, "Dismiss", 13. * s, INK);
                        });
                    }

                    let mute_id = controls::button(
                        right,
                        SeatName::Component("press-box-mute".into()),
                        mute_label,
                        Input::PressBoxMute,
                        PAPER,
                        Node {
                            padding: UiRect::axes(px(10. * s), px(5. * s)),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    );
                    right.commands().entity(mute_id).with_children(|btn| {
                        btn.spawn((
                            MuteButtonLabel,
                            Text::new(mute_label),
                            TextFont {
                                font_size: FontSize::Px(13. * s),
                                ..default()
                            },
                            TextColor(INK),
                            Pickable::IGNORE,
                        ));
                    });

                    let toggle_id = controls::button(
                        right,
                        SeatName::Component("press-box-toggle".into()),
                        toggle_label,
                        Input::PressBoxToggle,
                        GOLD,
                        Node {
                            padding: UiRect::axes(px(12. * s), px(5. * s)),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    );
                    right.commands().entity(toggle_id).with_children(|btn| {
                        btn.spawn((
                            ToggleButtonLabel,
                            Text::new(toggle_label),
                            TextFont {
                                font_size: FontSize::Px(13. * s),
                                ..default()
                            },
                            TextColor(INK),
                            Pickable::IGNORE,
                        ));
                    });
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn spawn_expanded_dock(
    commands: &mut Commands,
    dock: Rect,
    s: f32,
    identity: &str,
    summary: &StatusSummary,
    muted: bool,
    ui: &PressBoxUi,
    visible: &[&ChatMessage],
    uncertain: &[&PendingExchange],
) {
    let mute_label = if muted { "Unmute" } else { "Mute" };
    commands
        .spawn((
            PressBoxRoot,
            GlobalZIndex(PRESS_BOX_LAYER),
            Node {
                position_type: PositionType::Absolute,
                left: px(dock.min.x),
                top: px(dock.min.y),
                width: px(dock.width()),
                height: px(dock.height()),
                flex_direction: FlexDirection::Column,
                row_gap: px(8. * s),
                padding: UiRect::all(px(10. * s)),
                border: UiRect::left(px(2. * s)),
                ..default()
            },
            BackgroundColor(DOCK_BG),
            BorderColor::all(DOCK_BORDER),
            Pickable::default(),
        ))
        .with_children(|root| {
            // 1. Header bar
            root.spawn((
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(6. * s),
                    padding: UiRect::all(px(8. * s)),
                    border_radius: BorderRadius::all(px(6. * s)),
                    ..default()
                },
                BackgroundColor(DOCK_HEADER_BG),
                Pickable::IGNORE,
            ))
            .with_children(|header| {
                header
                    .spawn((
                        Node {
                            width: percent(100.),
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            column_gap: px(6. * s),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|top| {
                        controls::text(top, "PRESS BOX", 14. * s, GOLD);
                        top.spawn((
                            Node {
                                column_gap: px(6. * s),
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            Pickable::IGNORE,
                        ))
                        .with_children(|btns| {
                            let mute_id = controls::button(
                                btns,
                                SeatName::Component("press-box-mute".into()),
                                mute_label,
                                Input::PressBoxMute,
                                PAPER,
                                Node {
                                    padding: UiRect::axes(px(8. * s), px(4. * s)),
                                    justify_content: JustifyContent::Center,
                                    ..default()
                                },
                            );
                            btns.commands().entity(mute_id).with_children(|btn| {
                                btn.spawn((
                                    MuteButtonLabel,
                                    Text::new(mute_label),
                                    TextFont {
                                        font_size: FontSize::Px(12. * s),
                                        ..default()
                                    },
                                    TextColor(INK),
                                    Pickable::IGNORE,
                                ));
                            });

                            let close_id = controls::button(
                                btns,
                                SeatName::Component("press-box-toggle".into()),
                                "Close",
                                Input::PressBoxToggle,
                                CREAM,
                                Node {
                                    padding: UiRect::axes(px(8. * s), px(4. * s)),
                                    justify_content: JustifyContent::Center,
                                    ..default()
                                },
                            );
                            btns.commands().entity(close_id).with_children(|btn| {
                                btn.spawn((
                                    ToggleButtonLabel,
                                    Text::new("Close"),
                                    TextFont {
                                        font_size: FontSize::Px(12. * s),
                                        ..default()
                                    },
                                    TextColor(INK),
                                    Pickable::IGNORE,
                                ));
                            });
                        });
                    });

                header.spawn((
                    Text::new(identity.to_owned()),
                    TextLayout::linebreak(LineBreak::WordOrCharacter),
                    TextFont {
                        font_size: FontSize::Px(12. * s),
                        ..default()
                    },
                    TextColor(CREAM),
                    Pickable::IGNORE,
                ));

                header
                    .spawn((
                        Node {
                            width: percent(100.),
                            flex_wrap: FlexWrap::Wrap,
                            column_gap: px(6. * s),
                            row_gap: px(4. * s),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|pills| {
                        pills
                            .spawn((
                                PlayStatusPill,
                                Node {
                                    padding: UiRect::axes(px(7. * s), px(3. * s)),
                                    border_radius: BorderRadius::all(px(4. * s)),
                                    ..default()
                                },
                                BackgroundColor(if summary.human_turn {
                                    PLAY_TURN_BG
                                } else {
                                    WAIT_PILL_BG
                                }),
                                Pickable::IGNORE,
                            ))
                            .with_children(|pill| {
                                pill.spawn((
                                    PlayStatusText,
                                    Text::new(summary.play_status.clone()),
                                    TextFont {
                                        font_size: FontSize::Px(12. * s),
                                        ..default()
                                    },
                                    TextColor(if summary.human_turn { INK } else { CREAM }),
                                    Pickable::IGNORE,
                                ));
                            });

                        pills
                            .spawn((
                                TalkStatusPill,
                                Node {
                                    padding: UiRect::axes(px(7. * s), px(3. * s)),
                                    border_radius: BorderRadius::all(px(4. * s)),
                                    ..default()
                                },
                                BackgroundColor(talk_pill_color(summary)),
                                Pickable::IGNORE,
                            ))
                            .with_children(|pill| {
                                pill.spawn((
                                    TalkStatusText,
                                    Text::new(summary.talk_status.clone()),
                                    TextFont {
                                        font_size: FontSize::Px(12. * s),
                                        ..default()
                                    },
                                    TextColor(CREAM),
                                    Pickable::IGNORE,
                                ));
                            });
                    });
            });

            // 1b. Uncertain delivery banner (updated in place without respawning Board/dock)
            root.spawn((
                UncertainBanner,
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|banner| {
                populate_uncertain_banner(banner, uncertain, s);
            });

            // 2. Transcript toolbar with explicit Up / Down controls
            root.spawn((
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|bar| {
                controls::text(bar, "Public transcript", 12. * s, FIELD_LABEL);
                bar.spawn((
                    Node {
                        column_gap: px(6. * s),
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|scroll_btns| {
                    let up_id = controls::button(
                        scroll_btns,
                        SeatName::Component("press-box-scroll-up".into()),
                        "Up",
                        Input::PressBoxScroll(-SCROLL_STEP * s),
                        PAPER,
                        Node {
                            padding: UiRect::axes(px(8. * s), px(3. * s)),
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                    );
                    scroll_btns.commands().entity(up_id).with_children(|btn| {
                        controls::text(btn, "Up", 12. * s, INK);
                    });
                    let down_id = controls::button(
                        scroll_btns,
                        SeatName::Component("press-box-scroll-down".into()),
                        "Down",
                        Input::PressBoxScroll(SCROLL_STEP * s),
                        PAPER,
                        Node {
                            padding: UiRect::axes(px(8. * s), px(3. * s)),
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                    );
                    scroll_btns.commands().entity(down_id).with_children(|btn| {
                        controls::text(btn, "Down", 12. * s, INK);
                    });
                });
            });

            // 3. Scrollable wrapping transcript viewport
            root.spawn((
                TranscriptViewport,
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    min_height: px(0.),
                    overflow: Overflow::scroll_y(),
                    border_radius: BorderRadius::all(px(6. * s)),
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(18, 32, 37)),
                ScrollPosition(Vec2::new(0.0, ui.scroll_offset)),
                Pickable::default(),
            ))
            .observe(on_transcript_scroll)
            .with_children(|viewport| {
                viewport
                    .spawn((
                        TranscriptList,
                        Node {
                            width: percent(100.),
                            flex_direction: FlexDirection::Column,
                            row_gap: px(6. * s),
                            padding: UiRect::all(px(6. * s)),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|list| {
                        populate_transcript_list(list, visible, muted, s);
                    });
            });

            // 4. Separate composer box at bottom of dock
            root.spawn((
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(6. * s),
                    padding: UiRect::top(px(6. * s)),
                    border: UiRect::top(px(1. * s)),
                    ..default()
                },
                BorderColor::all(COMPOSER_UNFOCUSED_BORDER),
                Pickable::IGNORE,
            ))
            .with_children(|composer| {
                composer.spawn((
                    NoticeText,
                    Text::new(notice_display(ui)),
                    TextLayout::linebreak(LineBreak::WordOrCharacter),
                    TextFont {
                        font_size: FontSize::Px(12. * s),
                        ..default()
                    },
                    TextColor(NOTICE_COLOR),
                    Pickable::IGNORE,
                ));

                let box_id = controls::button(
                    composer,
                    SeatName::Component("press-box-composer".into()),
                    "Press Box message composer",
                    Input::PressBoxFocusComposer,
                    INK,
                    Node {
                        width: percent(100.),
                        min_height: px(54. * s),
                        max_height: px(96. * s),
                        padding: UiRect::all(px(8. * s)),
                        border: UiRect::all(px(2. * s)),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                );
                let (draft_display, draft_color) = composer_display(ui);
                composer
                    .commands()
                    .entity(box_id)
                    .insert((
                        ComposerBox,
                        ScrollPosition(Vec2::new(0.0, ui.composer_scroll)),
                        BorderColor::all(if ui.composer_focused {
                            GOLD
                        } else {
                            COMPOSER_UNFOCUSED_BORDER
                        }),
                    ))
                    .observe(on_composer_scroll)
                    .with_children(|box_node| {
                        box_node.spawn((
                            ComposerDraftText,
                            Text::new(draft_display),
                            TextLayout::linebreak(LineBreak::WordOrCharacter),
                            TextFont {
                                font_size: FontSize::Px(13. * s),
                                ..default()
                            },
                            TextColor(draft_color),
                            Pickable::IGNORE,
                        ));
                    });

                composer
                    .spawn((
                        Node {
                            width: percent(100.),
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|footer| {
                        footer.spawn((
                            ComposerHintText,
                            Text::new(composer_hint(ui)),
                            TextFont {
                                font_size: FontSize::Px(11.5 * s),
                                ..default()
                            },
                            TextColor(FIELD_LABEL),
                            Pickable::IGNORE,
                        ));

                        let send_id = controls::button(
                            footer,
                            SeatName::Component("press-box-send".into()),
                            "Send",
                            Input::PressBoxSend,
                            GOLD,
                            Node {
                                padding: UiRect::axes(px(14. * s), px(5. * s)),
                                justify_content: JustifyContent::Center,
                                ..default()
                            },
                        );
                        footer.commands().entity(send_id).with_children(|btn| {
                            controls::text(btn, "Send", 13. * s, INK);
                        });
                    });
            });
        });
}

fn populate_transcript_list(
    list: &mut ChildSpawnerCommands,
    visible: &[&ChatMessage],
    muted: bool,
    s: f32,
) {
    if visible.is_empty() {
        let placeholder = if muted {
            "Press Box is muted. Unmute to hear replies."
        } else {
            "No public messages yet. Click below to speak to the opposing manager."
        };
        list.spawn((
            Text::new(placeholder),
            TextLayout::linebreak(LineBreak::WordOrCharacter),
            TextFont {
                font_size: FontSize::Px(12.5 * s),
                ..default()
            },
            TextColor(FIELD_LABEL),
            Pickable::IGNORE,
        ));
    } else {
        for msg in visible {
            spawn_message_bubble(list, msg, s);
        }
    }
}

fn talk_pill_color(summary: &StatusSummary) -> Color {
    if summary.muted {
        TALK_MUTED_BG
    } else if summary.has_uncertain {
        TALK_UNCERTAIN_BG
    } else if summary.waiting_on_talk {
        TALK_WAIT_BG
    } else if summary.unread_replies > 0 {
        TALK_UNREAD_BG
    } else if !summary.talk_connected {
        TALK_MUTED_BG
    } else {
        TALK_READY_BG
    }
}

fn composer_display(ui: &PressBoxUi) -> (String, Color) {
    if ui.composer_focused {
        (format!("{}|", drawable_text(&ui.draft)), CREAM)
    } else if !ui.draft.is_empty() {
        (drawable_text(&ui.draft), PAPER)
    } else {
        ("Click to write a public message...".into(), FIELD_LABEL)
    }
}

fn notice_display(ui: &PressBoxUi) -> String {
    ui.notice.as_deref().map(drawable_text).unwrap_or_default()
}

fn composer_hint(ui: &PressBoxUi) -> String {
    if ui.composer_focused {
        format!(
            "Enter sends | Esc blurs ({}/{})",
            ui.draft.chars().count(),
            LONGEST_MESSAGE
        )
    } else {
        format!("{}/{}", ui.draft.chars().count(), LONGEST_MESSAGE)
    }
}

#[allow(clippy::type_complexity)]
#[derive(SystemParam)]
pub(super) struct PressBoxWidgets<'w, 's> {
    play_texts: Query<
        'w,
        's,
        (&'static mut Text, &'static mut TextColor),
        (
            With<PlayStatusText>,
            Without<TalkStatusText>,
            Without<MuteButtonLabel>,
            Without<ToggleButtonLabel>,
            Without<ComposerDraftText>,
            Without<ComposerHintText>,
            Without<NoticeText>,
        ),
    >,
    play_pills: Query<
        'w,
        's,
        &'static mut BackgroundColor,
        (With<PlayStatusPill>, Without<TalkStatusPill>),
    >,
    talk_texts: Query<
        'w,
        's,
        &'static mut Text,
        (
            With<TalkStatusText>,
            Without<PlayStatusText>,
            Without<MuteButtonLabel>,
            Without<ToggleButtonLabel>,
            Without<ComposerDraftText>,
            Without<ComposerHintText>,
            Without<NoticeText>,
        ),
    >,
    talk_pills: Query<
        'w,
        's,
        &'static mut BackgroundColor,
        (With<TalkStatusPill>, Without<PlayStatusPill>),
    >,
    mute_labels: Query<
        'w,
        's,
        &'static mut Text,
        (
            With<MuteButtonLabel>,
            Without<PlayStatusText>,
            Without<TalkStatusText>,
            Without<ToggleButtonLabel>,
            Without<ComposerDraftText>,
            Without<ComposerHintText>,
            Without<NoticeText>,
        ),
    >,
    draft_texts: Query<
        'w,
        's,
        (&'static mut Text, &'static mut TextColor),
        (
            With<ComposerDraftText>,
            Without<PlayStatusText>,
            Without<TalkStatusText>,
            Without<MuteButtonLabel>,
            Without<ToggleButtonLabel>,
            Without<ComposerHintText>,
            Without<NoticeText>,
        ),
    >,
    hint_texts: Query<
        'w,
        's,
        &'static mut Text,
        (
            With<ComposerHintText>,
            Without<PlayStatusText>,
            Without<TalkStatusText>,
            Without<MuteButtonLabel>,
            Without<ToggleButtonLabel>,
            Without<ComposerDraftText>,
            Without<NoticeText>,
        ),
    >,
    notice_texts: Query<
        'w,
        's,
        &'static mut Text,
        (
            With<NoticeText>,
            Without<PlayStatusText>,
            Without<TalkStatusText>,
            Without<MuteButtonLabel>,
            Without<ToggleButtonLabel>,
            Without<ComposerDraftText>,
            Without<ComposerHintText>,
        ),
    >,
    composer_boxes:
        Query<'w, 's, (&'static mut BorderColor, &'static mut ScrollPosition), With<ComposerBox>>,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn draw(
    mut commands: Commands,
    session: Res<Session>,
    runtime: Option<Res<ManagerRuntime>>,
    press_box: Option<ResMut<PressBoxUi>>,
    play_motion: Option<Res<super::play_motion::Playback>>,
    shuffle: Option<Res<super::shuffle::Playback>>,
    window: Single<&Window, With<PrimaryWindow>>,
    existing: Query<Entity, With<PressBoxRoot>>,
    transcript_lists: Query<(Entity, Option<&Children>), With<TranscriptList>>,
    uncertain_banners: Query<(Entity, Option<&Children>), With<UncertainBanner>>,
    mut widgets: PressBoxWidgets,
) {
    let Some(mut ui) = press_box else {
        for entity in &existing {
            commands.entity(entity).despawn();
        }
        return;
    };
    let Some(runtime) = runtime else {
        for entity in &existing {
            commands.entity(entity).despawn();
        }
        ui.rendered_shell = None;
        ui.rendered_transcript_ids.clear();
        ui.rendered_uncertain_ids.clear();
        return;
    };

    // Apply edits after picking and keyboard input so the new caret line wins
    // if the same frame also delivered a wheel event.
    if std::mem::take(&mut ui.draft_edited) {
        ui.composer_scroll = COMPOSER_SCROLL_END;
    }

    let size = Vec2::new(window.width(), window.height());
    let (_, Some(dock), compact_only) = stage_rect(size, true, ui.open) else {
        return;
    };
    let s = ui_scale(size);
    let expanded = ui.open && !compact_only;
    let key = ShellKey::from_rect(dock, s, expanded);
    let outcome_held =
        super::score_ribbon::outcome_held(play_motion.as_deref(), shuffle.as_deref());
    let summary = status_summary_with_hold(
        &session.game,
        session.seat,
        &runtime,
        ui.unread_replies,
        outcome_held,
    );
    let record = runtime.record();
    let muted = record.muted;
    let identity = format!(
        "{} | {} | {}",
        drawable_text(&record.manager.name),
        record.manager.club.abbreviation(),
        drawable_text(&provider_display_label(&record.manager.provider))
    );

    let visible = runtime.visible_transcript();
    let visible_ids: Vec<u64> = visible.iter().map(|msg| msg.message_id).collect();
    let uncertain = runtime.uncertain_exchanges();
    let uncertain_ids: Vec<u64> = uncertain.iter().map(|ex| ex.exchange_id).collect();
    let compact_uncertain_changed = !expanded && ui.rendered_uncertain_ids != uncertain_ids;
    if ui.rendered_shell != Some(key) || existing.is_empty() || compact_uncertain_changed {
        for entity in &existing {
            commands.entity(entity).despawn();
        }
        if expanded {
            spawn_expanded_dock(
                &mut commands,
                dock,
                s,
                &identity,
                &summary,
                muted,
                &ui,
                &visible,
                &uncertain,
            );
            ui.rendered_transcript_ids = visible_ids;
        } else {
            spawn_compact_strip(
                &mut commands,
                dock,
                s,
                &identity,
                &summary,
                muted,
                compact_only,
                &uncertain,
            );
            ui.rendered_transcript_ids.clear();
        }
        ui.rendered_uncertain_ids = uncertain_ids;
        ui.rendered_shell = Some(key);
        return;
    }

    // Update live text/badges in-place without despawning PressBoxRoot or Board.
    for (mut text, mut color) in &mut widgets.play_texts {
        if text.0 != summary.play_status {
            text.0 = summary.play_status.clone();
        }
        let target_color = if summary.human_turn { INK } else { CREAM };
        if color.0 != target_color {
            color.0 = target_color;
        }
    }
    let play_bg = if summary.human_turn {
        PLAY_TURN_BG
    } else {
        WAIT_PILL_BG
    };
    for mut bg in &mut widgets.play_pills {
        if bg.0 != play_bg {
            bg.0 = play_bg;
        }
    }
    for mut text in &mut widgets.talk_texts {
        if text.0 != summary.talk_status {
            text.0 = summary.talk_status.clone();
        }
    }
    let talk_bg = talk_pill_color(&summary);
    for mut bg in &mut widgets.talk_pills {
        if bg.0 != talk_bg {
            bg.0 = talk_bg;
        }
    }
    let mute_word = if muted { "Unmute" } else { "Mute" };
    for mut label in &mut widgets.mute_labels {
        if label.0 != mute_word {
            label.0 = mute_word.to_owned();
        }
    }

    if !expanded {
        return;
    }

    let (draft_display, draft_color) = composer_display(&ui);
    for (mut text, mut color) in &mut widgets.draft_texts {
        if text.0 != draft_display {
            text.0 = draft_display.clone();
        }
        if color.0 != draft_color {
            color.0 = draft_color;
        }
    }
    let hint = composer_hint(&ui);
    for mut text in &mut widgets.hint_texts {
        if text.0 != hint {
            text.0 = hint.clone();
        }
    }
    let notice = notice_display(&ui);
    for mut text in &mut widgets.notice_texts {
        if text.0 != notice {
            text.0 = notice.clone();
        }
    }
    let target_border = BorderColor::all(if ui.composer_focused {
        GOLD
    } else {
        COMPOSER_UNFOCUSED_BORDER
    });
    for (mut border, mut scroll) in &mut widgets.composer_boxes {
        if *border != target_border {
            *border = target_border;
        }
        if scroll.y != ui.composer_scroll {
            scroll.y = ui.composer_scroll;
        }
    }

    if ui.rendered_uncertain_ids != uncertain_ids
        && let Ok((banner_entity, children)) = uncertain_banners.single()
    {
        if let Some(children) = children {
            for child in children.iter() {
                commands.entity(child).despawn();
            }
        }
        commands.entity(banner_entity).with_children(|banner| {
            populate_uncertain_banner(banner, &uncertain, s);
        });
        ui.rendered_uncertain_ids = uncertain_ids;
    }

    if let Ok((list_entity, children)) = transcript_lists.single() {
        let needs_populate = ui.rendered_transcript_ids != visible_ids
            || (visible_ids.is_empty() && children.is_none_or(|c| c.is_empty()));
        if needs_populate {
            if let Some(children) = children {
                for child in children.iter() {
                    commands.entity(child).despawn();
                }
            }
            commands.entity(list_entity).with_children(|list| {
                populate_transcript_list(list, &visible, muted, s);
            });
            ui.rendered_transcript_ids = visible_ids;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_rect_reserves_nothing_when_inactive_and_falls_back_to_compact_when_narrow() {
        let (stage, dock, compact_only) = stage_rect(Vec2::new(1080., 720.), false, true);
        assert_eq!(stage, Rect::new(0., 0., 1080., 720.));
        assert_eq!(dock, None);
        assert!(!compact_only);

        let (stage_closed, dock_closed, compact_closed) =
            stage_rect(Vec2::new(1080., 720.), true, false);
        assert_eq!(stage_closed, Rect::new(0., 0., 1080., 682.));
        assert_eq!(dock_closed, Some(Rect::new(0., 682., 1080., 720.)));
        assert!(!compact_closed);

        let (stage_open, dock_open, compact_open) = stage_rect(Vec2::new(1080., 720.), true, true);
        assert_eq!(stage_open, Rect::new(0., 0., 800., 720.));
        assert_eq!(dock_open, Some(Rect::new(800., 0., 1080., 720.)));
        assert!(!compact_open);

        let wide_scale = ui_scale(Vec2::new(3756., 2074.));
        let expected_dock_w = (280.0 * wide_scale).min(3756.0 * 0.28);
        let (stage_wide, dock_wide, compact_wide) = stage_rect(Vec2::new(3756., 2074.), true, true);
        assert!((stage_wide.width() - (3756.0 - expected_dock_w)).abs() < 0.5);
        assert!((dock_wide.unwrap().width() - expected_dock_w).abs() < 0.5);
        assert!(!compact_wide);

        let (stage_narrow, dock_narrow, compact_narrow) =
            stage_rect(Vec2::new(900., 720.), true, true);
        assert_eq!(stage_narrow, Rect::new(0., 0., 900., 682.));
        assert_eq!(dock_narrow, Some(Rect::new(0., 682., 900., 720.)));
        assert!(compact_narrow);
    }

    #[test]
    fn keyboard_preserves_held_modifiers_across_frames_so_ctrl_c_does_not_type_c() {
        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("ctrl-c.json");
        let game = Game::open_game_one(&save, Some(53)).unwrap();
        let config = super::super::ManagerConfig {
            choice_socket: dir.path().join("choice.sock"),
            talk_socket: dir.path().join("talk.sock"),
            human_talk_socket: dir.path().join("human-talk.sock"),
            companion_path: baseball_highlights_unfolded::manager::companion_path(&save),
            binding: baseball_highlights_unfolded::manager::ManagerBinding {
                club: Seat::NewYork,
                name: "Casey Stengel".into(),
                provider: "codex".into(),
            },
        };
        let runtime = ManagerRuntime::open(&game, Seat::SanFrancisco, config, None).unwrap();

        let mut app = App::new();
        app.add_message::<KeyboardInput>()
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(Session {
                game,
                seat: Seat::SanFrancisco,
            })
            .insert_resource(runtime)
            .insert_resource(PressBoxUi {
                open: true,
                composer_focused: true,
                ..default()
            })
            .add_systems(Update, keyboard);
        let dummy_window = app.world_mut().spawn_empty().id();

        // Frame 1: user presses and holds ControlLeft.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::ControlLeft);
        app.world_mut()
            .write_message(KeyboardInput {
                key_code: KeyCode::ControlLeft,
                logical_key: Key::Control,
                state: ButtonState::Pressed,
                text: None,
                repeat: false,
                window: dummy_window,
            })
            .unwrap();
        app.update();
        assert!(
            app.world()
                .resource::<ButtonInput<KeyCode>>()
                .pressed(KeyCode::ControlLeft),
            "held ControlLeft must remain pressed across frames"
        );

        // Frame 2: while ControlLeft is still held, user presses 'c'.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyC);
        app.world_mut()
            .write_message(KeyboardInput {
                key_code: KeyCode::KeyC,
                logical_key: Key::Character("c".into()),
                state: ButtonState::Pressed,
                text: Some("c".into()),
                repeat: false,
                window: dummy_window,
            })
            .unwrap();
        app.update();
        assert_eq!(
            app.world().resource::<PressBoxUi>().draft,
            "",
            "Ctrl+C across frames must not insert 'c' into draft"
        );
        assert!(
            !app.world()
                .resource::<ButtonInput<KeyCode>>()
                .just_pressed(KeyCode::KeyC),
            "just_pressed edge transition must still be cleared while composer is focused"
        );

        // Frame 3: user releases ControlLeft and types 'a'.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::ControlLeft);
        app.world_mut()
            .write_message(KeyboardInput {
                key_code: KeyCode::KeyA,
                logical_key: Key::Character("a".into()),
                state: ButtonState::Pressed,
                text: Some("a".into()),
                repeat: false,
                window: dummy_window,
            })
            .unwrap();
        app.update();
        assert_eq!(
            app.world().resource::<PressBoxUi>().draft,
            "a",
            "ordinary typing must resume once ControlLeft is released"
        );
    }

    #[test]
    fn talk_pill_color_matches_talk_status_priority_before_reconnect() {
        let make =
            |muted, has_uncertain, waiting_on_talk, unread_replies, talk_connected| StatusSummary {
                choice_connected: false,
                talk_connected,
                muted,
                unread_replies,
                waiting_on_play: false,
                waiting_on_talk,
                has_uncertain,
                play_status: String::new(),
                talk_status: String::new(),
                human_turn: true,
            };

        // Reopen with uncertain delivery before talk reconnect -> amber/warn, not muted-grey.
        assert_eq!(
            talk_pill_color(&make(false, true, true, 0, false)),
            TALK_UNCERTAIN_BG
        );
        // Waiting on reply before talk reconnect -> waiting gold, not muted-grey.
        assert_eq!(
            talk_pill_color(&make(false, false, true, 0, false)),
            TALK_WAIT_BG
        );
        // Unread reply before talk reconnect -> unread highlight, not muted-grey.
        assert_eq!(
            talk_pill_color(&make(false, false, false, 2, false)),
            TALK_UNREAD_BG
        );
        // Muted always takes top priority even when uncertain/waiting/unread/connected.
        assert_eq!(
            talk_pill_color(&make(true, true, true, 1, true)),
            TALK_MUTED_BG
        );
        // Idle and disconnected -> muted-grey ("Talk: Not joined").
        assert_eq!(
            talk_pill_color(&make(false, false, false, 0, false)),
            TALK_MUTED_BG
        );
        // Idle and connected -> ready green ("Talk: Ready").
        assert_eq!(
            talk_pill_color(&make(false, false, false, 0, true)),
            TALK_READY_BG
        );
    }

    #[test]
    fn play_status_after_game_two_waits_on_its_winner_to_continue_the_series() {
        use baseball_highlights_unfolded::{Action, Decision, OnDeckDestination, ResponseSource};

        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("seed-61-final-status.json");
        let mut game = Game::open_game_one(&save, Some(61)).unwrap();

        let held = |game: &Game, seat: Seat, serial: u8| {
            game.observe(seat).rosters[usize::from(seat == Seat::NewYork)]
                .hand
                .as_ref()
                .unwrap()
                .iter()
                .copied()
                .find(|card| card.identity.serial() == serial)
                .unwrap()
        };
        let commit = |game: &mut Game, seat: Seat, action: Action| {
            game.submit(game.observe(seat).submission(action)).unwrap();
        };

        let c11 = held(&game, Seat::SanFrancisco, 11);
        commit(
            &mut game,
            Seat::SanFrancisco,
            Action::SetOnDeck { card: c11 },
        );
        commit(&mut game, Seat::NewYork, Action::KeepSix);
        for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
            for (seat, serial) in [(Seat::SanFrancisco, sf), (Seat::NewYork, ny)] {
                let card = held(&game, seat, serial);
                commit(&mut game, seat, Action::PlayCard { card });
                match &game.observe(seat).decision {
                    Some(Decision::Glove { targets }) => {
                        let target = targets[0].target;
                        commit(&mut game, seat, Action::CancelHit { target });
                    }
                    Some(Decision::RemoveRunners { .. }) => {
                        commit(&mut game, seat, Action::RemoveRunners { bases: [false; 3] });
                    }
                    _ => {}
                }
            }
        }
        commit(
            &mut game,
            Seat::SanFrancisco,
            Action::PlayVisitorSave {
                source: ResponseSource::Lineup,
            },
        );
        let sf_x1 = held(&game, Seat::SanFrancisco, 15);
        let ny_x1 = held(&game, Seat::NewYork, 59);
        commit(
            &mut game,
            Seat::SanFrancisco,
            Action::PlayCard { card: sf_x1 },
        );
        commit(&mut game, Seat::NewYork, Action::PlayCard { card: ny_x1 });
        commit(
            &mut game,
            Seat::SanFrancisco,
            Action::PlaceOnDeck {
                destination: OnDeckDestination::Dugout,
            },
        );
        commit(&mut game, Seat::NewYork, Action::OpenBuyRound);
        commit(
            &mut game,
            Seat::NewYork,
            Action::ChooseOrder {
                first: Seat::SanFrancisco,
            },
        );
        let speedo = game.observe(Seat::SanFrancisco).offers[4]
            .as_ref()
            .unwrap()
            .player
            .card;
        commit(
            &mut game,
            Seat::SanFrancisco,
            Action::Sign {
                slot: 5,
                card: speedo,
            },
        );
        let Some(Decision::Demote { eligible }) = game.observe(Seat::SanFrancisco).decision else {
            panic!("SF demotion required");
        };
        commit(
            &mut game,
            Seat::SanFrancisco,
            Action::Demote {
                card: *eligible.last().unwrap(),
            },
        );
        commit(&mut game, Seat::SanFrancisco, Action::Pass);

        let sonic_bat = game.observe(Seat::NewYork).offers[3]
            .as_ref()
            .unwrap()
            .player
            .card;
        commit(
            &mut game,
            Seat::NewYork,
            Action::Sign {
                slot: 4,
                card: sonic_bat,
            },
        );
        let Some(Decision::Demote { eligible }) = game.observe(Seat::NewYork).decision else {
            panic!("NY demotion required");
        };
        commit(
            &mut game,
            Seat::NewYork,
            Action::Demote {
                card: *eligible.last().unwrap(),
            },
        );
        commit(&mut game, Seat::NewYork, Action::Pass);
        commit(&mut game, Seat::NewYork, Action::StartGame);
        commit(&mut game, Seat::SanFrancisco, Action::KeepSix);
        commit(&mut game, Seat::NewYork, Action::KeepSix);

        for (ny, sf) in [(49, 12), (99, 1), (55, 104), (46, 14), (58, 2), (56, 6)] {
            for (seat, serial) in [(Seat::NewYork, ny), (Seat::SanFrancisco, sf)] {
                let card = held(&game, seat, serial);
                commit(&mut game, seat, Action::PlayCard { card });
                match &game.observe(seat).decision {
                    Some(Decision::Glove { targets }) => {
                        let target = targets
                            .iter()
                            .find(|t| t.cancelled == baseball_highlights_unfolded::Hit::Double)
                            .unwrap_or(&targets[0])
                            .target;
                        commit(&mut game, seat, Action::CancelHit { target });
                    }
                    Some(Decision::RemoveRunners { .. }) => {
                        commit(
                            &mut game,
                            seat,
                            Action::RemoveRunners {
                                bases: [false, false, true],
                            },
                        );
                    }
                    _ => {}
                }
            }
        }
        commit(&mut game, Seat::NewYork, Action::DeclineVisitorSave);

        for human in [Seat::SanFrancisco, Seat::NewYork] {
            let sub = dir.path().join(format!("rt-{}", human.abbreviation()));
            let config = super::super::ManagerConfig {
                choice_socket: sub.join("choice.sock"),
                talk_socket: sub.join("talk.sock"),
                human_talk_socket: sub.join("human-talk.sock"),
                companion_path: sub.join("series.manager.json"),
                binding: baseball_highlights_unfolded::manager::ManagerBinding {
                    club: human.opponent(),
                    name: "Casey Stengel".into(),
                    provider: "codex".into(),
                },
            };
            let runtime = ManagerRuntime::open(&game, human, config, None).unwrap();
            let summary = status_summary(&game, human, &runtime, 0);
            // SF won Game 2 and opens the next Buy Round: the series is not over at 1-1.
            let winner = human == Seat::SanFrancisco;
            assert_eq!(summary.human_turn, winner);
            assert_eq!(summary.waiting_on_play, !winner);
            assert_ne!(summary.play_status, "Play: Final (SF 1 - NY 1)");
        }
    }

    #[test]
    fn play_status_reports_the_final_series_score_once_a_club_has_six_wins() {
        use baseball_highlights_unfolded::manager::ChoiceView;

        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("finished-series-status.json");
        let mut game = Game::open_game_one(&save, Some(5)).unwrap();
        // Play legal options, finishing each Buy Round at once, until the series ends.
        while !game.observe(Seat::SanFrancisco).series_over {
            let (seat, option) = [Seat::SanFrancisco, Seat::NewYork]
                .into_iter()
                .find_map(|seat| {
                    let options = ChoiceView::for_game(&game, seat).options;
                    let pass = options.iter().find(|option| option.id == "pass");
                    pass.or(options.first())
                        .cloned()
                        .map(|option| (seat, option))
                })
                .expect("a decision until the series ends");
            game.submit(game.observe(seat).submission(option.action))
                .unwrap();
        }
        let wins = game.observe(Seat::SanFrancisco).standing.unwrap().wins;
        assert!(wins.contains(&6) && wins.iter().all(|&won| won <= 6));
        for human in [Seat::SanFrancisco, Seat::NewYork] {
            let sub = dir.path().join(format!("rt-{}", human.abbreviation()));
            let config = super::super::ManagerConfig {
                choice_socket: sub.join("choice.sock"),
                talk_socket: sub.join("talk.sock"),
                human_talk_socket: sub.join("human-talk.sock"),
                companion_path: sub.join("series.manager.json"),
                binding: baseball_highlights_unfolded::manager::ManagerBinding {
                    club: human.opponent(),
                    name: "Casey Stengel".into(),
                    provider: "codex".into(),
                },
            };
            let runtime = ManagerRuntime::open(&game, human, config, None).unwrap();
            let summary = status_summary(&game, human, &runtime, 0);
            assert!(!summary.human_turn);
            assert!(!summary.waiting_on_play);
            assert_eq!(
                summary.play_status,
                format!("Play: Final (SF {} - NY {})", wins[0], wins[1])
            );
        }
    }

    #[test]
    fn drawable_text_normalizes_typographic_unicode_for_default_font() {
        assert_eq!(
            drawable_text(
                "Thanks, Skip. With two men on, that swing could\u{2019}ve turned our 2\u{2013}0 lead into a 3\u{2013}2 hole. That glove came in mighty handy."
            ),
            "Thanks, Skip. With two men on, that swing could've turned our 2-0 lead into a 3-2 hole. That glove came in mighty handy."
        );
        assert_eq!(
            drawable_text(
                "\u{201C}Nice play\u{201D} \u{2014} \u{2018}bold\u{2019}\u{2026} 2\u{00D7}3 \u{00B7} \u{2022} a\u{2014}b \u{200B}ok\u{00A0}⚾"
            ),
            "\"Nice play\" - 'bold'... 2x3 | * a - b ok ?"
        );
    }

    #[test]
    fn rendered_press_box_text_contains_only_supported_ascii_glyphs() {
        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("unicode-press-box.json");
        let game = Game::open_game_one(&save, Some(53)).unwrap();
        let companion_path = baseball_highlights_unfolded::manager::companion_path(&save);
        let binding = baseball_highlights_unfolded::manager::ManagerBinding {
            club: Seat::NewYork,
            name: "Casey \u{201C}Ol\u{2019}\u{201D} Stengel".into(),
            provider: "codex".into(),
        };
        let raw_reply = "Thanks, Skip. With two men on, that swing could\u{2019}ve turned our 2\u{2013}0 lead into a 3\u{2013}2 hole.";
        let raw_human = "That\u{2019}s a 3\u{2013}2 ballgame \u{2014} nice glove\u{2026}";
        {
            let public = baseball_highlights_unfolded::manager::PublicSnapshot::from_game(&game);
            let store = baseball_highlights_unfolded::manager::CompanionStore::open(
                &companion_path,
                &public.public.series,
                binding.clone(),
            )
            .unwrap();
            let mut host = baseball_highlights_unfolded::manager::TalkHost::<u8>::new(store);
            let now = std::time::Instant::now();
            let join = host.receive(&public, 1, r#"{"op":"join"}"#, now);
            let token = join[0].1["session"].as_str().unwrap().to_owned();
            let remark = serde_json::json!({
                "op": "remark",
                "session": token,
                "remark_id": "rem-unicode-1",
                "text": raw_reply,
            })
            .to_string();
            let remark_ans = host.receive(&public, 2, &remark, now);
            assert_eq!(remark_ans[0].1["status"], "remarked");
            let (ex_id, _) = host.human_say(&public, raw_human, now).unwrap();
            host.mark_uncertain(ex_id, "Socket closed \u{2014} couldn\u{2019}t confirm.")
                .unwrap();
        }
        let config = super::super::ManagerConfig {
            choice_socket: dir.path().join("choice.sock"),
            talk_socket: dir.path().join("talk.sock"),
            human_talk_socket: dir.path().join("human-talk.sock"),
            companion_path,
            binding,
        };
        let runtime = ManagerRuntime::open(&game, Seat::SanFrancisco, config, None).unwrap();

        let mut app = App::new();
        app.insert_resource(Session {
            game,
            seat: Seat::SanFrancisco,
        })
        .insert_resource(runtime)
        .insert_resource(PressBoxUi {
            open: true,
            composer_focused: true,
            draft: "Don\u{2019}t blink \u{2014} 2\u{2013}1".into(),
            notice: Some("Retry\u{2026} couldn\u{2019}t reach talk.".into()),
            ..default()
        })
        .add_systems(Update, draw);
        app.world_mut().spawn((
            PrimaryWindow,
            Window {
                resolution: (1440, 900).into(),
                ..default()
            },
        ));

        // Frame 1: initial expanded dock render.
        app.update();
        // Frame 2: in-place update path with fresh Unicode draft and notice.
        {
            let mut ui = app.world_mut().resource_mut::<PressBoxUi>();
            ui.draft = "Still 3\u{2013}2 \u{2014} let\u{2019}s go!".into();
            ui.notice = Some("Hold\u{2026} won\u{2019}t block play.".into());
        }
        app.update();

        // Raw UTF-8 text stays untouched in the companion transcript store.
        let stored: Vec<String> = app
            .world()
            .resource::<ManagerRuntime>()
            .record()
            .transcript
            .iter()
            .map(|msg| msg.text.clone())
            .collect();
        assert!(stored.iter().any(|text| text == raw_reply));
        assert!(stored.iter().any(|text| text == raw_human));

        // Every rendered Press Box Text entity uses only glyphs in Bevy's bundled default font.
        let world = app.world_mut();
        crate::tabletop::test_support::assert_supported_ui_glyphs(world);
        let mut texts: Vec<String> = world
            .query::<&Text>()
            .iter(world)
            .map(|text| text.0.clone())
            .collect();
        texts.sort();
        assert!(!texts.is_empty());
        assert!(
            texts
                .iter()
                .any(|t| t.contains("could've") && t.contains("2-0") && t.contains("3-2")),
            "expected normalized reply in rendered texts: {texts:#?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("Casey \"Ol'\" Stengel")),
            "expected normalized manager name in rendered texts: {texts:#?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("Still 3-2 - let's go!|")),
            "expected normalized in-place draft in rendered texts: {texts:#?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Hold... won't block play.")),
            "expected normalized in-place notice in rendered texts: {texts:#?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Socket closed - couldn't confirm.")),
            "expected normalized uncertain banner reason in rendered texts: {texts:#?}"
        );
    }

    #[test]
    fn provider_label_formats_claude_code_and_codex_and_renders_in_press_box() {
        assert_eq!(provider_display_label("claude-code"), "Claude Code");
        assert_eq!(provider_display_label("codex"), "Codex");
        assert_eq!(provider_display_label(""), "Manager");

        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("claude-label.json");
        let game = Game::open_game_one(&save, Some(61)).unwrap();
        let config = super::super::ManagerConfig {
            choice_socket: dir.path().join("choice.sock"),
            talk_socket: dir.path().join("talk.sock"),
            human_talk_socket: dir.path().join("human-talk.sock"),
            companion_path: baseball_highlights_unfolded::manager::companion_path(&save),
            binding: baseball_highlights_unfolded::manager::ManagerBinding {
                club: Seat::NewYork,
                name: "Casey Stengel".into(),
                provider: "claude-code".into(),
            },
        };
        let runtime = ManagerRuntime::open(&game, Seat::SanFrancisco, config, None).unwrap();

        let mut app = App::new();
        app.insert_resource(Session {
            game,
            seat: Seat::SanFrancisco,
        })
        .insert_resource(runtime)
        .insert_resource(PressBoxUi {
            open: true,
            ..default()
        })
        .add_systems(Update, draw);
        app.world_mut().spawn((
            PrimaryWindow,
            Window {
                resolution: (1080, 720).into(),
                ..default()
            },
        ));

        app.update();
        let world = app.world_mut();
        crate::tabletop::test_support::assert_supported_ui_glyphs(world);
        let texts: Vec<String> = world
            .query::<&Text>()
            .iter(world)
            .map(|text| text.0.clone())
            .collect();
        assert!(
            texts
                .iter()
                .any(|t| t == "Casey Stengel | NY | Claude Code"),
            "expected Claude Code identity header in Press Box texts: {texts:#?}"
        );
    }

    #[test]
    fn game_one_decided_status_hides_winner_and_held_turn_until_playback_settles() {
        use super::super::score_ribbon_test_helpers::{
            held_card, seed_61_deciding_extra_pair_checkpoint,
        };
        use baseball_highlights_unfolded::{Action, GameOneEnd};

        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("deciding-game-one.json");
        let _base = seed_61_deciding_extra_pair_checkpoint(&save);
        let pre_reveal = std::fs::read(&save).unwrap();

        for human in [Seat::SanFrancisco, Seat::NewYork] {
            let run_save = dir
                .path()
                .join(format!("deciding-{}.json", human.abbreviation()));
            std::fs::write(&run_save, &pre_reveal).unwrap();
            let game = Game::open_game_one(&run_save, Some(61)).unwrap();

            let sub = dir.path().join(format!("rt-{}", human.abbreviation()));
            let config = super::super::ManagerConfig {
                choice_socket: sub.join("choice.sock"),
                talk_socket: sub.join("talk.sock"),
                human_talk_socket: sub.join("human-talk.sock"),
                companion_path: sub.join("series.manager.json"),
                binding: baseball_highlights_unfolded::manager::ManagerBinding {
                    club: human.opponent(),
                    name: "Casey Stengel".into(),
                    provider: "codex".into(),
                },
            };
            let runtime = ManagerRuntime::open(&game, human, config, None).unwrap();
            let playback = super::super::play_motion::Playback::new(&game, human);

            let mut app = App::new();
            app.insert_resource(Session { game, seat: human })
                .insert_resource(runtime)
                .insert_resource(playback)
                .init_resource::<Time>()
                .insert_resource(PressBoxUi {
                    open: true,
                    ..default()
                })
                .add_systems(Update, (super::super::play_motion::advance, draw).chain());
            app.world_mut().spawn((
                PrimaryWindow,
                Window {
                    resolution: (1280, 800).into(),
                    ..default()
                },
            ));
            app.update();

            // Seal both deciding extra-inning cards to enter GameOneEnd::Decided with active playback.
            for (seat, serial) in [(Seat::SanFrancisco, 15), (Seat::NewYork, 58)] {
                let card = held_card(&app.world().resource::<Session>().game, seat, serial);
                let submission = app
                    .world()
                    .resource::<Session>()
                    .game
                    .observe(seat)
                    .submission(Action::PlayCard { card });
                app.world_mut()
                    .resource_mut::<Session>()
                    .game
                    .submit(submission)
                    .unwrap();
                app.update();
            }

            {
                let game = &app.world().resource::<Session>().game;
                let runtime = app.world().resource::<ManagerRuntime>();
                let playback = app
                    .world()
                    .resource::<super::super::play_motion::Playback>();
                assert!(
                    matches!(
                        game.observe(human).game_one_end,
                        Some(GameOneEnd::Decided {
                            winner: Seat::SanFrancisco
                        })
                    ),
                    "expected Game 1 decided for SF"
                );
                assert!(
                    playback.holds_outcome(),
                    "deciding playback must hold the Game 1 outcome"
                );

                // Direct status_summary_with_hold check while held: no winner/turn spoiler.
                let held = status_summary_with_hold(game, human, runtime, 0, true);
                assert!(!held.human_turn, "seat {human:?}: turn must be held");
                assert!(
                    !held.waiting_on_play,
                    "seat {human:?}: waiting_on_play must not spoil winner"
                );
                assert_eq!(held.play_status, "Play: Play in progress");

                // Settled status_summary_with_hold check once !outcome_held.
                let settled = status_summary_with_hold(game, human, runtime, 0, false);
                match human {
                    Seat::SanFrancisco => {
                        assert!(settled.human_turn);
                        assert!(!settled.waiting_on_play);
                        assert_eq!(settled.play_status, "Play: Your turn");
                    }
                    Seat::NewYork => {
                        assert!(!settled.human_turn);
                        assert!(settled.waiting_on_play);
                        assert_eq!(settled.play_status, "Play: Waiting on SF (not joined)");
                    }
                }
            }

            // Live rendered Press Box must show non-spoiling status while playback is held...
            let play_text = app
                .world_mut()
                .query_filtered::<&Text, With<PlayStatusText>>()
                .single(app.world())
                .unwrap()
                .0
                .clone();
            assert_eq!(play_text, "Play: Play in progress");
            crate::tabletop::test_support::assert_supported_ui_glyphs(app.world_mut());

            // ...and flip to the settled decision status as soon as playback settles.
            app.world_mut()
                .resource_mut::<super::super::play_motion::Playback>()
                .skip();
            app.update();
            let settled_text = app
                .world_mut()
                .query_filtered::<&Text, With<PlayStatusText>>()
                .single(app.world())
                .unwrap()
                .0
                .clone();
            let expected_settled = match human {
                Seat::SanFrancisco => "Play: Your turn",
                Seat::NewYork => "Play: Waiting on SF (not joined)",
            };
            assert_eq!(settled_text, expected_settled);
            crate::tabletop::test_support::assert_supported_ui_glyphs(app.world_mut());
        }
    }
}

#[cfg(test)]
mod strip_layout_tests {
    use super::*;
    use crate::tabletop::controls::Control;
    use bevy::{
        camera::{ComputedCameraValues, RenderTargetInfo},
        image::TextureAtlasPlugin,
        text::TextPlugin,
        ui::UiPlugin,
        window::WindowPlugin,
    };

    /// The Claude Code identity label the #307 captures showed.
    const IDENTITY: &str = "Casey Stengel | NY | Claude Code";

    /// Layout rounds each node to whole pixels, so a child can end a pixel past its
    /// parent; the two-game identity check allows the same.
    const ROUNDING: f32 = 1.5;

    /// The status texts `status_summary_with_hold` formats, written out by hand. Unread
    /// uses a two-digit count, wider than any count a game reaches.
    const TALK_STATUSES: [&str; 6] = [
        "Talk: Not joined",
        "Talk: Ready",
        "Talk: Waiting on reply",
        "Talk: Unread (99)",
        "Talk: Delivery uncertain",
        "Talk: Muted",
    ];
    const PLAY_STATUSES: [&str; 7] = [
        "Play: Your turn",
        "Play: Waiting on SF (not joined)",
        "Play: Waiting on SF (joined)",
        "Play: Final (SF 5 - NY 6)",
        "Play: Series complete",
        "Play: Play in progress",
        "Play: NY (joined)",
    ];

    /// The flags only colour the chips; the strings are what the layout measures.
    fn summary(play: &str, talk: &str) -> StatusSummary {
        StatusSummary {
            choice_connected: play.ends_with("(joined)"),
            talk_connected: talk == "Talk: Ready",
            muted: talk == "Talk: Muted",
            unread_replies: if talk == "Talk: Unread (99)" { 99 } else { 0 },
            waiting_on_play: play.starts_with("Play: Waiting"),
            waiting_on_talk: talk == "Talk: Waiting on reply",
            has_uncertain: talk == "Talk: Delivery uncertain",
            play_status: play.to_owned(),
            talk_status: talk.to_owned(),
            human_turn: play == "Play: Your turn",
        }
    }

    /// A laid-out text: its string and the rectangle it occupies.
    struct PlacedText {
        text: String,
        rect: Rect,
    }

    /// Where the closed strip's parts landed, in window pixels.
    struct StripLayout {
        dock: Rect,
        scale: f32,
        play_chip: Rect,
        talk_chip: Rect,
        /// The group holding the badge, identity and chips; it clips what overflows it.
        chip_group: Rect,
        buttons: Vec<Rect>,
        texts: Vec<PlacedText>,
    }

    impl StripLayout {
        fn text(&self, text: &str) -> &PlacedText {
            self.texts
                .iter()
                .find(|placed| placed.text == text)
                .unwrap_or_else(|| panic!("{text:?} is rendered in the strip"))
        }
    }

    fn rect_of(node: &ComputedNode, transform: &UiGlobalTransform) -> Rect {
        Rect::from_center_size(transform.translation, node.size())
    }

    /// Lays out the closed (compact) strip alone in a headless UI app at `size`.
    fn lay_out_compact_strip(size: UVec2, summary: &StatusSummary) -> StripLayout {
        let window_size = size.as_vec2();
        let (_, Some(dock), compact_only) = stage_rect(window_size, true, false) else {
            panic!("a manager game reserves a dock");
        };
        let scale = ui_scale(window_size);
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            ImagePlugin::default(),
            TextureAtlasPlugin,
            bevy::mesh::MeshPlugin,
            bevy::input::InputPlugin,
            bevy::input_focus::InputFocusPlugin,
            WindowPlugin {
                primary_window: None,
                ..default()
            },
            bevy::a11y::AccessibilityPlugin,
            bevy::picking::DefaultPickingPlugins,
            TextPlugin,
            bevy::camera::CameraPlugin,
            UiPlugin,
        ));
        let mut window = Window::default();
        window.resolution.set_physical_resolution(size.x, size.y);
        app.world_mut().spawn((window, PrimaryWindow));
        app.world_mut().spawn((
            Camera2d,
            Camera {
                computed: ComputedCameraValues {
                    target_info: Some(RenderTargetInfo {
                        physical_size: size,
                        scale_factor: 1.,
                    }),
                    ..default()
                },
                ..default()
            },
        ));
        let uncertain = PendingExchange {
            exchange_id: 1,
            prompt_message_id: 1,
            baseball_revision: 0,
            text: "Nice glove".into(),
            delivery_state: baseball_highlights_unfolded::manager::DeliveryState::Uncertain,
            uncertain_reason: None,
        };
        let uncertain: Vec<&PendingExchange> = if summary.has_uncertain {
            vec![&uncertain]
        } else {
            Vec::new()
        };
        app.finish();
        app.cleanup();
        {
            let world = app.world_mut();
            let mut commands = world.commands();
            spawn_compact_strip(
                &mut commands,
                dock,
                scale,
                IDENTITY,
                summary,
                summary.muted,
                compact_only,
                &uncertain,
            );
            world.flush();
        }
        app.update();
        app.update();

        let world = app.world_mut();
        let mut placed = world.query::<(&ComputedNode, &UiGlobalTransform)>();
        let mut rect = |world: &World, entity: Entity| {
            let (node, transform) = placed.get(world, entity).expect("a laid-out UI node");
            rect_of(node, transform)
        };
        let play = world
            .query_filtered::<(Entity, &ChildOf), With<PlayStatusPill>>()
            .single(world)
            .map(|(entity, parent)| (entity, parent.parent()))
            .expect("one Play chip");
        let talk = world
            .query_filtered::<Entity, With<TalkStatusPill>>()
            .single(world)
            .expect("one Talk chip");
        let button_entities: Vec<Entity> = world
            .query_filtered::<Entity, With<Control>>()
            .iter(world)
            .collect();
        let text_entities: Vec<(Entity, String)> = world
            .query::<(Entity, &Text)>()
            .iter(world)
            .map(|(entity, text)| (entity, text.0.clone()))
            .collect();
        StripLayout {
            dock,
            scale,
            play_chip: rect(world, play.0),
            talk_chip: rect(world, talk),
            chip_group: rect(world, play.1),
            buttons: button_entities
                .into_iter()
                .map(|entity| rect(world, entity))
                .collect(),
            texts: text_entities
                .into_iter()
                .map(|(entity, text)| PlacedText {
                    rect: rect(world, entity),
                    text,
                })
                .collect(),
        }
    }

    fn assert_strip_fits(size: UVec2, summary: &StatusSummary) {
        let laid = lay_out_compact_strip(size, summary);
        let context = format!(
            "{}x{} with {:?} and {:?}",
            size.x, size.y, summary.play_status, summary.talk_status
        );
        // One line of text is about 1.2 font sizes tall and two lines about 2.4, so
        // 1.5 font sizes separates them. Chip text is 12 design px; identity text 13.
        // The identity alone may give way: beside "Talk: Delivery uncertain" and its
        // Retry and Dismiss buttons it wraps at 1080 x 720 and 1280 x 800, inside the strip.
        for (text, font_px) in [
            (summary.play_status.as_str(), 12.),
            (summary.talk_status.as_str(), 12.),
        ] {
            let one_line = 1.5 * font_px * laid.scale;
            let height = laid.text(text).rect.height();
            assert!(
                height < one_line,
                "{text:?} is {height:.1} px tall, more than one line ({one_line:.1} px) ({context})"
            );
        }
        // Everything sits in the strip below its 2-design-px top border.
        let inside = Rect::new(
            laid.dock.min.x,
            laid.dock.min.y + 2. * laid.scale,
            laid.dock.max.x,
            laid.dock.max.y,
        );
        let parts = [("Play chip", laid.play_chip), ("Talk chip", laid.talk_chip)]
            .into_iter()
            .chain(laid.buttons.iter().map(|rect| ("button", *rect)))
            .chain(
                laid.texts
                    .iter()
                    .map(|placed| (placed.text.as_str(), placed.rect)),
            );
        for (part, rect) in parts {
            assert!(
                rect.min.x >= inside.min.x - ROUNDING
                    && rect.max.x <= inside.max.x + ROUNDING
                    && rect.min.y >= inside.min.y - ROUNDING
                    && rect.max.y <= inside.max.y + ROUNDING,
                "{part:?} at {rect:?} leaves the strip {inside:?} ({context})"
            );
        }
        // The chip group clips what overflows it, and the buttons follow it.
        for (part, rect) in [
            ("identity", laid.text(IDENTITY).rect),
            ("Play chip", laid.play_chip),
            ("Talk chip", laid.talk_chip),
        ] {
            assert!(
                rect.max.x <= laid.chip_group.max.x + ROUNDING,
                "the {part} at {rect:?} is clipped by its group {:?} ({context})",
                laid.chip_group
            );
        }
        for button in &laid.buttons {
            assert!(
                laid.chip_group.max.x <= button.min.x,
                "the chip group {:?} runs into a button at {button:?} ({context})",
                laid.chip_group
            );
        }
    }

    #[test]
    fn compact_strip_chips_stay_one_line_inside_the_strip_at_every_approved_size() {
        // 1280 x 800 is the default window, at a fractional scale of about 1.11 (#313).
        for size in [
            UVec2::new(1080, 720),
            UVec2::new(1280, 800),
            UVec2::new(3756, 2074),
        ] {
            for talk in TALK_STATUSES {
                for play in PLAY_STATUSES {
                    assert_strip_fits(size, &summary(play, talk));
                }
            }
        }
    }
}
