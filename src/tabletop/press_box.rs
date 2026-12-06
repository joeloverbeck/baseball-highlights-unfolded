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
    Game, Seat,
    manager::{ChatMessage, LONGEST_MESSAGE, Speaker},
};
use bevy::{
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
const HUMAN_BUBBLE_BG: Color = Color::srgb_u8(46, 68, 72);
const MANAGER_BUBBLE_BG: Color = Color::srgb_u8(236, 224, 198);
const PLAY_TURN_BG: Color = Color::srgb_u8(198, 152, 74);
const WAIT_PILL_BG: Color = Color::srgb_u8(54, 78, 84);
const TALK_READY_BG: Color = Color::srgb_u8(49, 98, 79);
const TALK_WAIT_BG: Color = Color::srgb_u8(146, 108, 44);
const TALK_MUTED_BG: Color = Color::srgb_u8(86, 86, 84);
const NOTICE_COLOR: Color = Color::srgb_u8(244, 180, 122);
const PRESS_BOX_LAYER: i32 = 20;
const SCROLL_STEP: f32 = 96.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct ShellKey {
    min_x: i32,
    min_y: i32,
    width: i32,
    height: i32,
    expanded: bool,
}

impl ShellKey {
    fn from_rect(rect: Rect, expanded: bool) -> Self {
        Self {
            min_x: rect.min.x.round() as i32,
            min_y: rect.min.y.round() as i32,
            width: rect.width().round() as i32,
            height: rect.height().round() as i32,
            expanded,
        }
    }
}

/// Separate UI state for the Combined Press Box so `Board` respawns and baseball commits
/// never lose Press Box state, and Press Box updates never respawn `Board` or disturb `card_focus`.
#[derive(Resource)]
pub(super) struct PressBoxUi {
    pub(super) open: bool,
    pub(super) composer_focused: bool,
    pub(super) draft: String,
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
}

impl Default for PressBoxUi {
    fn default() -> Self {
        Self {
            open: false,
            composer_focused: false,
            draft: String::new(),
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
    let strip_h = (h * 0.052).clamp(38.0, 54.0).min(h);
    let compact_stage = Rect::new(0.0, 0.0, w, (h - strip_h).max(0.0));
    let compact_dock = Rect::new(0.0, (h - strip_h).max(0.0), w, h);
    if !open {
        return (compact_stage, Some(compact_dock), false);
    }
    let dock_w = (w * 0.25).clamp(280.0, 440.0);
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
    pub(super) waiting_on_play: bool,
    pub(super) waiting_on_talk: bool,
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
    let opponent = human_seat.opponent();
    let human_has_decision = game.observe(human_seat).decision.is_some();
    let opponent_has_decision = game.observe(opponent).decision.is_some();
    let choice_connected = runtime.choice_connected();
    let talk_connected = runtime.talk_connected();
    let record = runtime.record();
    let waiting_on_play = !human_has_decision && opponent_has_decision;
    let waiting_on_talk = !record.muted && !record.pending_exchanges.is_empty();

    let joined_word = if choice_connected {
        "joined"
    } else {
        "not joined"
    };
    let play_status = if human_has_decision {
        "Play: Your turn".to_owned()
    } else if waiting_on_play {
        format!(
            "Play: Waiting on {} ({joined_word})",
            opponent.abbreviation()
        )
    } else {
        format!("Play: {} ({joined_word})", opponent.abbreviation())
    };

    let talk_status = if record.muted {
        "Talk: Muted".to_owned()
    } else if waiting_on_talk {
        "Talk: Waiting on reply".to_owned()
    } else if !talk_connected {
        "Talk: Not joined".to_owned()
    } else if unread_replies > 0 {
        format!("Talk: Unread ({unread_replies})")
    } else {
        "Talk: Ready".to_owned()
    };

    StatusSummary {
        choice_connected,
        talk_connected,
        waiting_on_play,
        waiting_on_talk,
        play_status,
        talk_status,
        human_turn: human_has_decision,
    }
}

fn provider_label(raw: &str) -> String {
    let mut chars = raw.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Manager".to_owned(),
    }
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
        "manager": record.manager,
        "notice": ui.notice,
    })
}

