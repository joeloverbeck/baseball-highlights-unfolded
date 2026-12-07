use super::*;
use crate::tabletop::{card_focus, manager, market_transfer, test_support};
use baseball_highlights_unfolded::{
    Action, Card, CardId, Decision, Event, Game, ResponseSource, Seat, current_game_events,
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
    fs,
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use unfolded_agent_players::client::{Answer as ClientAnswer, Unanswered, request as socket_ask};
use unfolded_tabletop::seat::Seat as AgentSeat;

struct ExtraSeat {
    app: App,
    seat: AgentSeat<AgentTable>,
    window: Entity,
    camera: Entity,
}

impl ExtraSeat {
    fn open_sized(path: &Path, team: Seat, size: UVec2) -> Self {
        Self::open_inner(path, team, None, size)
    }

    fn open_with_manager_sized(
        path: &Path,
        team: Seat,
        config: manager::ManagerConfig,
        size: UVec2,
    ) -> Self {
        Self::open_inner(path, team, Some(config), size)
    }

    fn open_inner(
        path: &Path,
        team: Seat,
        config: Option<manager::ManagerConfig>,
        size: UVec2,
    ) -> Self {
        let game = Game::open_game_one(path, None).unwrap();
        let runtime = config.map(|cfg| {
            manager::ManagerRuntime::open(&game, team, cfg, None)
                .expect("open manager two-socket runtime")
        });
        let faces = (1..=60)
            .map(|serial| format!("ST-{serial:03}").parse::<CardId>().unwrap())
            .chain((61..=120).map(|serial| format!("FA-{serial:03}").parse::<CardId>().unwrap()));
        let (mut app, window) = test_support::tabletop(game, team, faces);
        if let Some(runtime) = runtime {
            app.insert_resource(runtime);
        }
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
            .init_resource::<super::super::press_box::PressBoxUi>();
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
            super::super::press_box::keyboard
                .after(InputSystems)
                .before(InputFocusSystems::Dispatch),
        );
        app.add_systems(
            Update,
            (
                manager::poll,
                super::super::press_box::sync,
                draw,
                super::super::press_box::draw,
                card_focus::interact,
                field::hand::present,
                field::glove::present,
            )
                .chain(),
        );
        app.add_systems(
            PostUpdate,
            super::super::press_box::sync_scroll.after(UiSystems::Layout),
        );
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

    fn type_text(&mut self, text: &str) {
        let window = self.window;
        for ch in text.chars() {
            let (key_code, logical_key, raw_text) = if ch == ' ' {
                (KeyCode::Space, Key::Space, Some(" ".into()))
            } else {
                let s = ch.to_string();
                (
                    KeyCode::KeyA,
                    Key::Character(s.clone().into()),
                    Some(s.into()),
                )
            };
            self.app
                .world_mut()
                .write_message(KeyboardInput {
                    key_code,
                    logical_key,
                    state: ButtonState::Pressed,
                    text: raw_text,
                    repeat: false,
                    window,
                })
                .unwrap();
        }
        self.app.update();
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

    fn human_say(&mut self, text: &str) -> u64 {
        let world = self.app.world_mut();
        world.resource_scope(|world, mut runtime: Mut<manager::ManagerRuntime>| {
            let session = world.resource::<Session>();
            runtime
                .human_say(&session.game, text)
                .expect("human talk accepted")
        })
    }

    fn send(&mut self, request: Value) -> Value {
        self.seat
            .respond(&mut self.app, &request.to_string())
            .expect("headless seat stays open")
    }

    fn observe_settled(&mut self) -> Value {
        let reply = self.send(json!({ "op": "observe" }));
        let settled = if reply["settled"].as_bool() == Some(true) {
            reply
        } else {
            let settled = self.send(json!({ "op": "settle", "steps": 6 }));
            assert_eq!(
                settled["settled"].as_bool(),
                Some(true),
                "seat should settle after refresh: {settled}"
            );
            settled
        };
        test_support::assert_supported_ui_glyphs(self.app.world_mut());
        settled
    }

    fn activate_choice(&mut self, choice: &str) -> Value {
        let view = self.observe_settled();
        let revision = view["revision"].as_u64().unwrap();
        let reply = self.send(json!({
            "op": "activate",
            "revision": revision,
            "choice": choice,
        }));
        assert_eq!(
            reply["status"].as_str(),
            Some("activated"),
            "activating choice {choice:?} failed: {reply}"
        );
        self.observe_settled()
    }

    fn activate_component(&mut self, component: &str) -> Value {
        let view = self.observe_settled();
        let revision = view["revision"].as_u64().unwrap();
        let reply = self.send(json!({
            "op": "activate",
            "revision": revision,
            "component": component,
        }));
        assert_eq!(
            reply["status"].as_str(),
            Some("activated"),
            "activating component {component:?} failed: {reply}"
        );
        self.observe_settled()
    }
}

struct PendingSocketCall {
    done: mpsc::Receiver<()>,
    handle: thread::JoinHandle<Result<ClientAnswer, Unanswered<&'static str>>>,
}

impl PendingSocketCall {
    fn start(socket: &Path, request: Value) -> Self {
        let socket = socket.to_path_buf();
        let line = request.to_string();
        let (tx, done) = mpsc::channel();
        let handle = thread::spawn(move || {
            let start = Instant::now();
            let result = socket_ask(&socket, &line, || {
                if start.elapsed() > Duration::from_secs(8) {
                    Err("socket request timed out")
                } else {
                    Ok(())
                }
            });
            let _ = tx.send(());
            result
        });
        Self { done, handle }
    }

    fn finish(self, seat: &mut ExtraSeat) -> Value {
        let start = Instant::now();
        while self.done.try_recv().is_err() {
            seat.app.update();
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "tabletop pump timed out waiting for socket reply"
            );
            thread::sleep(Duration::from_millis(2));
        }
        let answer = self
            .handle
            .join()
            .expect("socket client thread did not panic")
            .expect("socket request received answer");
        let mut bytes = Vec::new();
        answer.write_to(&mut bytes).expect("write socket answer");
        serde_json::from_slice(&bytes).expect("socket answer is valid JSON")
    }
}

fn socket_call(seat: &mut ExtraSeat, socket: &Path, request: Value) -> Value {
    PendingSocketCall::start(socket, request).finish(seat)
}

fn setup_seed_61_extra_inning_after_lineup_save(path: &Path) {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let held = |game: &Game, seat: Seat, serial: u8| -> Card {
        let idx = usize::from(seat == Seat::NewYork);
        game.observe(seat).rosters[idx]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .copied()
            .find(|c| c.identity.serial() == serial)
            .unwrap_or_else(|| panic!("expected serial {serial} in {seat:?} hand"))
    };
    let submit = |game: &mut Game, seat: Seat, action: Action| {
        game.submit(game.observe(seat).submission(action)).unwrap();
    };
    let sf_on_deck = held(&game, Seat::SanFrancisco, 11);
    submit(
        &mut game,
        Seat::SanFrancisco,
        Action::SetOnDeck { card: sf_on_deck },
    );
    submit(&mut game, Seat::NewYork, Action::KeepSix);
    for (sf_serial, ny_serial) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(Seat::SanFrancisco, sf_serial), (Seat::NewYork, ny_serial)] {
            let card = held(&game, seat, serial);
            submit(&mut game, seat, Action::PlayCard { card });
            let view = game.observe(seat);
            let follow_up = match &view.decision {
                Some(Decision::Glove { targets }) => Some(Action::CancelHit {
                    target: targets[0].target,
                }),
                Some(Decision::RemoveRunners { .. }) => {
                    Some(Action::RemoveRunners { bases: [false; 3] })
                }
                _ => None,
            };
            if let Some(action) = follow_up {
                submit(&mut game, seat, action);
            }
        }
    }
    submit(
        &mut game,
        Seat::SanFrancisco,
        Action::PlayVisitorSave {
            source: ResponseSource::Lineup,
        },
    );
}

