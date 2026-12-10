use super::*;
use crate::tabletop::{card_focus, manager, market_transfer, press_box, revenue, test_support};
use baseball_highlights_unfolded::{
    CardId, Game, Seat,
    manager::{ManagerBinding, companion_path},
};
use bevy::{
    a11y::AccessibilityPlugin,
    camera::{ComputedCameraValues, RenderTargetInfo},
    image::TextureAtlasPlugin,
    input::{
        ButtonState, InputPlugin, InputSystems,
        keyboard::{Key, KeyboardInput},
    },
    input_focus::{InputFocusPlugin, InputFocusSystems},
    picking::DefaultPickingPlugins,
    text::TextPlugin,
    time::TimeUpdateStrategy,
    ui::{UiPlugin, UiSystems},
    window::WindowPlugin,
};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use unfolded_agent_players::client::{Answer as ClientAnswer, Unanswered, request as socket_ask};
use unfolded_tabletop::seat::Seat as AgentSeat;

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

struct HeadlessTwoGameSeat {
    app: App,
    seat: AgentSeat<AgentTable>,
    window: Entity,
    camera: Entity,
}

impl HeadlessTwoGameSeat {
    fn open(
        path: &Path,
        seed: Option<u64>,
        team: Seat,
        config: manager::ManagerConfig,
        size: UVec2,
    ) -> Self {
        let game = Game::open_game_one(path, seed).unwrap();
        let runtime =
            manager::ManagerRuntime::open(&game, team, config, None).expect("open manager runtime");
        let faces = (1..=60)
            .map(|serial| format!("ST-{serial:03}").parse::<CardId>().unwrap())
            .chain((61..=120).map(|serial| format!("FA-{serial:03}").parse::<CardId>().unwrap()));
        let (mut app, window) = test_support::tabletop(game, team, faces);
        app.insert_resource(runtime);
        app.world_mut()
            .get_mut::<Window>(window)
            .unwrap()
            .resolution
            .set_physical_resolution(size.x, size.y);
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            ImagePlugin::default(),
            TextureAtlasPlugin,
            bevy::mesh::MeshPlugin,
            InputPlugin,
            InputFocusPlugin,
            WindowPlugin {
                primary_window: None,
                ..default()
            },
            AccessibilityPlugin,
            DefaultPickingPlugins,
            TextPlugin,
            bevy::camera::CameraPlugin,
            UiPlugin,
        ));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO))
            .init_resource::<market_transfer::Playback>()
            .init_resource::<press_box::PressBoxUi>();
        let camera = app
            .world_mut()
            .spawn((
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
            ))
            .id();
        app.add_systems(
            PreUpdate,
            press_box::keyboard
                .after(InputSystems)
                .before(InputFocusSystems::Dispatch),
        );
        app.add_systems(
            Update,
            (
                manager::poll,
                press_box::sync,
                draw,
                press_box::draw,
                card_focus::interact,
                revenue::present,
                market::present,
                field::hand::present,
                field::glove::present,
            )
                .chain(),
        );
        app.add_systems(PostUpdate, press_box::sync_scroll.after(UiSystems::Layout));
        app.finish();
        app.cleanup();
        app.update();
        let seat = AgentSeat::new(AgentTable, &mut app, camera, None);
        Self {
            app,
            seat,
            window,
            camera,
        }
    }

    fn resize(&mut self, size: UVec2) {
        self.app
            .world_mut()
            .get_mut::<Window>(self.window)
            .unwrap()
            .resolution
            .set_physical_resolution(size.x, size.y);
        if let Some(mut camera) = self.app.world_mut().get_mut::<Camera>(self.camera) {
            camera.computed.target_info = Some(RenderTargetInfo {
                physical_size: size,
                scale_factor: 1.,
            });
        }
        self.app.update();
        self.app.update();
    }

    fn send(&mut self, request: Value) -> Value {
        self.seat
            .respond(&mut self.app, &request.to_string())
            .expect("headless seat stays open")
    }

    fn observe_settled(&mut self) -> Value {
        test_support::observe_settled_with_glyph_check(&mut self.app, &mut self.seat)
    }

    fn activate_component(&mut self, component: &str) -> Value {
        let view = self.observe_settled();
        let revision = view["revision"].as_u64().unwrap();
        let answer = self.send(json!({
            "op": "activate",
            "revision": revision,
            "component": component,
        }));
        assert_eq!(
            answer["status"].as_str(),
            Some("activated"),
            "activating component {component} failed: {answer}"
        );
        self.observe_settled()
    }

    fn activate_choice(&mut self, choice: &str) -> Value {
        let view = self.observe_settled();
        let revision = view["revision"].as_u64().unwrap();
        let answer = self.send(json!({
            "op": "activate",
            "revision": revision,
            "choice": choice,
        }));
        assert_eq!(
            answer["status"].as_str(),
            Some("activated"),
            "activating choice {choice} failed: {answer}"
        );
        self.observe_settled()
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            let s = ch.to_string();
            let logical_key = if ch == ' ' {
                Key::Space
            } else {
                Key::Character(s.clone().into())
            };
            self.app
                .world_mut()
                .write_message(KeyboardInput {
                    key_code: KeyCode::KeyA,
                    logical_key,
                    state: ButtonState::Pressed,
                    text: Some(s.into()),
                    repeat: false,
                    window: self.window,
                })
                .unwrap();
            self.app.update();
        }
    }

    fn press_key(&mut self, key: &str) -> Value {
        let view = self.observe_settled();
        let revision = view["revision"].as_u64().unwrap();
        let reply = self.send(json!({
            "op": "key",
            "revision": revision,
            "key": key,
        }));
        assert_eq!(
            reply["status"].as_str(),
            Some("pressed"),
            "pressing key {key:?} failed: {reply}"
        );
        self.observe_settled()
    }

    fn press_backspace(&mut self) {
        let window = self.window;
        self.app
            .world_mut()
            .write_message(KeyboardInput {
                key_code: KeyCode::Backspace,
                logical_key: Key::Backspace,
                state: ButtonState::Pressed,
                text: None,
                repeat: false,
                window,
            })
            .unwrap();
        self.app.update();
    }

    fn all_text_strings(&mut self) -> Vec<String> {
        let mut query = self.app.world_mut().query::<&Text>();
        query
            .iter(self.app.world())
            .map(|text| text.0.clone())
            .collect()
    }

    /// The Press Box UI scale at the window's current size.
    fn press_box_scale(&self) -> f32 {
        let win = self.app.world().get::<Window>(self.window).unwrap();
        press_box::ui_scale(Vec2::new(win.width(), win.height()))
    }

    /// Verify the Press Box identity label (`"<name> | <club> | Claude Code"`) is rendered,
    /// stays strictly inside `dock`, and fits on a single unwrapped line without clipping.
    fn assert_press_box_identity_fits(
        &mut self,
        expected_identity: &str,
        obs: &Value,
        context: &str,
    ) {
        let dock = rect_from_json(&obs["table"]["press_box"]["dock_rect"]);
        let scale = self.press_box_scale();
        let mut query = self
            .app
            .world_mut()
            .query::<(&Text, &ComputedNode, &UiGlobalTransform)>();
        let found: Vec<Rect> = query
            .iter(self.app.world())
            .filter(|(text, _, _)| text.0 == expected_identity)
            .map(|(_, node, tf)| laid_out(node, tf))
            .collect();
        assert!(
            !found.is_empty(),
            "expected Press Box identity label {expected_identity:?} in rendered UI ({context})"
        );
        let what = format!("Press Box identity {expected_identity:?}");
        for rect in found {
            assert!(
                rect.width() > 40.0 * scale && rect.height() > 6.0 * scale,
                "{what} has degenerate layout size {:?} ({context})",
                rect.size()
            );
            assert_inside_dock(&what, rect, dock, context);
            assert_one_line(&what, rect, 22.0 * scale, scale, context);
        }
    }

    /// Verify the closed compact strip's **Play** and **Talk** chips (#313): each chip
    /// stays inside `dock`, and each chip's text is one line high.
    fn assert_compact_strip_chips_fit(&mut self, obs: &Value, context: &str) {
        assert_eq!(
            obs["table"]["press_box"]["open"], false,
            "the compact strip shows only while the Press Box is closed ({context})"
        );
        let dock = rect_from_json(&obs["table"]["press_box"]["dock_rect"]);
        let scale = self.press_box_scale();
        // Chip text is 12 design px. One line is about 1.2 font sizes tall and two lines
        // about 2.4, so 1.5 font sizes separates them, as in the strip layout test.
        let one_line = 1.5 * 12.0 * scale;
        let world = self.app.world_mut();
        let chips = [
            (
                "Play chip",
                only_laid_out::<press_box::PlayStatusPill>(world, context),
                only_text::<press_box::PlayStatusText>(world, context),
            ),
            (
                "Talk chip",
                only_laid_out::<press_box::TalkStatusPill>(world, context),
                only_text::<press_box::TalkStatusText>(world, context),
            ),
        ];
        for (chip, pill, (text, text_rect)) in chips {
            let what = format!("{chip} {text:?}");
            assert_inside_dock(&what, pill, dock, context);
            assert_one_line(&what, text_rect, one_line, scale, context);
        }
    }

    fn play_human_regulation_card(
        &mut self,
        card_id: &str,
        remove_base: Option<u8>,
        prefer_cancel_double: bool,
    ) {
        let choice = format!("play-{card_id}");
        let view = self.observe_settled();
        if !has_choice(&view, &choice) {
            self.activate_component(&format!("inspect-{card_id}"));
        }
        let after = self.activate_choice(&choice);
        if let Some(glove_box) = select_glove_box(&after, prefer_cancel_double) {
            self.activate_component(&glove_box);
            self.activate_choice("commit-glove-target");
        } else if has_choice(&after, "commit-runner-targets") {
            if let Some(base) = remove_base {
                self.activate_component(&format!("runner-base-{base}"));
            }
            self.activate_choice("commit-runner-targets");
        }
    }

    fn play_sf_regulation_card(&mut self, card_id: &str, remove_base: Option<u8>) {
        self.play_human_regulation_card(card_id, remove_base, false);
    }
}