pub(super) fn shell_ready(world: &World, window_size: Vec2) -> bool {
    let Some(_) = world.get_resource::<ManagerRuntime>() else {
        return true;
    };
    let Some(ui) = world.get_resource::<PressBoxUi>() else {
        return false;
    };
    let (_, Some(dock), compact_only) = stage_rect(window_size, true, ui.open) else {
        return false;
    };
    let expected = ShellKey::from_rect(dock, ui.open && !compact_only);
    ui.rendered_shell == Some(expected)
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
            ui.notice = None;
            ui.pinned_to_bottom = true;
            ui.unread_replies = 0;
        }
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
                ui.draft.pop();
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
                        ui.notice = None;
                    }
                }
            }
            _ => {}
        }
    }
    ui.consumed_keys_this_frame = true;
    if let Some(mut keys) = keys {
        keys.reset_all();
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
    let delta = match event.unit {
        MouseScrollUnit::Line => -event.y * 32.0,
        MouseScrollUnit::Pixel => -event.y,
    };
    scroll_by(&mut ui, delta);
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

fn spawn_message_bubble(parent: &mut ChildSpawnerCommands, msg: &ChatMessage) {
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
                min_height: px(46.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(3.),
                padding: UiRect::all(px(8.)),
                border: UiRect::left(px(3.)),
                border_radius: BorderRadius::all(px(5.)),
                ..default()
            },
            BackgroundColor(bg),
            BorderColor::all(accent),
            Pickable::IGNORE,
        ))
        .with_children(|bubble| {
            bubble.spawn((
                Text::new(format!(
                    "{} ({}) · Rev {}",
                    msg.name,
                    msg.club.abbreviation(),
                    msg.baseball_revision
                )),
                TextFont {
                    font_size: FontSize::Px(11.),
                    ..default()
                },
                TextColor(header_color),
                Pickable::IGNORE,
            ));
            bubble.spawn((
                Text::new(msg.text.clone()),
                TextLayout::linebreak(LineBreak::WordOrCharacter),
                TextFont {
                    font_size: FontSize::Px(13.),
                    ..default()
                },
                TextColor(body_color),
                Pickable::IGNORE,
            ));
        });
}

fn spawn_compact_strip(
    commands: &mut Commands,
    dock: Rect,
    identity: &str,
    summary: &StatusSummary,
    muted: bool,
    compact_only: bool,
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
                padding: UiRect::axes(px(12.), px(4.)),
                border: UiRect::top(px(2.)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                column_gap: px(10.),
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
                        column_gap: px(10.),
                        overflow: Overflow::clip(),
                        flex_shrink: 1.,
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|left| {
                    left.spawn((
                        Node {
                            padding: UiRect::axes(px(8.), px(3.)),
                            border_radius: BorderRadius::all(px(4.)),
                            flex_shrink: 0.,
                            ..default()
                        },
                        BackgroundColor(INK),
                        Pickable::IGNORE,
                    ))
                    .with_children(|badge| {
                        controls::text(badge, "PRESS BOX", 12., GOLD);
                    });

                    controls::text(left, identity, 13., CREAM);

                    left.spawn((
                        PlayStatusPill,
                        Node {
                            padding: UiRect::axes(px(8.), px(3.)),
                            border_radius: BorderRadius::all(px(4.)),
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
                            TextFont {
                                font_size: FontSize::Px(12.),
                                ..default()
                            },
                            TextColor(if summary.human_turn { INK } else { CREAM }),
                            Pickable::IGNORE,
                        ));
                    });

                    left.spawn((
                        TalkStatusPill,
                        Node {
                            padding: UiRect::axes(px(8.), px(3.)),
                            border_radius: BorderRadius::all(px(4.)),
                            flex_shrink: 0.,
                            ..default()
                        },
                        BackgroundColor(talk_pill_color(muted, summary)),
                        Pickable::IGNORE,
                    ))
                    .with_children(|pill| {
                        pill.spawn((
                            TalkStatusText,
                            Text::new(summary.talk_status.clone()),
                            TextFont {
                                font_size: FontSize::Px(12.),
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
                        column_gap: px(8.),
                        flex_shrink: 0.,
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|right| {
                    let mute_id = controls::button(
                        right,
                        SeatName::Component("press-box-mute".into()),
                        mute_label,
                        Input::PressBoxMute,
                        PAPER,
                        Node {
                            padding: UiRect::axes(px(10.), px(5.)),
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
                                font_size: FontSize::Px(13.),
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
                            padding: UiRect::axes(px(12.), px(5.)),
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
                                font_size: FontSize::Px(13.),
                                ..default()
                            },
                            TextColor(INK),
                            Pickable::IGNORE,
                        ));
                    });
                });
        });
}