fn rect_from_json(value: &Value) -> Rect {
    let arr = value.as_array().expect("rect json is [x, y, w, h]");
    let x = arr[0].as_f64().unwrap() as f32;
    let y = arr[1].as_f64().unwrap() as f32;
    let w = arr[2].as_f64().unwrap() as f32;
    let h = arr[3].as_f64().unwrap() as f32;
    Rect::new(x, y, x + w, y + h)
}

fn control_name(control: &Value) -> Option<String> {
    control["choice"]
        .as_str()
        .or_else(|| control["component"].as_str())
        .map(str::to_owned)
}

fn is_press_box_control(name: &str) -> bool {
    name.starts_with("press-box-")
}

fn assert_stage_controls_clear_of_dock(obs: &Value, context: &str) {
    let pb = &obs["table"]["press_box"];
    assert!(pb.is_object(), "expected press_box in observe ({context})");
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
        let Some(name) = control_name(control) else {
            continue;
        };
        if is_press_box_control(&name) {
            assert_eq!(
                control["on_screen"].as_bool(),
                Some(true),
                "Press Box control {name} must be on_screen ({context}): {control}"
            );
            continue;
        }
        assert_eq!(
            control["on_screen"].as_bool(),
            Some(true),
            "stage control {name} must be on_screen ({context}): {control}"
        );
        let pos = control["position"].as_array().unwrap();
        let x = pos[0].as_f64().unwrap() as f32;
        let y = pos[1].as_f64().unwrap() as f32;
        assert!(
            x >= stage.min.x - 1.0
                && x <= stage.max.x + 1.0
                && y >= stage.min.y - 1.0
                && y <= stage.max.y + 1.0,
            "stage control {name} at ({x}, {y}) must stay inside stage_rect {stage:?} ({context})"
        );
        let inside_dock = x > dock.min.x + 0.5
            && x < dock.max.x - 0.5
            && y > dock.min.y + 0.5
            && y < dock.max.y - 0.5;
        assert!(
            !inside_dock,
            "stage control {name} at ({x}, {y}) must not overlap dock_rect {dock:?} ({context})"
        );
    }
}