fn has_choice(reply: &Value, choice: &str) -> bool {
    reply["table"]["controls"]
        .as_array()
        .is_some_and(|controls| {
            controls
                .iter()
                .any(|c| c["choice"].as_str() == Some(choice))
        })
}

fn select_glove_box(reply: &Value, prefer_cancel_double: bool) -> Option<String> {
    if prefer_cancel_double
        && let Some(targets) = reply["observation"]["decision"]["targets"].as_array()
        && let Some(double_num) = targets.iter().find_map(|t| {
            (t["cancelled"].as_str() == Some("double"))
                .then(|| t["target"]["number"].as_u64())
                .flatten()
        })
    {
        let candidate = format!("glove-hit-box-{double_num}");
        if reply["table"]["controls"]
            .as_array()
            .is_some_and(|controls| {
                controls
                    .iter()
                    .any(|c| c["component"].as_str() == Some(candidate.as_str()))
            })
        {
            return Some(candidate);
        }
    }
    first_component_prefix(reply, "glove-hit-box-")
}

fn choice_positions(obs: &Value) -> Vec<(String, i64, i64)> {
    let mut positions: Vec<(String, i64, i64)> = obs["table"]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|control| {
            let choice = control["choice"].as_str()?.to_owned();
            let pos = control["position"].as_array()?;
            let x = pos[0].as_f64()?.round() as i64;
            let y = pos[1].as_f64()?.round() as i64;
            Some((choice, x, y))
        })
        .collect();
    positions.sort();
    positions
}

fn club_wire_name(seat: Seat) -> &'static str {
    match seat {
        SF => "san_francisco",
        NY => "new_york",
    }
}

fn opponent_choose(
    table: &mut HeadlessTwoGameSeat,
    choice_sock: &Path,
    player: &str,
    option_id: &str,
) {
    let obs = socket_call(
        table,
        choice_sock,
        json!({ "op": "observe", "player": player }),
    );
    assert_eq!(obs["status"], "observed");
    let series = obs["series"].as_str().unwrap().to_owned();
    let revision = obs["revision"].as_u64().unwrap();
    let chosen = socket_call(
        table,
        choice_sock,
        json!({
            "op": "choose",
            "player": player,
            "series": series,
            "revision": revision,
            "id": option_id,
        }),
    );
    assert_eq!(
        chosen["status"], "chosen",
        "Opponent choice '{option_id}' failed: {chosen}"
    );
    let _ = table.observe_settled();
}