fn spawn_expanded_dock(
    commands: &mut Commands,
    dock: Rect,
    identity: &str,
    summary: &StatusSummary,
    muted: bool,
    ui: &PressBoxUi,
    visible: &[&ChatMessage],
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
                row_gap: px(8.),
                padding: UiRect::all(px(10.)),
                border: UiRect::left(px(2.)),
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
                    row_gap: px(6.),
                    padding: UiRect::all(px(8.)),
                    border_radius: BorderRadius::all(px(6.)),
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
                            column_gap: px(6.),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|top| {
                        controls::text(top, "PRESS BOX", 14., GOLD);
                        top.spawn((
                            Node {
                                column_gap: px(6.),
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
                                    padding: UiRect::axes(px(8.), px(4.)),
                                    justify_content: JustifyContent::Center,
                                    ..default()
                                },
                            );
                            btns.commands().entity(mute_id).with_children(|btn| {
                                btn.spawn((
                                    MuteButtonLabel,
                                    Text::new(mute_label),
                                    TextFont {
                                        font_size: FontSize::Px(12.),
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
                                    padding: UiRect::axes(px(8.), px(4.)),
                                    justify_content: JustifyContent::Center,
                                    ..default()
                                },
                            );
                            btns.commands().entity(close_id).with_children(|btn| {
                                btn.spawn((
                                    ToggleButtonLabel,
                                    Text::new("Close"),
                                    TextFont {
                                        font_size: FontSize::Px(12.),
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
                        font_size: FontSize::Px(13.),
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
                            column_gap: px(6.),
                            row_gap: px(4.),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|pills| {
                        pills
                            .spawn((
                                PlayStatusPill,
                                Node {
                                    padding: UiRect::axes(px(7.), px(3.)),
                                    border_radius: BorderRadius::all(px(4.)),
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
                                        font_size: FontSize::Px(11.5),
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
                                    padding: UiRect::axes(px(7.), px(3.)),
                                    border_radius: BorderRadius::all(px(4.)),
                                    ..default()
                                },
                                BackgroundColor(talk_pill_color(muted, summary)),
                                Pickable::IGNORE,
                            ))
                            .with_children(|pill| {
                                pill.spawn((
                                    TalkStatusText,
                                    Text::new(summary.talk_status.clone()),
                                    TextFont {
                                        font_size: FontSize::Px(11.5),
                                        ..default()
                                    },
                                    TextColor(CREAM),
                                    Pickable::IGNORE,
                                ));
                            });
                    });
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
                controls::text(bar, "Public transcript", 12., FIELD_LABEL);
                bar.spawn((
                    Node {
                        column_gap: px(6.),
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|scroll_btns| {
                    let up_id = controls::button(
                        scroll_btns,
                        SeatName::Component("press-box-scroll-up".into()),
                        "Up",
                        Input::PressBoxScroll(-SCROLL_STEP),
                        PAPER,
                        Node {
                            padding: UiRect::axes(px(8.), px(3.)),
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                    );
                    scroll_btns.commands().entity(up_id).with_children(|btn| {
                        controls::text(btn, "Up", 11.5, INK);
                    });
                    let down_id = controls::button(
                        scroll_btns,
                        SeatName::Component("press-box-scroll-down".into()),
                        "Down",
                        Input::PressBoxScroll(SCROLL_STEP),
                        PAPER,
                        Node {
                            padding: UiRect::axes(px(8.), px(3.)),
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                    );
                    scroll_btns.commands().entity(down_id).with_children(|btn| {
                        controls::text(btn, "Down", 11.5, INK);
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
                    border_radius: BorderRadius::all(px(6.)),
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
                            row_gap: px(6.),
                            padding: UiRect::all(px(6.)),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|list| {
                        populate_transcript_list(list, visible, muted);
                    });
            });

            // 4. Separate composer box at bottom of dock
            root.spawn((
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(6.),
                    padding: UiRect::top(px(6.)),
                    border: UiRect::top(px(1.)),
                    ..default()
                },
                BorderColor::all(COMPOSER_UNFOCUSED_BORDER),
                Pickable::IGNORE,
            ))
            .with_children(|composer| {
                composer.spawn((
                    NoticeText,
                    Text::new(ui.notice.clone().unwrap_or_default()),
                    TextLayout::linebreak(LineBreak::WordOrCharacter),
                    TextFont {
                        font_size: FontSize::Px(11.5),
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
                        min_height: px(54.),
                        max_height: px(96.),
                        padding: UiRect::all(px(8.)),
                        border: UiRect::all(px(2.)),
                        overflow: Overflow::clip_y(),
                        ..default()
                    },
                );
                let (draft_display, draft_color) = composer_display(ui);
                composer
                    .commands()
                    .entity(box_id)
                    .insert((
                        ComposerBox,
                        BorderColor::all(if ui.composer_focused {
                            GOLD
                        } else {
                            COMPOSER_UNFOCUSED_BORDER
                        }),
                    ))
                    .with_children(|box_node| {
                        box_node.spawn((
                            ComposerDraftText,
                            Text::new(draft_display),
                            TextLayout::linebreak(LineBreak::WordOrCharacter),
                            TextFont {
                                font_size: FontSize::Px(13.),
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
                                font_size: FontSize::Px(11.),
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
                                padding: UiRect::axes(px(14.), px(5.)),
                                justify_content: JustifyContent::Center,
                                ..default()
                            },
                        );
                        footer.commands().entity(send_id).with_children(|btn| {
                            controls::text(btn, "Send", 13., INK);
                        });
                    });
            });
        });
}

fn populate_transcript_list(
    list: &mut ChildSpawnerCommands,
    visible: &[&ChatMessage],
    muted: bool,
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
                font_size: FontSize::Px(12.5),
                ..default()
            },
            TextColor(FIELD_LABEL),
            Pickable::IGNORE,
        ));
    } else {
        for msg in visible {
            spawn_message_bubble(list, msg);
        }
    }
}

fn talk_pill_color(muted: bool, summary: &StatusSummary) -> Color {
    if muted || !summary.talk_connected {
        TALK_MUTED_BG
    } else if summary.waiting_on_talk {
        TALK_WAIT_BG
    } else {
        TALK_READY_BG
    }
}

fn composer_display(ui: &PressBoxUi) -> (String, Color) {
    if ui.composer_focused {
        (format!("{}|", ui.draft), CREAM)
    } else if !ui.draft.is_empty() {
        (ui.draft.clone(), PAPER)
    } else {
        ("Click to write a public message...".into(), FIELD_LABEL)
    }
}

fn composer_hint(ui: &PressBoxUi) -> String {
    if ui.composer_focused {
        format!(
            "Enter sends · Esc blurs ({}/{})",
            ui.draft.chars().count(),
            LONGEST_MESSAGE
        )
    } else {
        format!("{}/{}", ui.draft.chars().count(), LONGEST_MESSAGE)
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn draw(
    mut commands: Commands,
    session: Res<Session>,
    runtime: Option<Res<ManagerRuntime>>,
    press_box: Option<ResMut<PressBoxUi>>,
    window: Single<&Window, With<PrimaryWindow>>,
    existing: Query<Entity, With<PressBoxRoot>>,
    transcript_lists: Query<(Entity, Option<&Children>), With<TranscriptList>>,
    mut play_texts: Query<
        (&mut Text, &mut TextColor),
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
    mut play_pills: Query<&mut BackgroundColor, (With<PlayStatusPill>, Without<TalkStatusPill>)>,
    mut talk_texts: Query<
        &mut Text,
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
    mut talk_pills: Query<&mut BackgroundColor, (With<TalkStatusPill>, Without<PlayStatusPill>)>,
    mut mute_labels: Query<
        &mut Text,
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
    mut draft_texts: Query<
        (&mut Text, &mut TextColor),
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
    mut hint_texts: Query<
        &mut Text,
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
    mut notice_texts: Query<
        &mut Text,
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
    mut composer_boxes: Query<&mut BorderColor, With<ComposerBox>>,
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
        return;
    };

    let size = Vec2::new(window.width(), window.height());
    let (_, Some(dock), compact_only) = stage_rect(size, true, ui.open) else {
        return;
    };
    let expanded = ui.open && !compact_only;
    let key = ShellKey::from_rect(dock, expanded);
    let summary = status_summary(&session.game, session.seat, &runtime, ui.unread_replies);
    let record = runtime.record();
    let muted = record.muted;
    let identity = format!(
        "{} · {} · {}",
        record.manager.name,
        record.manager.club.abbreviation(),
        provider_label(&record.manager.provider)
    );

    let visible = runtime.visible_transcript();
    let visible_ids: Vec<u64> = visible.iter().map(|msg| msg.message_id).collect();
    if ui.rendered_shell != Some(key) || existing.is_empty() {
        for entity in &existing {
            commands.entity(entity).despawn();
        }
        if expanded {
            spawn_expanded_dock(
                &mut commands,
                dock,
                &identity,
                &summary,
                muted,
                &ui,
                &visible,
            );
            ui.rendered_transcript_ids = visible_ids;
        } else {
            spawn_compact_strip(
                &mut commands,
                dock,
                &identity,
                &summary,
                muted,
                compact_only,
            );
            ui.rendered_transcript_ids.clear();
        }
        ui.rendered_shell = Some(key);
        return;
    }

    // Update live text/badges in-place without despawning PressBoxRoot or Board.
    for (mut text, mut color) in &mut play_texts {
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
    for mut bg in &mut play_pills {
        if bg.0 != play_bg {
            bg.0 = play_bg;
        }
    }
    for mut text in &mut talk_texts {
        if text.0 != summary.talk_status {
            text.0 = summary.talk_status.clone();
        }
    }
    let talk_bg = talk_pill_color(muted, &summary);
    for mut bg in &mut talk_pills {
        if bg.0 != talk_bg {
            bg.0 = talk_bg;
        }
    }
    let mute_word = if muted { "Unmute" } else { "Mute" };
    for mut label in &mut mute_labels {
        if label.0 != mute_word {
            label.0 = mute_word.to_owned();
        }
    }

    if !expanded {
        return;
    }

    let (draft_display, draft_color) = composer_display(&ui);
    for (mut text, mut color) in &mut draft_texts {
        if text.0 != draft_display {
            text.0 = draft_display.clone();
        }
        if color.0 != draft_color {
            color.0 = draft_color;
        }
    }
    let hint = composer_hint(&ui);
    for mut text in &mut hint_texts {
        if text.0 != hint {
            text.0 = hint.clone();
        }
    }
    let notice = ui.notice.clone().unwrap_or_default();
    for mut text in &mut notice_texts {
        if text.0 != notice {
            text.0 = notice.clone();
        }
    }
    let target_border = BorderColor::all(if ui.composer_focused {
        GOLD
    } else {
        COMPOSER_UNFOCUSED_BORDER
    });
    for mut border in &mut composer_boxes {
        if *border != target_border {
            *border = target_border;
        }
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
                populate_transcript_list(list, &visible, muted);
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

        let (stage_wide, dock_wide, compact_wide) = stage_rect(Vec2::new(3756., 2074.), true, true);
        assert_eq!(stage_wide, Rect::new(0., 0., 3316., 2074.));
        assert_eq!(dock_wide, Some(Rect::new(3316., 0., 3756., 2074.)));
        assert!(!compact_wide);

        let (stage_narrow, dock_narrow, compact_narrow) =
            stage_rect(Vec2::new(900., 720.), true, true);
        assert_eq!(stage_narrow, Rect::new(0., 0., 900., 682.));
        assert_eq!(dock_narrow, Some(Rect::new(0., 682., 900., 720.)));
        assert!(compact_narrow);
    }
}