fn find_control<'a>(obs: &'a Value, name: &str) -> Option<&'a Value> {
    obs["table"]["controls"]
        .as_array()?
        .iter()
        .find(|c| control_name(c).as_deref() == Some(name))
}

fn stage_control_positions(obs: &Value) -> Vec<(String, [f64; 2])> {
    let mut out: Vec<_> = obs["table"]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|control| {
            let name = control_name(control)?;
            if is_press_box_control(&name) {
                return None;
            }
            let pos = control["position"].as_array()?;
            Some((name, [pos[0].as_f64().unwrap(), pos[1].as_f64().unwrap()]))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn extra_inning_layout_faces_symbol_help_pinch_hit_and_commit_at_both_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("seed-61-extra-layout.json");
    setup_seed_61_extra_inning_after_lineup_save(&save_path);

    // 1. Non-manager baseline at 1080x720 and 3756x2074 has no Press Box and keeps all extra controls on-screen.
    for &(w, h) in &[(1080u32, 720u32), (3756u32, 2074u32)] {
        let mut solo = ExtraSeat::open_sized(&save_path, Seat::SanFrancisco, UVec2::new(w, h));
        let obs = solo.observe_settled();
        assert!(obs["table"].get("press_box").is_none());
        let selected = solo.activate_component("inspect-ST-015");
        assert_eq!(
            find_control(&selected, "commit-extra-ST-015").and_then(|c| c["on_screen"].as_bool()),
            Some(true),
            "solo extra commit control must be on-screen at {w}x{h}"
        );
    }

    // 2. Manager-active tabletop for BOTH clubs (SF: 3-card hand + ST-015 + On Deck ST-011;
    //    NY: 3-card hand + ST-059 Pinch Hitter + Pinch Hit rail) at BOTH 1080x720 and 3756x2074,
    //    Press Box CLOSED and OPEN!
    for (tag, human_seat, opp_seat, opp_name, target_id, expect_pinch_hit) in [
        (
            "sf",
            Seat::SanFrancisco,
            Seat::NewYork,
            "Casey Stengel",
            "ST-015",
            false,
        ),
        (
            "ny",
            Seat::NewYork,
            Seat::SanFrancisco,
            "Bruce Bochy",
            "ST-059",
            true,
        ),
    ] {
        let club_save = dir.path().join(format!("seed-61-extra-layout-{tag}.json"));
        fs::copy(&save_path, &club_save).unwrap();
        let choice_sock = dir.path().join(format!("layout-{tag}-choice.sock"));
        let talk_sock = dir.path().join(format!("layout-{tag}-talk.sock"));
        let human_sock = dir.path().join(format!("layout-{tag}-human.sock"));
        let comp_path = companion_path(&club_save);
        let mut table = ExtraSeat::open_with_manager_sized(
            &club_save,
            human_seat,
            manager::ManagerConfig {
                choice_socket: choice_sock,
                talk_socket: talk_sock,
                human_talk_socket: human_sock,
                companion_path: comp_path,
                binding: ManagerBinding {
                    club: opp_seat,
                    name: opp_name.into(),
                    provider: "codex".into(),
                },
            },
            UVec2::new(1080, 720),
        );

        let initial = table.observe_settled();
        let hand = initial["observation"]["decision"]["hand"]
            .as_array()
            .expect("extra-inning PlayCard hand");
        assert_eq!(hand.len(), 3);
        let hand_ids: Vec<String> = hand
            .iter()
            .map(|p| p["card"]["identity"].as_str().unwrap().to_owned())
            .collect();
        assert!(
            hand_ids.iter().any(|id| id == target_id),
            "{tag}: expected {target_id} in extra hand {hand_ids:?}"
        );
        if expect_pinch_hit {
            let is_ph = hand
                .iter()
                .find(|p| p["card"]["identity"].as_str() == Some(target_id))
                .and_then(|p| p["pinch_hitter"].as_bool());
            assert_eq!(
                is_ph,
                Some(true),
                "{tag}: expected {target_id} to be pinch-hit eligible"
            );
        }

        for &(w, h) in &[(1080u32, 720u32), (3756u32, 2074u32)] {
            table.resize(UVec2::new(w, h));
            for open_dock in [false, true] {
                let current = table.observe_settled();
                if current["table"]["press_box"]["open"].as_bool() != Some(open_dock) {
                    let _ = table.activate_component("press-box-toggle");
                }
                let ctx = format!(
                    "{tag} {w}x{h} {}",
                    if open_dock {
                        "dock-open"
                    } else {
                        "strip-closed"
                    }
                );
                let obs = table.observe_settled();
                assert_eq!(obs["table"]["press_box"]["open"], open_dock);
                assert_eq!(obs["table"]["press_box"]["compact_only"], false);
                assert_stage_controls_clear_of_dock(&obs, &ctx);

                // All 3 printed card face controls exist and are on-screen inside stage_rect!
                for id in &hand_ids {
                    let ctrl = find_control(&obs, &format!("inspect-{id}")).unwrap_or_else(|| {
                        panic!("missing printed face control inspect-{id} ({ctx})")
                    });
                    assert_eq!(ctrl["on_screen"].as_bool(), Some(true));
                }

                // Select target card -> symbol help + Commit (+ Pinch Hit when eligible) all on-screen and clear!
                let selected = table.activate_component(&format!("inspect-{target_id}"));
                assert!(
                    selected["table"]["hand_inspection"].is_object(),
                    "symbol help must open on focus/selection for {target_id} ({ctx})"
                );
                assert!(
                    !selected["table"]["hand_inspection"]["symbols"]
                        .as_array()
                        .unwrap()
                        .is_empty(),
                    "symbol help must include printed symbols ({ctx})"
                );
                assert!(
                    find_control(&selected, &format!("commit-extra-{target_id}")).is_some(),
                    "commit-extra-{target_id} must be enabled after selecting hand card ({ctx})"
                );
                assert_stage_controls_clear_of_dock(&selected, &format!("{ctx} selected"));

                if expect_pinch_hit {
                    assert!(
                        find_control(&selected, "pinch-hit-options").is_some(),
                        "pinch-hit-options must be enabled for PH card {target_id} ({ctx})"
                    );
                    // Open Pinch Hit rail -> all rail choices & close button stay on-screen and clear of dock!
                    let ph_rail = table.activate_component("pinch-hit-options");
                    assert!(
                        find_control(&ph_rail, "play-normally").is_some(),
                        "Pinch Hit rail must expose play-normally ({ctx})"
                    );
                    assert!(
                        find_control(&ph_rail, "pinch-hit-lineup").is_some(),
                        "Pinch Hit rail must expose pinch-hit-lineup ({ctx})"
                    );
                    assert!(
                        find_control(&ph_rail, "close-pinch-hit").is_some(),
                        "Pinch Hit rail must expose close-pinch-hit ({ctx})"
                    );
                    assert_stage_controls_clear_of_dock(&ph_rail, &format!("{ctx} pinch-hit-rail"));

                    // Close Pinch Hit rail cleanly back to 3-card hand.
                    let back = table.activate_component("close-pinch-hit");
                    assert!(find_control(&back, &format!("inspect-{target_id}")).is_some());
                    assert_stage_controls_clear_of_dock(
                        &back,
                        &format!("{ctx} after-close-pinch-hit"),
                    );
                }

                // Verify Tab keyboard focus opens symbol help with dock open!
                if open_dock {
                    let tabbed = table.press_key("Tab");
                    assert!(
                        tabbed["table"]["focus"].is_object(),
                        "Tab must focus a card when dock is open and composer unfocused ({ctx})"
                    );
                    assert!(
                        tabbed["table"]["hand_inspection"].is_object(),
                        "Tab focus must display symbol help ({ctx})"
                    );
                }
            }
            // Return to closed strip before next size iteration.
            if table.observe_settled()["table"]["press_box"]["open"].as_bool() == Some(true) {
                let _ = table.activate_component("press-box-toggle");
            }
        }
    }
}

#[test]
fn extra_inning_talk_isolation_non_shift_reopen_with_outstanding_reply_and_joint_reveal() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("seed-61-extra-tabletop.json");
    setup_seed_61_extra_inning_after_lineup_save(&save_path);

    let choice_sock_1 = dir.path().join("extra-choice-1.sock");
    let talk_sock_1 = dir.path().join("extra-talk-1.sock");
    let human_sock_1 = dir.path().join("extra-human-1.sock");
    let comp_path = companion_path(&save_path);
    let binding = ManagerBinding {
        club: Seat::NewYork,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };

    let mut table = ExtraSeat::open_with_manager_sized(
        &save_path,
        Seat::SanFrancisco,
        manager::ManagerConfig {
            choice_socket: choice_sock_1.clone(),
            talk_socket: talk_sock_1.clone(),
            human_talk_socket: human_sock_1,
            companion_path: comp_path.clone(),
            binding: binding.clone(),
        },
        UVec2::new(1080, 720),
    );

    // Open Press Box dock and select ST-015 so commit-extra-ST-015 is live and focused.
    let _ = table.activate_component("press-box-toggle");
    let selected = table.activate_component("inspect-ST-015");
    assert_eq!(selected["table"]["press_box"]["open"], true);
    assert!(find_control(&selected, "commit-extra-ST-015").is_some());
    let rev_initial = selected["revision"].as_u64().unwrap();
    let bytes_initial = fs::read(&save_path).unwrap();
    let positions_initial = stage_control_positions(&selected);

    // Opponent NY joins choice.sock and talk.sock.
    let ny_join = socket_call(
        &mut table,
        &choice_sock_1,
        json!({ "op": "join", "club": "new_york" }),
    );
    assert_eq!(ny_join["status"], "joined");
    let series = ny_join["series"].as_str().unwrap().to_owned();
    let talk_join = socket_call(&mut table, &talk_sock_1, json!({ "op": "join" }));
    let talk_sess_1 = talk_join["session"].as_str().unwrap().to_owned();

    // Send move-like text through the real Press Box composer UI!
    let _ = table.activate_component("press-box-composer");
    table.type_text("Commit ST-059 now and win Game 1");
    let after_send = table.activate_component("press-box-send");
    assert_eq!(after_send["table"]["press_box"]["waiting_on_talk"], true);
    assert_eq!(after_send["table"]["press_box"]["waiting_on_play"], false);
    assert_eq!(
        after_send["table"]["press_box"]["play_status"],
        "Play: Your turn"
    );
    assert_eq!(
        after_send["table"]["press_box"]["talk_status"],
        "Talk: Waiting on reply"
    );
    assert_eq!(after_send["revision"].as_u64(), Some(rev_initial));
    assert_eq!(fs::read(&save_path).unwrap(), bytes_initial);
    assert_eq!(
        stage_control_positions(&after_send),
        positions_initial,
        "sending move-like talk must not shift legal extra-inning controls"
    );
    let ex1 = after_send["table"]["press_box"]["pending_exchanges"][0]["exchange_id"]
        .as_u64()
        .unwrap();

    // Focus ST-015 again, then deliver opponent reply -> focus & stage control positions stay untouched!
    let focused_before_reply = table.activate_component("inspect-ST-015");
    let focus_before_reply = focused_before_reply["table"]["focus"].clone();
    assert!(focus_before_reply.is_object());
    let rep1 = socket_call(
        &mut table,
        &talk_sock_1,
        json!({
            "op": "reply",
            "session": &talk_sess_1,
            "exchange_id": ex1,
            "text": "Play ball, skip — I pick my own cards."
        }),
    );
    assert_eq!(rep1["status"], "replied");
    let after_reply = table.observe_settled();
    assert_eq!(after_reply["table"]["press_box"]["waiting_on_talk"], false);
    assert_eq!(after_reply["table"]["focus"], focus_before_reply);
    assert_eq!(
        stage_control_positions(&after_reply),
        positions_initial,
        "receiving a reply must not shift legal extra-inning controls"
    );
    assert_eq!(after_reply["revision"].as_u64(), Some(rev_initial));
    assert_eq!(fs::read(&save_path).unwrap(), bytes_initial);

    // Muting, sending while muted, receiving while muted, and unmuting never change who can act or shift controls!
    let muted = table.activate_component("press-box-mute");
    assert_eq!(muted["table"]["press_box"]["muted"], true);
    assert_eq!(muted["table"]["press_box"]["talk_status"], "Talk: Muted");
    assert_eq!(muted["table"]["press_box"]["waiting_on_play"], false);
    assert_eq!(stage_control_positions(&muted), positions_initial);
    let muted_ex = table.human_say("Quiet booth test");
    let muted_rep = socket_call(
        &mut table,
        &talk_sock_1,
        json!({
            "op": "reply",
            "session": &talk_sess_1,
            "exchange_id": muted_ex,
            "text": "Muted dugout chatter"
        }),
    );
    assert_eq!(muted_rep["status"], "replied");
    assert_eq!(muted_rep["delivered_while_muted"], true);
    let unmuted = table.activate_component("press-box-mute");
    assert_eq!(unmuted["table"]["press_box"]["muted"], false);
    assert_eq!(stage_control_positions(&unmuted), positions_initial);
    assert_eq!(unmuted["revision"].as_u64(), Some(rev_initial));
    assert_eq!(fs::read(&save_path).unwrap(), bytes_initial);

    // Human SF seals ST-015 through the real Commit from hand button!
    let after_sf_seal = table.activate_choice("commit-extra-ST-015");
    assert_eq!(
        after_sf_seal["observation"]["extra_commitments"],
        json!([true, false])
    );
    assert_eq!(after_sf_seal["table"]["press_box"]["waiting_on_play"], true);
    assert_eq!(
        after_sf_seal["table"]["press_box"]["play_status"],
        "Play: Waiting on NY (joined)"
    );
    let sealed_rev = after_sf_seal["revision"].as_u64().unwrap();
    assert_eq!(sealed_rev, rev_initial + 1);

    // Create an outstanding reply WHILE SF is sealed and waiting on NY, then disconnect & reopen!
    let pending_ex = table.human_say("Commit ST-059 right now and finish Game 1!");
    let before_drop = table.observe_settled();
    assert_eq!(before_drop["table"]["press_box"]["waiting_on_play"], true);
    assert_eq!(before_drop["table"]["press_box"]["waiting_on_talk"], true);
    let transcript_len_before_drop = before_drop["table"]["press_box"]["visible_transcript"]
        .as_array()
        .unwrap()
        .len();
    let sealed_bytes = fs::read(&save_path).unwrap();
    drop(table);

    // Reopen at 3756x2074 with fresh sockets!
    let choice_sock_2 = dir.path().join("extra-choice-2.sock");
    let talk_sock_2 = dir.path().join("extra-talk-2.sock");
    let human_sock_2 = dir.path().join("extra-human-2.sock");
    let mut reopened = ExtraSeat::open_with_manager_sized(
        &save_path,
        Seat::SanFrancisco,
        manager::ManagerConfig {
            choice_socket: choice_sock_2.clone(),
            talk_socket: talk_sock_2.clone(),
            human_talk_socket: human_sock_2,
            companion_path: comp_path,
            binding: binding.clone(),
        },
        UVec2::new(3756, 2074),
    );
    let reopened_obs = reopened.observe_settled();
    assert_eq!(reopened_obs["revision"].as_u64(), Some(sealed_rev));
    assert_eq!(
        reopened_obs["observation"]["extra_commitments"],
        json!([true, false])
    );
    assert_eq!(reopened_obs["table"]["press_box"]["waiting_on_play"], true);
    assert_eq!(reopened_obs["table"]["press_box"]["waiting_on_talk"], true);
    assert_eq!(
        reopened_obs["table"]["press_box"]["manager"]["name"],
        binding.name
    );
    assert_eq!(
        reopened_obs["table"]["press_box"]["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        transcript_len_before_drop
    );
    assert_eq!(
        reopened_obs["table"]["press_box"]["pending_exchanges"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Reconnect NY on choice.sock and talk.sock.
    let wrong_club = socket_call(
        &mut reopened,
        &choice_sock_2,
        json!({ "op": "join", "club": "san_francisco" }),
    );
    assert_eq!(wrong_club["status"], "refused");
    let ny_join_2 = socket_call(
        &mut reopened,
        &choice_sock_2,
        json!({ "op": "join", "club": "new_york" }),
    );
    assert_eq!(ny_join_2["status"], "joined");
    let ny_player_2 = ny_join_2["player"].as_str().unwrap().to_owned();
    let talk_join_2 = socket_call(&mut reopened, &talk_sock_2, json!({ "op": "join" }));
    let talk_sess_2 = talk_join_2["session"].as_str().unwrap().to_owned();

    // Stale revision and wrong-series submissions refused without mutating series.json!
    let stale = socket_call(
        &mut reopened,
        &choice_sock_2,
        json!({
            "op": "choose",
            "player": &ny_player_2,
            "series": &series,
            "revision": sealed_rev - 1,
            "id": "commit-extra-ST-059"
        }),
    );
    assert_eq!(stale["status"], "refused");
    let wrong_series = socket_call(
        &mut reopened,
        &choice_sock_2,
        json!({
            "op": "choose",
            "player": &ny_player_2,
            "series": "00000000000000000000000000000000",
            "revision": sealed_rev,
            "id": "commit-extra-ST-059"
        }),
    );
    assert_eq!(wrong_series["status"], "refused");
    assert_eq!(fs::read(&save_path).unwrap(), sealed_bytes);

    // Open Press Box on reopened 3756x2074 table, deliver outstanding reply ONCE without shifting controls!
    let reopened_open = reopened.activate_component("press-box-toggle");
    assert_stage_controls_clear_of_dock(&reopened_open, "reopened waiting 3756x2074 open");
    let waiting_positions = stage_control_positions(&reopened_open);

    let pending_reply = socket_call(
        &mut reopened,
        &talk_sock_2,
        json!({
            "op": "reply",
            "session": &talk_sess_2,
            "exchange_id": pending_ex,
            "text": "Sealing my card now — see you at the reveal."
        }),
    );
    assert_eq!(pending_reply["status"], "replied");
    let dup_reply = socket_call(
        &mut reopened,
        &talk_sock_2,
        json!({
            "op": "reply",
            "session": &talk_sess_2,
            "exchange_id": pending_ex,
            "text": "Duplicate should be refused."
        }),
    );
    assert_eq!(dup_reply["status"], "refused");

    let after_pending_reply = reopened.observe_settled();
    assert_eq!(
        after_pending_reply["table"]["press_box"]["waiting_on_talk"],
        false
    );
    assert_eq!(
        after_pending_reply["table"]["press_box"]["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        transcript_len_before_drop + 1
    );
    assert_eq!(
        stage_control_positions(&after_pending_reply),
        waiting_positions,
        "delivering outstanding reply after reopen must not shift controls"
    );
    assert_eq!(fs::read(&save_path).unwrap(), sealed_bytes);

    // NY commits sealed ST-059 -> SINGLE joint reveal, Home (NY) resolves first -> NY 6-4 SF, SF $12, NY $9!
    let committed = socket_call(
        &mut reopened,
        &choice_sock_2,
        json!({
            "op": "choose",
            "player": &ny_player_2,
            "series": &series,
            "revision": sealed_rev,
            "id": "commit-extra-ST-059"
        }),
    );
    assert_eq!(committed["status"], "chosen");

    let final_obs = reopened.observe_settled();
    assert_eq!(final_obs["observation"]["final_runs"], json!([4, 6]));
    assert_eq!(
        final_obs["observation"]["game_one_end"],
        json!({ "status": "decided", "winner": "new_york" })
    );
    assert_eq!(final_obs["observation"]["revenue"][0]["total"], 12);
    assert_eq!(final_obs["observation"]["revenue"][1]["total"], 9);
    assert_stage_controls_clear_of_dock(&final_obs, "final scorebook 3756x2074 open");

    // Verify reveal happened once and Home (NY) resolved before Visitor (SF) on the saved game!
    let final_game = Game::open_game_one(&save_path, None).unwrap();
    let final_sf_obs = final_game.observe(Seat::SanFrancisco);
    let final_events = current_game_events(&final_sf_obs.events);
    let reveal_positions: Vec<usize> = final_events
        .iter()
        .enumerate()
        .filter_map(|(i, ev)| matches!(ev, Event::ExtraPairRevealed { .. }).then_some(i))
        .collect();
    assert_eq!(reveal_positions.len(), 1, "joint reveal must occur once");
    let tail = &final_events[reveal_positions[0]..];
    let first_ny = tail
        .iter()
        .position(|ev| {
            matches!(
                ev,
                Event::HitResolved {
                    seat: Seat::NewYork,
                    ..
                }
            )
        })
        .expect("NY Home resolves");
    let first_sf = tail
        .iter()
        .position(|ev| {
            matches!(
                ev,
                Event::HitResolved {
                    seat: Seat::SanFrancisco,
                    ..
                }
            )
        })
        .expect("SF Visitor resolves");
    assert!(
        first_ny < first_sf,
        "Home (NY) must resolve before Visitor (SF)"
    );
}