fn opponent_play_regulation_card(
    table: &mut HeadlessTwoGameSeat,
    choice_sock: &Path,
    player: &str,
    card_id: &str,
    remove_base: Option<u8>,
    prefer_cancel_double: bool,
) {
    opponent_choose(table, choice_sock, player, &format!("play-{card_id}"));
    let obs = socket_call(
        table,
        choice_sock,
        json!({ "op": "observe", "player": player }),
    );
    let options = obs["view"]["options"].as_array().unwrap();
    if options.is_empty() {
        return;
    }
    let follow_id = if let Some(base) = remove_base {
        let wanted = format!("remove-runners-{base}");
        assert!(
            options.iter().any(|o| o["id"].as_str() == Some(&wanted)),
            "expected {wanted} in options {options:?}"
        );
        wanted
    } else if prefer_cancel_double {
        options
            .iter()
            .find(|o| {
                o["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("cancel-hit-"))
                    && o["label"].as_str().is_some_and(|l| l.contains("Double"))
            })
            .or_else(|| options.first())
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    } else if let Some(none_opt) = options
        .iter()
        .find(|o| o["id"].as_str() == Some("remove-runners-none"))
    {
        none_opt["id"].as_str().unwrap().to_owned()
    } else {
        options[0]["id"].as_str().unwrap().to_owned()
    };
    opponent_choose(table, choice_sock, player, &follow_id);
}

fn first_component_prefix(reply: &Value, prefix: &str) -> Option<String> {
    reply["table"]["controls"].as_array()?.iter().find_map(|c| {
        let name = c["component"].as_str()?;
        name.starts_with(prefix).then(|| name.to_owned())
    })
}

fn socket_call(table: &mut HeadlessTwoGameSeat, sock: &Path, request: Value) -> Value {
    let sock = sock.to_path_buf();
    let line = request.to_string();
    let (done_tx, done_rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let start = Instant::now();
        let result: Result<ClientAnswer, Unanswered<&'static str>> =
            socket_ask(&sock, &line, || {
                if start.elapsed() > Duration::from_secs(5) {
                    Err("timed out")
                } else {
                    Ok(())
                }
            });
        let _ = done_tx.send(());
        result
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    while done_rx.try_recv().is_err() {
        table.app.update();
        assert!(
            Instant::now() < deadline,
            "socket call timed out: {request}"
        );
        thread::sleep(Duration::from_millis(2));
    }
    let answer = handle
        .join()
        .expect("socket client thread did not panic")
        .expect("socket request received answer");
    let mut bytes = Vec::new();
    answer.write_to(&mut bytes).expect("write socket answer");
    table.app.update();
    serde_json::from_slice(&bytes).expect("socket answer is valid JSON")
}

/// A UI node's laid-out rectangle in window pixels.
fn laid_out(node: &ComputedNode, transform: &UiGlobalTransform) -> Rect {
    Rect::from_center_size(transform.translation, node.size())
}

/// The laid-out rectangle of the one node marked `C`.
fn only_laid_out<C: Component>(world: &mut World, context: &str) -> Rect {
    let mut query = world.query_filtered::<(&ComputedNode, &UiGlobalTransform), With<C>>();
    let rects: Vec<Rect> = query
        .iter(world)
        .map(|(node, tf)| laid_out(node, tf))
        .collect();
    assert_eq!(
        rects.len(),
        1,
        "expected one {} in the rendered UI ({context})",
        std::any::type_name::<C>()
    );
    rects[0]
}

/// The text and laid-out rectangle of the one text node marked `C`.
fn only_text<C: Component>(world: &mut World, context: &str) -> (String, Rect) {
    let mut query = world.query_filtered::<(&Text, &ComputedNode, &UiGlobalTransform), With<C>>();
    let texts: Vec<(String, Rect)> = query
        .iter(world)
        .map(|(text, node, tf)| (text.0.clone(), laid_out(node, tf)))
        .collect();
    assert_eq!(
        texts.len(),
        1,
        "expected one {} in the rendered UI ({context})",
        std::any::type_name::<C>()
    );
    texts.into_iter().next().unwrap()
}

/// `what` stays inside `dock`, within layout rounding.
fn assert_inside_dock(what: &str, rect: Rect, dock: Rect, context: &str) {
    assert!(
        rect.min.x >= dock.min.x - 1.5
            && rect.max.x <= dock.max.x + 1.5
            && rect.min.y >= dock.min.y - 1.5
            && rect.max.y <= dock.max.y + 1.5,
        "{what} bounds ({:?}..{:?}) overflow dock {dock:?} ({context})",
        rect.min,
        rect.max
    );
}

/// `what`'s text is no taller than `one_line`, so it has not wrapped.
fn assert_one_line(what: &str, rect: Rect, one_line: f32, scale: f32, context: &str) {
    assert!(
        rect.height() <= one_line,
        "{what} wrapped to multiple lines (height {:.1}px > {one_line:.1}px at scale {scale:.2}) ({context})",
        rect.height()
    );
}

fn rect_from_json(value: &Value) -> Rect {
    let arr = value.as_array().expect("rect array");
    let x = arr[0].as_f64().unwrap() as f32;
    let y = arr[1].as_f64().unwrap() as f32;
    let w = arr[2].as_f64().unwrap() as f32;
    let h = arr[3].as_f64().unwrap() as f32;
    Rect::new(x, y, x + w, y + h)
}

fn assert_dock_and_stage_clear(obs: &Value, context: &str) {
    let pb = &obs["table"]["press_box"];
    let stage = rect_from_json(&pb["stage_rect"]);
    let dock = rect_from_json(&pb["dock_rect"]);
    let overlap_x = stage.min.x.max(dock.min.x) < stage.max.x.min(dock.max.x) - 0.5;
    let overlap_y = stage.min.y.max(dock.min.y) < stage.max.y.min(dock.max.y) - 0.5;
    assert!(
        !(overlap_x && overlap_y),
        "stage_rect {stage:?} and dock_rect {dock:?} must not overlap ({context})"
    );
    let controls = obs["table"]["controls"].as_array().unwrap();
    for control in controls {
        let is_choice = control["choice"].is_string();
        if is_choice {
            assert_eq!(
                control["on_screen"].as_bool(),
                Some(true),
                "choice control {control} must be on_screen ({context})"
            );
            let pos = control["position"].as_array().unwrap();
            let x = pos[0].as_f64().unwrap() as f32;
            let y = pos[1].as_f64().unwrap() as f32;
            assert!(
                x >= stage.min.x - 1.0
                    && x <= stage.max.x + 1.0
                    && y >= stage.min.y - 1.0
                    && y <= stage.max.y + 1.0,
                "choice control {control} at ({x}, {y}) must stay inside stage_rect {stage:?} ({context})"
            );
        }
    }
}

#[test]
fn seed_61_full_two_games_through_tabletop_press_box_and_reopen_at_both_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let save = dir.path().join("seed-61-press-box.json");
    let comp = companion_path(&save);
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };

    // Session 1: fresh Seed 61 Game 1 through Game 2 Visitor Save.
    let c1 = dir.path().join("c1.sock");
    let t1 = dir.path().join("t1.sock");
    let h1 = dir.path().join("h1.sock");
    {
        let mut table = HeadlessTwoGameSeat::open(
            &save,
            Some(61),
            SF,
            manager::ManagerConfig {
                choice_socket: c1.clone(),
                talk_socket: t1.clone(),
                human_talk_socket: h1.clone(),
                companion_path: comp.clone(),
                binding: binding.clone(),
            },
            UVec2::new(1080, 720),
        );

        // Join opposing manager on choice.sock and talk.sock, and verify human-talk.sock status.
        let joined = socket_call(&mut table, &c1, json!({ "op": "join", "club": "new_york" }));
        assert_eq!(joined["status"], "joined");
        let ny_player = joined["player"].as_str().unwrap().to_owned();

        let talk_joined = socket_call(&mut table, &t1, json!({ "op": "join" }));
        assert_eq!(talk_joined["status"], "joined");
        let talk_session = talk_joined["session"].as_str().unwrap().to_owned();

        let human_status = socket_call(&mut table, &h1, json!({ "op": "status" }));
        assert_eq!(human_status["status"], "ok");
        assert_eq!(human_status["talk_connected"], true);

        // Opponent opens with a Press Box remark while dock is initially closed.
        let remark = socket_call(
            &mut table,
            &t1,
            json!({
                "op": "remark",
                "session": &talk_session,
                "remark_id": "opening-g1",
                "text": "Play ball in Game 1 from the Bronx dugout!"
            }),
        );
        assert_eq!(remark["status"], "remarked");

        // Toggle Press Box dock open -> verify dock open + send a message while SF opening
        // choice is pending -> commit SF choice BEFORE reply arrives!
        let opened = table.activate_component("press-box-toggle");
        assert_eq!(opened["table"]["press_box"]["open"], true);
        assert_dock_and_stage_clear(&opened, "g1 opening dock open 1080x720");

        let _ = table.activate_component("press-box-composer");
        table.type_text("Setting my On Deck right now—no peeking!");
        let after_send = table.activate_component("press-box-send");
        let ex_id = after_send["table"]["press_box"]["pending_exchanges"][0]["exchange_id"]
            .as_u64()
            .unwrap();
        assert_eq!(
            after_send["table"]["press_box"]["talk_status"],
            "Talk: Waiting on reply"
        );
        assert_eq!(
            after_send["table"]["press_box"]["play_status"],
            "Play: Your turn"
        );

        // Human SF commits ST-011 On Deck BEFORE the talk reply arrives!
        let _ = table.activate_component("inspect-ST-011");
        let after_on_deck = table.activate_choice("set-on-deck-ST-011");
        assert_eq!(
            after_on_deck["table"]["press_box"]["play_status"],
            "Play: Waiting on NY (joined)"
        );

        // Now talk manager replies AFTER human committed.
        let rep = socket_call(
            &mut table,
            &t1,
            json!({
                "op": "reply",
                "session": &talk_session,
                "exchange_id": ex_id,
                "text": "Wouldn't dream of peeking—On Deck stays face down."
            }),
        );
        assert_eq!(rep["status"], "replied");

        // Mute and unmute via Press Box button!
        let muted = table.activate_component("press-box-mute");
        assert_eq!(muted["table"]["press_box"]["muted"], true);
        assert_eq!(muted["table"]["press_box"]["talk_status"], "Talk: Muted");
        let unmuted = table.activate_component("press-box-mute");
        assert_eq!(unmuted["table"]["press_box"]["muted"], false);
        assert_eq!(unmuted["table"]["press_box"]["talk_status"], "Talk: Ready");

        // Toggle Press Box closed and back open cleanly.
        let closed = table.activate_component("press-box-toggle");
        assert_eq!(closed["table"]["press_box"]["open"], false);
        assert_dock_and_stage_clear(&closed, "g1 opening dock closed 1080x720");
        let reopened_dock = table.activate_component("press-box-toggle");
        assert_eq!(reopened_dock["table"]["press_box"]["open"], true);

        // NY completes Game 1 opening (KeepSix).
        opponent_choose(&mut table, &c1, &ny_player, "keep-six");

        // Game 1 regulation turns 1-6 -> 2-2 tie.
        for (sf_id, ny_id) in [
            ("ST-005", "ST-052"),
            ("ST-003", "ST-047"),
            ("ST-002", "ST-053"),
            ("ST-010", "ST-054"),
            ("ST-007", "ST-048"),
            ("ST-004", "ST-050"),
        ] {
            table.play_sf_regulation_card(sf_id, None);
            opponent_play_regulation_card(&mut table, &c1, &ny_player, ny_id, None, false);
        }

        // SF Visitor Save: Draw from Lineup -> stays 2-2, SF Lineup drops to 4.
        let _ = table.activate_choice("visitor-save-lineup");

        // Sealed Game 1 extra pair: SF commits ST-015, NY commits ST-059 -> NY wins 6-4.
        let _ = table.activate_component("inspect-ST-015");
        let _ = table.activate_choice("commit-extra-ST-015");
        opponent_choose(&mut table, &c1, &ny_player, "commit-extra-ST-059");

        // SF places unused On Deck ST-011 in Dugout; NY opens Buy Round & chooses SF buys first.
        let _ = table.activate_choice("on-deck-to-dugout");
        opponent_choose(&mut table, &c1, &ny_player, "open-buy-round");
        opponent_choose(&mut table, &c1, &ny_player, "choose-order-sf");

        // Earned Buy Round: SF signs Speedo 42 (FA-104) from slot 5, demotes ST-015, passes.
        let sf_shop = table.observe_settled();
        let speedo_instance = sf_shop["observation"]["offers"][4]["player"]["card"]["instance"]
            .as_u64()
            .unwrap();
        assert_eq!(
            sf_shop["observation"]["offers"][4]["player"]["card"]["identity"].as_str(),
            Some("FA-104")
        );
        let _ = table.activate_component("inspect-slot-5");
        let _ = table.activate_choice(&format!("sign-5-{speedo_instance}"));
        let with_dem = table.activate_component("inspect-ST-015");
        let demote_choice = with_dem["table"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|c| {
                let name = c["choice"].as_str()?;
                name.starts_with("demote-").then(|| name.to_owned())
            })
            .expect("demote choice for ST-015");
        let _ = table.activate_choice(&demote_choice);
        let _ = table.activate_choice("pass");

        // NY signs Sonic Bat (FA-099) from slot 4, demotes ST-059, passes, starts Game 2.
        opponent_choose(&mut table, &c1, &ny_player, "sign-slot-4-FA-099");
        opponent_choose(&mut table, &c1, &ny_player, "demote-ST-059");
        opponent_choose(&mut table, &c1, &ny_player, "pass");
        opponent_choose(&mut table, &c1, &ny_player, "start-game");

        // Game 2 opening: both KeepSix.
        let _ = table.activate_choice("keep-six");
        opponent_choose(&mut table, &c1, &ny_player, "keep-six");

        // Game 2 regulation turns 1-6 (NY Visitor acts first).
        opponent_play_regulation_card(&mut table, &c1, &ny_player, "ST-049", None, false);
        table.play_sf_regulation_card("ST-012", None);

        opponent_play_regulation_card(&mut table, &c1, &ny_player, "FA-099", None, false);
        table.play_sf_regulation_card("ST-001", None);

        opponent_play_regulation_card(&mut table, &c1, &ny_player, "ST-055", None, false);
        table.play_sf_regulation_card("FA-104", None);

        opponent_play_regulation_card(&mut table, &c1, &ny_player, "ST-046", None, true);
        table.play_sf_regulation_card("ST-014", None);

        opponent_play_regulation_card(&mut table, &c1, &ny_player, "ST-058", None, false);
        table.play_sf_regulation_card("ST-002", Some(3));

        opponent_play_regulation_card(&mut table, &c1, &ny_player, "ST-056", None, false);
        table.play_sf_regulation_card("ST-006", None);

        // Confirm we reached Game 2 Visitor Save before simulating restart!
        let at_save = table.observe_settled();
        assert_eq!(
            at_save["observation"]["game_one_end"],
            json!({ "status": "visitor_save" })
        );
        assert_eq!(
            at_save["table"]["press_box"]["visible_transcript"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }

    // Session 2 (reopen on saved series at Game 2 Visitor Save): finish Game 2 and inspect
    // the second final Scorebook + Press Box at BOTH 1080x720 and 3756x2074!
    let c2 = dir.path().join("c2.sock");
    let t2 = dir.path().join("t2.sock");
    let h2 = dir.path().join("h2.sock");
    {
        let mut reopened = HeadlessTwoGameSeat::open(
            &save,
            None,
            SF,
            manager::ManagerConfig {
                choice_socket: c2.clone(),
                talk_socket: t2.clone(),
                human_talk_socket: h2.clone(),
                companion_path: comp.clone(),
                binding: binding.clone(),
            },
            UVec2::new(1080, 720),
        );

        let joined2 = socket_call(
            &mut reopened,
            &c2,
            json!({ "op": "join", "club": "new_york" }),
        );
        let ny_player2 = joined2["player"].as_str().unwrap().to_owned();
        let talk2 = socket_call(&mut reopened, &t2, json!({ "op": "join" }));
        let talk_session2 = talk2["session"].as_str().unwrap().to_owned();

        // Press Box preserves full transcript across reopen!
        let pre_final = reopened.activate_component("press-box-toggle");
        assert_eq!(
            pre_final["table"]["press_box"]["visible_transcript"]
                .as_array()
                .unwrap()
                .len(),
            3
        );

        // NY declines Game 2 Visitor Save -> second final Scorebook!
        opponent_choose(&mut reopened, &c2, &ny_player2, "decline-visitor-save");

        // Opponent adds a post-final remark in the Press Box!
        let post = socket_call(
            &mut reopened,
            &t2,
            json!({
                "op": "remark",
                "session": &talk_session2,
                "remark_id": "final-g2",
                "text": "Split 1-1! Speedo 42 and Sonic Bat both earned their pay."
            }),
        );
        assert_eq!(post["status"], "remarked");

        // Verify second final Scorebook + Press Box at BOTH 1080x720 and 3756x2074!
        for &(w, h) in &[(1080u32, 720u32), (3756u32, 2074u32)] {
            reopened.resize(UVec2::new(w, h));
            let final_obs = reopened.observe_settled();
            assert_eq!(
                final_obs["table"]["stadium"]["prompt"].as_str(),
                Some("Game two final")
            );
            assert_eq!(
                final_obs["observation"]["results"],
                json!([
                    { "game": 1, "home": "new_york", "winner": "new_york", "runs": [4, 6] },
                    { "game": 2, "home": "san_francisco", "winner": "san_francisco", "runs": [3, 2] },
                ])
            );
            assert_eq!(
                final_obs["observation"]["standing"],
                json!({ "game": 2, "home": "san_francisco", "wins": [1, 1] })
            );
            assert_eq!(
                final_obs["table"]["press_box"]["play_status"].as_str(),
                Some("Play: Your turn")
            );
            assert_eq!(
                final_obs["table"]["press_box"]["visible_transcript"]
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
            assert_dock_and_stage_clear(&final_obs, &format!("second final open {w}x{h}"));
            for text in reopened.all_text_strings() {
                assert!(
                    !text.contains('\u{00b7}'),
                    "second final UI must not contain U+00B7 middle dot ({w}x{h}): {text:?}"
                );
            }
        }

        // Also check closed compact strip at second final!
        reopened.resize(UVec2::new(1080, 720));
        let final_closed = reopened.activate_component("press-box-toggle");
        assert_eq!(final_closed["table"]["press_box"]["open"], false);
        assert_eq!(
            final_closed["table"]["press_box"]["play_status"].as_str(),
            Some("Play: Your turn")
        );
        assert_dock_and_stage_clear(&final_closed, "second final closed 1080x720");
    }

    // Session 3 (reopen at the second final): verify Scorebook & Press Box continuity!
    let mut final_reopen = HeadlessTwoGameSeat::open(
        &save,
        None,
        SF,
        manager::ManagerConfig {
            choice_socket: dir.path().join("c3.sock"),
            talk_socket: dir.path().join("t3.sock"),
            human_talk_socket: dir.path().join("h3.sock"),
            companion_path: comp,
            binding,
        },
        UVec2::new(1080, 720),
    );
    let persisted_final = final_reopen.observe_settled();
    assert_eq!(
        persisted_final["table"]["stadium"]["prompt"].as_str(),
        Some("Game two final")
    );
    assert_eq!(
        persisted_final["table"]["press_box"]["play_status"].as_str(),
        Some("Play: Your turn")
    );
    assert_eq!(
        persisted_final["table"]["press_box"]["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

/// The approved window sizes: the minimum, the default 1280x800 window at its fractional
/// Press Box scale of about 1.11 (#313, #322), and the largest.
const APPROVED_SIZES: [(u32, u32); 3] = [(1080, 720), (1280, 800), (3756, 2074)];

/// Between Games 1 and 2, the series screen with the closed strip, at the default
/// 1280x800 window: the chips and the identity fit (#313, #322). Leaves the window at
/// 1080x720 and the Press Box open or closed as it found them.
fn assert_between_games_strip_fits(table: &mut HeadlessTwoGameSeat, expected_identity: &str) {
    let context = "claude between games 1 and 2 closed 1280x800";
    table.resize(UVec2::new(1280, 800));
    let mut between = table.observe_settled();
    let was_open = between["table"]["press_box"]["open"] == true;
    if was_open {
        between = table.activate_component("press-box-toggle");
    }
    assert_eq!(
        between["observation"]["next_game"]["game"].as_u64(),
        Some(2),
        "expected the between-games screen before Game 2 ({context})"
    );
    assert_dock_and_stage_clear(&between, context);
    table.assert_press_box_identity_fits(expected_identity, &between, context);
    table.assert_compact_strip_chips_fit(&between, context);
    if was_open {
        let _ = table.activate_component("press-box-toggle");
    }
    table.resize(UVec2::new(1080, 720));
}

fn run_seed_61_claude_code_press_box(human: Seat) {
    let opponent = human.opponent();
    // SF wins Game 2 and opens the next Buy Round: the series continues at 1-1.
    let continuing_status = if human == SF {
        "Play: Your turn"
    } else {
        "Play: Waiting on SF (joined)"
    };
    let reopened_status = if human == SF {
        "Play: Your turn"
    } else {
        "Play: Waiting on SF (not joined)"
    };
    let expected_identity = format!("Casey Stengel | {} | Claude Code", opponent.abbreviation());
    let dir = tempfile::tempdir().unwrap();
    let save = dir
        .path()
        .join(format!("seed-61-claude-pb-{}.json", human.abbreviation()));
    let comp = companion_path(&save);
    let binding = ManagerBinding {
        club: opponent,
        name: "Casey Stengel".into(),
        provider: "claude-code".into(),
    };

    // Session 1: fresh Seed 61 Game 1 through Game 2 Visitor Save.
    let c1 = dir.path().join("c1.sock");
    let t1 = dir.path().join("t1.sock");
    let h1 = dir.path().join("h1.sock");
    let opp_player: String;
    let ex_reopen: u64;
    {
        let mut table = HeadlessTwoGameSeat::open(
            &save,
            Some(61),
            human,
            manager::ManagerConfig {
                choice_socket: c1.clone(),
                talk_socket: t1.clone(),
                human_talk_socket: h1.clone(),
                companion_path: comp.clone(),
                binding: binding.clone(),
            },
            UVec2::new(1080, 720),
        );

        // 1. Verify "Claude Code" label fit, glyph support, non-overlap, Tab card focus,
        //    Buy Row inspection, and Escape behavior at every approved size, including the
        //    default 1280x800 window and its fractional Press Box scale (#313)!
        for (w, h) in APPROVED_SIZES {
            table.resize(UVec2::new(w, h));
            let closed = table.observe_settled();
            assert_eq!(closed["table"]["press_box"]["open"], false);
            assert_eq!(
                closed["table"]["press_box"]["manager"]["provider"],
                "claude-code"
            );
            assert_dock_and_stage_clear(&closed, &format!("claude opening closed {w}x{h}"));
            table.assert_press_box_identity_fits(
                &expected_identity,
                &closed,
                &format!("claude opening closed {w}x{h}"),
            );
            table
                .assert_compact_strip_chips_fit(&closed, &format!("claude opening closed {w}x{h}"));

            let opened = table.activate_component("press-box-toggle");
            assert_eq!(opened["table"]["press_box"]["open"], true);
            assert_dock_and_stage_clear(&opened, &format!("claude opening open {w}x{h}"));
            table.assert_press_box_identity_fits(
                &expected_identity,
                &opened,
                &format!("claude opening open {w}x{h}"),
            );

            // Tab focuses a card and opens card inspection while dock is open & composer unfocused.
            let tabbed = table.press_key("Tab");
            assert!(
                tabbed["table"]["focus"].is_object(),
                "Tab must focus a card with Claude Code dock open ({w}x{h})"
            );
            assert!(
                tabbed["table"]["hand_inspection"].is_object(),
                "card help must open via Tab with Claude Code dock open ({w}x{h})"
            );
            let buy_row = table.activate_component("inspect-buy-row");
            assert!(
                buy_row["table"]["controls"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["component"].as_str() == Some("close-inspection")),
                "Buy Row inspection must open with Claude Code dock open ({w}x{h})"
            );
            let back = table.press_key("Escape");
            assert!(
                back["table"]["controls"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["component"].as_str() == Some("inspect-buy-row")),
                "Escape must close Buy Row inspection when composer is unfocused ({w}x{h})"
            );
            assert_dock_and_stage_clear(&back, &format!("claude opening back {w}x{h}"));

            let closed_again = table.activate_component("press-box-toggle");
            assert_eq!(closed_again["table"]["press_box"]["open"], false);
        }

        // Back to 1080x720: test composer keyboard isolation (typing, Backspace, Tab, Escape)
        // and draft survival across dock toggle!
        table.resize(UVec2::new(1080, 720));
        let opened = table.activate_component("press-box-toggle");
        assert_eq!(opened["table"]["press_box"]["open"], true);
        let focus_before_typing = table.press_key("Tab")["table"]["focus"].clone();
        assert!(focus_before_typing.is_object());

        let focused = table.activate_component("press-box-composer");
        assert_eq!(focused["table"]["press_box"]["composer_focused"], true);
        table.type_text("Ready for pitch one!");
        table.press_backspace();
        let after_tab = table.press_key("Tab");
        assert_eq!(after_tab["table"]["press_box"]["composer_focused"], true);
        assert_eq!(
            after_tab["table"]["focus"], focus_before_typing,
            "Tab while composer focused must not move card_focus"
        );
        table.type_text("?");
        let blurred = table.press_key("Escape");
        assert_eq!(blurred["table"]["press_box"]["composer_focused"], false);
        assert_eq!(blurred["table"]["press_box"]["open"], true);
        assert_eq!(
            blurred["table"]["press_box"]["draft"],
            "Ready for pitch one?"
        );

        // Join Claude Code choice.sock and talk.sock with session IDs.
        let joined = socket_call(
            &mut table,
            &c1,
            json!({
                "op": "join",
                "club": club_wire_name(opponent),
                "session": "claude-choice-61",
            }),
        );
        assert_eq!(joined["status"], "joined");
        opp_player = joined["player"].as_str().unwrap().to_owned();

        let talk_joined = socket_call(
            &mut table,
            &t1,
            json!({
                "op": "join",
                "session_id": "claude-talk-61",
            }),
        );
        assert_eq!(talk_joined["status"], "joined");
        assert_eq!(talk_joined["view"]["manager"]["provider"], "claude-code");
        let talk_session = talk_joined["session"].as_str().unwrap().to_owned();

        // Send draft via Press Box while human opening decision is pending ->
        // verify baseball decision stays reachable and human commits BEFORE reply arrives!
        let after_send = table.activate_component("press-box-send");
        let ex1 = after_send["table"]["press_box"]["pending_exchanges"][0]["exchange_id"]
            .as_u64()
            .unwrap();
        assert_eq!(
            after_send["table"]["press_box"]["talk_status"],
            "Talk: Waiting on reply"
        );
        assert_eq!(
            after_send["table"]["press_box"]["play_status"],
            "Play: Your turn"
        );
        assert_dock_and_stage_clear(&after_send, "human turn while reply pending 1080x720");

        if human == SF {
            let _ = table.activate_component("inspect-ST-011");
            let after_commit = table.activate_choice("set-on-deck-ST-011");
            assert_eq!(
                after_commit["table"]["press_box"]["play_status"],
                "Play: Waiting on NY (joined)"
            );
            assert_eq!(
                after_commit["table"]["press_box"]["talk_status"],
                "Talk: Waiting on reply"
            );
            opponent_choose(&mut table, &c1, &opp_player, "keep-six");
        } else {
            let after_commit = table.activate_choice("keep-six");
            assert_eq!(
                after_commit["table"]["press_box"]["play_status"],
                "Play: Waiting on SF (joined)"
            );
            assert_eq!(
                after_commit["table"]["press_box"]["talk_status"],
                "Talk: Waiting on reply"
            );
            opponent_choose(&mut table, &c1, &opp_player, "set-on-deck-ST-011");
        }

        // At first human regulation turn (both 3756x2074 and 1080x720): verify incoming reply
        // does NOT shift legal baseball control coordinates or disturb active Tab card_focus!
        if human == NY {
            opponent_play_regulation_card(&mut table, &c1, &opp_player, "ST-005", None, false);
        }
        table.resize(UVec2::new(3756, 2074));
        let reg_wide = table.observe_settled();
        assert_dock_and_stage_clear(&reg_wide, "regulation reply pending 3756x2074");
        table.assert_press_box_identity_fits(
            &expected_identity,
            &reg_wide,
            "regulation reply pending 3756x2074",
        );

        let first_card_inspect = if human == SF {
            "inspect-ST-005"
        } else {
            "inspect-ST-052"
        };
        let _ = table.activate_component(first_card_inspect);
        let before_reply = table.press_key("Tab");
        let positions_before = choice_positions(&before_reply);
        let focus_before = before_reply["table"]["focus"].clone();
        assert!(!positions_before.is_empty());
        assert!(focus_before.is_object());

        let rep1 = socket_call(
            &mut table,
            &t1,
            json!({
                "op": "reply",
                "session": &talk_session,
                "exchange_id": ex1,
                "text": "Claude Code is ready—play ball!"
            }),
        );
        assert_eq!(rep1["status"], "replied");

        let after_reply = table.observe_settled();
        assert_eq!(
            choice_positions(&after_reply),
            positions_before,
            "incoming Claude Code reply must not shift baseball controls at 3756x2074"
        );
        assert_eq!(
            after_reply["table"]["focus"], focus_before,
            "incoming Claude Code reply must not disturb card_focus at 3756x2074"
        );
        assert_eq!(after_reply["table"]["press_box"]["waiting_on_talk"], false);
        table.resize(UVec2::new(1080, 720));

        // Exercise mute & unmute via Press Box button.
        let muted = table.activate_component("press-box-mute");
        assert_eq!(muted["table"]["press_box"]["muted"], true);
        assert_eq!(muted["table"]["press_box"]["talk_status"], "Talk: Muted");
        let unmuted = table.activate_component("press-box-mute");
        assert_eq!(unmuted["table"]["press_box"]["muted"], false);
        assert_eq!(unmuted["table"]["press_box"]["talk_status"], "Talk: Ready");

        // Finish Game 1 regulation turns 1-6 -> 2-2 tie.
        let g1_turns = [
            ("ST-005", "ST-052"),
            ("ST-003", "ST-047"),
            ("ST-002", "ST-053"),
            ("ST-010", "ST-054"),
            ("ST-007", "ST-048"),
            ("ST-004", "ST-050"),
        ];
        for (idx, &(sf_id, ny_id)) in g1_turns.iter().enumerate() {
            if human == SF {
                table.play_human_regulation_card(sf_id, None, false);
                opponent_play_regulation_card(&mut table, &c1, &opp_player, ny_id, None, false);
            } else {
                if idx > 0 {
                    opponent_play_regulation_card(&mut table, &c1, &opp_player, sf_id, None, false);
                }
                table.play_human_regulation_card(ny_id, None, false);
            }
        }

        // Visitor Save + Sealed extra pair -> NY 6-4 + Cleanup + Buy Round!
        if human == SF {
            let _ = table.activate_choice("visitor-save-lineup");
            let _ = table.activate_component("inspect-ST-015");
            let _ = table.activate_choice("commit-extra-ST-015");
            opponent_choose(&mut table, &c1, &opp_player, "commit-extra-ST-059");
            let _ = table.activate_choice("on-deck-to-dugout");
            opponent_choose(&mut table, &c1, &opp_player, "open-buy-round");
            opponent_choose(&mut table, &c1, &opp_player, "choose-order-sf");

            let sf_shop = table.observe_settled();
            let speedo_instance = sf_shop["observation"]["offers"][4]["player"]["card"]["instance"]
                .as_u64()
                .unwrap();
            let _ = table.activate_component("inspect-slot-5");
            let _ = table.activate_choice(&format!("sign-5-{speedo_instance}"));
            let with_dem = table.activate_component("inspect-ST-015");
            let demote_choice = with_dem["table"]["controls"]
                .as_array()
                .unwrap()
                .iter()
                .find_map(|c| {
                    let name = c["choice"].as_str()?;
                    name.starts_with("demote-").then(|| name.to_owned())
                })
                .expect("demote choice for ST-015");
            let _ = table.activate_choice(&demote_choice);
            let _ = table.activate_choice("pass");

            opponent_choose(&mut table, &c1, &opp_player, "sign-slot-4-FA-099");
            opponent_choose(&mut table, &c1, &opp_player, "demote-ST-059");
            opponent_choose(&mut table, &c1, &opp_player, "pass");
            assert_between_games_strip_fits(&mut table, &expected_identity);
            opponent_choose(&mut table, &c1, &opp_player, "start-game");
        } else {
            opponent_choose(&mut table, &c1, &opp_player, "visitor-save-lineup");
            let _ = table.activate_component("inspect-ST-059");
            let _ = table.activate_choice("commit-extra-ST-059");
            opponent_choose(&mut table, &c1, &opp_player, "commit-extra-ST-015");
            opponent_choose(&mut table, &c1, &opp_player, "place-on-deck-dugout");

            let _ = table.activate_choice("open-buy-round");
            let _ = table.activate_choice("buy-first-sf");
            opponent_choose(&mut table, &c1, &opp_player, "sign-slot-5-FA-104");
            opponent_choose(&mut table, &c1, &opp_player, "demote-ST-015");
            opponent_choose(&mut table, &c1, &opp_player, "pass");

            let ny_shop = table.observe_settled();
            let sonic_instance = ny_shop["observation"]["offers"][3]["player"]["card"]["instance"]
                .as_u64()
                .unwrap();
            assert_eq!(
                ny_shop["observation"]["offers"][3]["player"]["card"]["identity"].as_str(),
                Some("FA-099")
            );
            let _ = table.activate_component("inspect-slot-4");
            let _ = table.activate_choice(&format!("sign-4-{sonic_instance}"));
            let with_dem = table.activate_component("inspect-ST-059");
            let demote_choice = with_dem["table"]["controls"]
                .as_array()
                .unwrap()
                .iter()
                .find_map(|c| {
                    let name = c["choice"].as_str()?;
                    name.starts_with("demote-").then(|| name.to_owned())
                })
                .expect("demote choice for ST-059");
            let _ = table.activate_choice(&demote_choice);
            let _ = table.activate_choice("pass");
            assert_between_games_strip_fits(&mut table, &expected_identity);
            let _ = table.activate_choice("start-game-two");
        }

        // Game 2 opening: both KeepSix.
        let _ = table.activate_choice("keep-six");
        opponent_choose(&mut table, &c1, &opp_player, "keep-six");

        // Game 2 regulation turns 1-6 (NY acts first).
        let g2_turns: [(&str, &str, Option<u8>, bool); 6] = [
            ("ST-049", "ST-012", None, false),
            ("FA-099", "ST-001", None, false),
            ("ST-055", "FA-104", None, false),
            ("ST-046", "ST-014", None, true),
            ("ST-058", "ST-002", Some(3), false),
            ("ST-056", "ST-006", None, false),
        ];
        for (ny_id, sf_id, sf_remove, ny_cancel_double) in g2_turns {
            if human == SF {
                opponent_play_regulation_card(
                    &mut table,
                    &c1,
                    &opp_player,
                    ny_id,
                    None,
                    ny_cancel_double,
                );
                table.play_human_regulation_card(sf_id, sf_remove, false);
            } else {
                table.play_human_regulation_card(ny_id, None, ny_cancel_double);
                opponent_play_regulation_card(
                    &mut table,
                    &c1,
                    &opp_player,
                    sf_id,
                    sf_remove,
                    false,
                );
            }
        }

        // Leave one unanswered message at Game 2 Visitor Save to exercise reopen + press-box-retry!
        let _ = table.activate_component("press-box-composer");
        table.type_text("Back after the stretch?");
        let pending_before_restart = table.activate_component("press-box-send");
        ex_reopen =
            pending_before_restart["table"]["press_box"]["pending_exchanges"][0]["exchange_id"]
                .as_u64()
                .unwrap();
        assert_eq!(
            pending_before_restart["observation"]["game_one_end"],
            json!({ "status": "visitor_save" })
        );
    }

    // Session 2 (reopen at Game 2 Visitor Save): exercise reconnect, press-box-retry,
    // idempotent duplicate refusal, second final Scorebook, and "Claude Code" label fit
    // at every approved size (both open dock and closed compact strip)!
    let c2 = dir.path().join("c2.sock");
    let t2 = dir.path().join("t2.sock");
    let h2 = dir.path().join("h2.sock");
    {
        let mut reopened = HeadlessTwoGameSeat::open(
            &save,
            None,
            human,
            manager::ManagerConfig {
                choice_socket: c2.clone(),
                talk_socket: t2.clone(),
                human_talk_socket: h2.clone(),
                companion_path: comp.clone(),
                binding: binding.clone(),
            },
            UVec2::new(1080, 720),
        );

        let joined2 = socket_call(
            &mut reopened,
            &c2,
            json!({
                "op": "join",
                "club": club_wire_name(opponent),
                "player": &opp_player,
                "session": "claude-choice-61",
            }),
        );
        assert_eq!(joined2["status"], "joined");
        let opp_player2 = joined2["player"].as_str().unwrap().to_owned();
        let talk2 = socket_call(
            &mut reopened,
            &t2,
            json!({ "op": "join", "session_id": "claude-talk-61" }),
        );
        assert_eq!(talk2["status"], "joined");
        let talk_session2 = talk2["session"].as_str().unwrap().to_owned();

        // Uncertain exchange from restart exposes press-box-retry; retry + single reply works cleanly!
        let opened2 = reopened.activate_component("press-box-toggle");
        assert_eq!(
            opened2["table"]["press_box"]["uncertain_exchanges"][0]["exchange_id"],
            ex_reopen
        );
        let after_retry = reopened.activate_component("press-box-retry");
        assert!(
            after_retry["table"]["press_box"]["uncertain_exchanges"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let rep2 = socket_call(
            &mut reopened,
            &t2,
            json!({
                "op": "reply",
                "session": &talk_session2,
                "exchange_id": ex_reopen,
                "text": "Back in the booth for the final decision."
            }),
        );
        assert_eq!(rep2["status"], "replied");
        let dup_rep2 = socket_call(
            &mut reopened,
            &t2,
            json!({
                "op": "reply",
                "session": &talk_session2,
                "exchange_id": ex_reopen,
                "text": "No duplicate reply."
            }),
        );
        assert_eq!(dup_rep2["status"], "refused");
        assert_eq!(dup_rep2["reason"], "duplicate_exchange");

        // Decline Game 2 Visitor Save -> second final Scorebook (SF 3-2, 1-1 standing)!
        if human == NY {
            let _ = reopened.activate_choice("decline-visitor-save");
        } else {
            opponent_choose(&mut reopened, &c2, &opp_player2, "decline-visitor-save");
        }

        for (w, h) in APPROVED_SIZES {
            reopened.resize(UVec2::new(w, h));
            let final_open = reopened.observe_settled();
            assert_eq!(
                final_open["table"]["stadium"]["prompt"].as_str(),
                Some("Game two final")
            );
            assert_eq!(
                final_open["observation"]["results"],
                json!([
                    { "game": 1, "home": "new_york", "winner": "new_york", "runs": [4, 6] },
                    { "game": 2, "home": "san_francisco", "winner": "san_francisco", "runs": [3, 2] },
                ])
            );
            assert_eq!(
                final_open["observation"]["standing"],
                json!({ "game": 2, "home": "san_francisco", "wins": [1, 1] })
            );
            assert_eq!(
                final_open["table"]["press_box"]["play_status"].as_str(),
                Some(continuing_status)
            );
            assert_dock_and_stage_clear(&final_open, &format!("claude final open {w}x{h}"));
            reopened.assert_press_box_identity_fits(
                &expected_identity,
                &final_open,
                &format!("claude final open {w}x{h}"),
            );

            let final_closed = reopened.activate_component("press-box-toggle");
            assert_eq!(final_closed["table"]["press_box"]["open"], false);
            assert_dock_and_stage_clear(&final_closed, &format!("claude final closed {w}x{h}"));
            reopened.assert_press_box_identity_fits(
                &expected_identity,
                &final_closed,
                &format!("claude final closed {w}x{h}"),
            );
            reopened.assert_compact_strip_chips_fit(
                &final_closed,
                &format!("claude final closed {w}x{h}"),
            );
            for text in reopened.all_text_strings() {
                assert!(
                    !text.contains('\u{00b7}'),
                    "Claude Code Press Box must not contain U+00B7 ({w}x{h}): {text:?}"
                );
            }

            // Reopen dock for next resolution iteration.
            let _ = reopened.activate_component("press-box-toggle");
        }
    }

    // Session 3 (reopen at second final): verify Scorebook, "Claude Code" label & transcript persist!
    let mut final_reopen = HeadlessTwoGameSeat::open(
        &save,
        None,
        human,
        manager::ManagerConfig {
            choice_socket: dir.path().join("c3.sock"),
            talk_socket: dir.path().join("t3.sock"),
            human_talk_socket: dir.path().join("h3.sock"),
            companion_path: comp,
            binding,
        },
        UVec2::new(1080, 720),
    );
    let persisted = final_reopen.observe_settled();
    assert_eq!(
        persisted["table"]["stadium"]["prompt"].as_str(),
        Some("Game two final")
    );
    assert_eq!(
        persisted["table"]["press_box"]["manager"]["provider"],
        "claude-code"
    );
    assert_eq!(
        persisted["table"]["press_box"]["play_status"].as_str(),
        Some(reopened_status)
    );
    assert_eq!(
        persisted["table"]["press_box"]["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    final_reopen.assert_press_box_identity_fits(
        &expected_identity,
        &persisted,
        "claude final reopen compact 1080x720",
    );
}

#[test]
fn seed_61_claude_code_two_games_press_box_human_sf_at_every_approved_size() {
    run_seed_61_claude_code_press_box(SF);
}

#[test]
fn seed_61_claude_code_two_games_press_box_human_ny_at_every_approved_size() {
    run_seed_61_claude_code_press_box(NY);
}
