use super::*;
use crate::tabletop::{card_focus, manager, market_transfer, press_box, revenue, test_support};
use baseball_highlights_unfolded::{
    Action, Card, CardId, Decision, Game, Observation, Seat,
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

struct HeadlessBuySeat {
    app: App,
    seat: AgentSeat<AgentTable>,
    window: Entity,
    camera: Entity,
}

impl HeadlessBuySeat {
    fn open_inner(
        path: &Path,
        team: Seat,
        config: Option<manager::ManagerConfig>,
        size: UVec2,
    ) -> Self {
        let game = Game::open_game_one(path, None).unwrap();
        let runtime = config.map(|cfg| {
            manager::ManagerRuntime::open(&game, team, cfg, None).expect("open manager runtime")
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

    fn all_text_strings(&mut self) -> Vec<String> {
        let mut query = self.app.world_mut().query::<&Text>();
        query
            .iter(self.app.world())
            .map(|text| text.0.clone())
            .collect()
    }
}

fn socket_call(table: &mut HeadlessBuySeat, sock: &Path, request: Value) -> Value {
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

fn rect_from_json(value: &Value) -> Rect {
    let arr = value.as_array().expect("rect array");
    let x = arr[0].as_f64().unwrap() as f32;
    let y = arr[1].as_f64().unwrap() as f32;
    let w = arr[2].as_f64().unwrap() as f32;
    let h = arr[3].as_f64().unwrap() as f32;
    Rect::new(x, y, x + w, y + h)
}

fn assert_stage_clear_and_controls_inside_stage(
    obs: &Value,
    context: &str,
    include_components: &[&str],
) {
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
        let comp = control["component"].as_str();
        let is_press_box = comp.is_some_and(|c| c.starts_with("press-box-"));
        let check_stage = is_choice
            || (!is_press_box
                && comp.is_some_and(|name| {
                    include_components.is_empty()
                        || include_components
                            .iter()
                            .any(|prefix| name.starts_with(prefix))
                }));
        if check_stage {
            assert_eq!(
                control["on_screen"].as_bool(),
                Some(true),
                "stage control {control} must be on_screen ({context})"
            );
            let pos = control["position"].as_array().unwrap();
            let x = pos[0].as_f64().unwrap() as f32;
            let y = pos[1].as_f64().unwrap() as f32;
            assert!(
                x >= stage.min.x - 1.0
                    && x <= stage.max.x + 1.0
                    && y >= stage.min.y - 1.0
                    && y <= stage.max.y + 1.0,
                "stage control {control} at ({x}, {y}) must stay inside stage_rect {stage:?} ({context})"
            );
            let hits_dock = x > dock.min.x + 1.0
                && x < dock.max.x - 1.0
                && y > dock.min.y + 1.0
                && y < dock.max.y - 1.0;
            assert!(
                !hits_dock,
                "stage control {control} at ({x}, {y}) must not overlap dock_rect {dock:?} ({context})"
            );
        }
    }
}

fn held_card(view: &Observation, seat: Seat, serial: u8) -> Card {
    view.rosters[usize::from(seat == NY)]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap()
}

fn play_card(game: &mut Game, seat: Seat, serial: u8) {
    let view = game.observe(seat);
    let card = held_card(&view, seat, serial);
    game.submit(view.submission(Action::PlayCard { card }))
        .unwrap();
}

fn seed_53_buy_order(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(53)).unwrap();
    for seat in [SF, NY] {
        game.submit(game.observe(seat).submission(Action::KeepSix))
            .unwrap();
    }
    for (ny, sf) in [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)] {
        for (seat, serial) in [(NY, ny), (SF, sf)] {
            play_card(&mut game, seat, serial);
            let view = game.observe(seat);
            if let Some(Decision::Glove { targets }) = &view.decision {
                game.submit(view.submission(Action::CancelHit {
                    target: targets[0].target,
                }))
                .unwrap();
            }
        }
    }
    game.submit(game.observe(NY).submission(Action::DeclineVisitorSave))
        .unwrap();
    game.submit(game.observe(SF).submission(Action::OpenBuyRound))
        .unwrap();
    game
}

#[test]
fn press_box_ui_scale_ascii_separators_and_uncertain_retry_dismiss_controls() {
    // 1. Verify proportional ui_scale sizing at 1080x720 and 3756x2074!
    let (_, dock_closed_small, _) = press_box::stage_rect(Vec2::new(1080., 720.), true, false);
    assert!((dock_closed_small.unwrap().height() - 38.0).abs() < 0.5);
    let (_, dock_open_small, _) = press_box::stage_rect(Vec2::new(1080., 720.), true, true);
    assert!((dock_open_small.unwrap().width() - 280.0).abs() < 0.5);

    // At 3756x2074, height ratio 2074/720 (~2.8806) governs ui_scale (< width ratio 3756/1080).
    let ui_scale_large = 2074.0_f32 / 720.0;
    let (_, dock_closed_large, _) = press_box::stage_rect(Vec2::new(3756., 2074.), true, false);
    assert!(
        (dock_closed_large.unwrap().height() - 38.0 * ui_scale_large).abs() < 1.0,
        "closed strip height at 3756x2074 should scale to ~109px, got {}",
        dock_closed_large.unwrap().height()
    );
    let (_, dock_open_large, _) = press_box::stage_rect(Vec2::new(3756., 2074.), true, true);
    assert!(
        (dock_open_large.unwrap().width() - 280.0 * ui_scale_large).abs() < 1.0,
        "open dock width at 3756x2074 should scale to ~806px, got {}",
        dock_open_large.unwrap().width()
    );

    // 2. Verify zero U+00B7 middle-dot glyphs anywhere in Press Box UI & test Retry/Dismiss buttons!
    let dir = tempfile::tempdir().unwrap();
    let save = dir.path().join("pb-uncertain.json");
    let _ = seed_53_buy_order(&save);
    let comp = companion_path(&save);
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };

    // Session 1: send two messages, close without reply so both become Uncertain on reopen.
    {
        let mut table = HeadlessBuySeat::open_inner(
            &save,
            SF,
            Some(manager::ManagerConfig {
                choice_socket: dir.path().join("c1.sock"),
                talk_socket: dir.path().join("t1.sock"),
                human_talk_socket: dir.path().join("h1.sock"),
                companion_path: comp.clone(),
                binding: binding.clone(),
            }),
            UVec2::new(1080, 720),
        );
        let _ = table.activate_component("press-box-toggle");
        let _ = table.activate_component("press-box-composer");
        table.type_text("Message one to retry");
        let _ = table.activate_component("press-box-send");
        let _ = table.activate_component("press-box-composer");
        table.type_text("Message two to dismiss");
        let _ = table.activate_component("press-box-send");

        // Zero middle dot U+00B7 in any rendered text!
        for text in table.all_text_strings() {
            assert!(
                !text.contains('\u{00b7}'),
                "Press Box text must not contain U+00B7 middle dot (tofu glyph): {text:?}"
            );
        }
    }

    // Session 2 (reopen): both messages exposed as uncertain_exchanges with clickable Retry & Dismiss!
    let talk_sock = dir.path().join("t2.sock");
    let mut reopened = HeadlessBuySeat::open_inner(
        &save,
        SF,
        Some(manager::ManagerConfig {
            choice_socket: dir.path().join("c2.sock"),
            talk_socket: talk_sock.clone(),
            human_talk_socket: dir.path().join("h2.sock"),
            companion_path: comp,
            binding,
        }),
        UVec2::new(1080, 720),
    );
    let opened = reopened.activate_component("press-box-toggle");
    let uncertain = opened["table"]["press_box"]["uncertain_exchanges"]
        .as_array()
        .expect("press_box.uncertain_exchanges array");
    assert_eq!(uncertain.len(), 2);
    let ex1 = uncertain[0]["exchange_id"].as_u64().unwrap();
    let ex2 = uncertain[1]["exchange_id"].as_u64().unwrap();

    // Verify press-box-retry and press-box-dismiss are real on_screen controls!
    let controls = opened["table"]["controls"].as_array().unwrap();
    for name in ["press-box-retry", "press-box-dismiss"] {
        let btn = controls
            .iter()
            .find(|c| c["component"].as_str() == Some(name))
            .unwrap_or_else(|| {
                panic!("expected {name} control when uncertain_exchanges non-empty")
            });
        assert_eq!(btn["on_screen"], true);
    }

    // Connect talk client, click press-box-retry on ex1 -> ex1 transitions back to pending & manager replies!
    let joined = socket_call(&mut reopened, &talk_sock, json!({ "op": "join" }));
    let talk_session = joined["session"].as_str().unwrap().to_owned();
    let after_retry = reopened.activate_component("press-box-retry");
    assert_eq!(
        after_retry["table"]["press_box"]["uncertain_exchanges"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let rep1 = socket_call(
        &mut reopened,
        &talk_sock,
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": ex1,
            "text": "Got your retried note loud and clear."
        }),
    );
    assert_eq!(rep1["status"], "replied");

    // Click press-box-dismiss on ex2 -> uncertain_exchanges becomes empty & late reply refused!
    let after_dismiss = reopened.activate_component("press-box-dismiss");
    assert!(
        after_dismiss["table"]["press_box"]["uncertain_exchanges"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let late = socket_call(
        &mut reopened,
        &talk_sock,
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": ex2,
            "text": "Late reply after UI dismiss."
        }),
    );
    assert_eq!(late["status"], "refused");
    assert_eq!(late["reason"], "dismissed_exchange");
}

#[test]
fn seed_53_earned_buy_round_to_game_two_dock_safe_at_both_window_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let save = dir.path().join("seed-53-ui.json");
    let _ = seed_53_buy_order(&save);
    let choice_sock = dir.path().join("choice.sock");
    let talk_sock = dir.path().join("talk.sock");
    let human_sock = dir.path().join("human.sock");
    let comp = companion_path(&save);
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };

    let mut table = HeadlessBuySeat::open_inner(
        &save,
        SF,
        Some(manager::ManagerConfig {
            choice_socket: choice_sock.clone(),
            talk_socket: talk_sock.clone(),
            human_talk_socket: human_sock,
            companion_path: comp,
            binding: binding.clone(),
        }),
        UVec2::new(1080, 720),
    );
    let joined_choice = socket_call(
        &mut table,
        &choice_sock,
        json!({ "op": "join", "club": "new_york" }),
    );
    let ny_player = joined_choice["player"].as_str().unwrap().to_owned();
    let series = joined_choice["series"].as_str().unwrap().to_owned();
    let joined_talk = socket_call(&mut table, &talk_sock, json!({ "op": "join" }));
    let talk_session = joined_talk["session"].as_str().unwrap().to_owned();

    // Open Press Box dock!
    let _ = table.activate_component("press-box-toggle");

    // 1. Order / Revenue screen at BOTH 1080x720 and 3756x2074!
    for &(w, h) in &[(1080u32, 720u32), (3756u32, 2074u32)] {
        table.resize(UVec2::new(w, h));
        let obs = table.observe_settled();
        assert_stage_clear_and_controls_inside_stage(
            &obs,
            &format!("revenue open {w}x{h}"),
            &["revenue-"],
        );
    }

    // SF chooses SF to buy first so human SF exercises Buy Round signing + refill + demotion UI!
    table.resize(UVec2::new(1080, 720));
    let shopping = table.activate_choice("buy-first-sf");
    let sf_balance = shopping["observation"]["balance"].as_u64().unwrap();
    let offers = shopping["observation"]["offers"].as_array().unwrap();
    let affordable_slot = offers
        .iter()
        .find(|o| o["cost"].as_u64().unwrap() <= sf_balance)
        .expect("SF should afford at least one offer in Seed 53");
    let buy_slot = affordable_slot["slot"].as_u64().unwrap();
    let buy_serial = affordable_slot["player"]["card"]["identity"]
        .as_str()
        .unwrap()
        .to_owned();
    let buy_instance = affordable_slot["player"]["card"]["instance"]
        .as_u64()
        .unwrap();

    // Inspect the offer in the Buy Row and verify Sign button is inside stage_rect!
    let inspected_offer = table.activate_component(&format!("inspect-slot-{buy_slot}"));
    assert!(
        inspected_offer["table"]["market_inspection"].is_object(),
        "offer inspection must open with dock open"
    );
    assert_stage_clear_and_controls_inside_stage(
        &inspected_offer,
        "buy-round offer inspection 1080x720",
        &["inspect-slot-", "round-history"],
    );

    // Sign the player -> immediate same-slot refill + Demotion screen!
    let demotion_obs = table.activate_choice(&format!("sign-{buy_slot}-{buy_instance}"));
    assert_eq!(demotion_obs["observation"]["demotion_pending"], true);
    assert_ne!(
        demotion_obs["observation"]["offers"][(buy_slot - 1) as usize]["player"]["card"]["identity"]
            .as_str()
            .unwrap(),
        buy_serial,
        "signed slot must refill immediately"
    );

    // Check Demotion layout at BOTH 1080x720 and 3756x2074!
    for &(w, h) in &[(1080u32, 720u32), (3756u32, 2074u32)] {
        table.resize(UVec2::new(w, h));
        let dem = table.observe_settled();
        // All 6 market offers AND all eligible In Play faces must be on_screen & strictly inside stage_rect!
        for slot in 1..=6 {
            let slot_name = format!("inspect-slot-{slot}");
            let found = dem["table"]["controls"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["component"].as_str() == Some(slot_name.as_str()))
                .unwrap_or_else(|| panic!("missing {slot_name} during demotion at {w}x{h}"));
            assert_eq!(found["on_screen"], true);
        }
        assert_stage_clear_and_controls_inside_stage(
            &dem,
            &format!("demotion open {w}x{h}"),
            &["inspect-slot-", "inspect-ST-", "round-history"],
        );
        // Compact labeled pile-count bar must be present!
        let texts = table.all_text_strings();
        assert!(
            texts.iter().any(|t| t.contains("Lineup ")
                && t.contains("| In Play ")
                && t.contains("| Dugout ")
                && t.contains("| Minor Leagues ")),
            "expected compact labeled pile-count bar during docked demotion at {w}x{h}"
        );
        // Inspect an offer during demotion -> market_inspection stays legible!
        let offer_read = table.activate_component("inspect-slot-1");
        assert!(offer_read["table"]["market_inspection"].is_object());
        // Inspect an eligible In Play card -> demote choice button appears inside stage_rect!
        let first_in_play = dem["table"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|c| {
                let name = c["component"].as_str()?;
                name.starts_with("inspect-ST-").then(|| name.to_owned())
            })
            .expect("eligible In Play face component during demotion");
        let in_play_read = table.activate_component(&first_in_play);
        assert!(in_play_read["table"]["market_inspection"].is_object());
        assert_stage_clear_and_controls_inside_stage(
            &in_play_read,
            &format!("demotion card selected {w}x{h}"),
            &["inspect-slot-", "inspect-ST-"],
        );
    }

    // Talk about the public signing in the Press Box!
    table.resize(UVec2::new(1080, 720));
    let _ = table.activate_component("press-box-composer");
    table.type_text(&format!("Just signed {buy_serial} for Game 2!"));
    let after_say = table.activate_component("press-box-send");
    let ex_id = after_say["table"]["press_box"]["pending_exchanges"][0]["exchange_id"]
        .as_u64()
        .unwrap();
    let rep = socket_call(
        &mut table,
        &talk_sock,
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": ex_id,
            "text": "Good pickup, skip — NY is coming right back."
        }),
    );
    assert_eq!(rep["status"], "replied");

    // Complete SF demotion and pass.
    let first_in_play = table.observe_settled()["table"]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|c| {
            let name = c["component"].as_str()?;
            name.starts_with("inspect-ST-").then(|| name.to_owned())
        })
        .unwrap();
    let with_demote_btn = table.activate_component(&first_in_play);
    let demote_choice = with_demote_btn["table"]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|c| {
            let name = c["choice"].as_str()?;
            name.starts_with("demote-").then(|| name.to_owned())
        })
        .expect("demote choice button");
    let _ = table.activate_choice(&demote_choice);
    let _ = table.activate_choice("pass");

    // NY buys via choice.sock if affordable (demoting as required), then passes!
    loop {
        let ny_obs = socket_call(
            &mut table,
            &choice_sock,
            json!({ "op": "observe", "player": &ny_player }),
        );
        let options = ny_obs["view"]["options"].as_array().unwrap();
        if options.is_empty() {
            break;
        }
        let rev = ny_obs["revision"].as_u64().unwrap();
        let next_id = if let Some(dem) = options
            .iter()
            .find_map(|o| o["id"].as_str().filter(|id| id.starts_with("demote-")))
        {
            dem.to_owned()
        } else if let Some(sign) = options
            .iter()
            .find_map(|o| o["id"].as_str().filter(|id| id.starts_with("sign-slot-")))
        {
            sign.to_owned()
        } else {
            "pass".to_owned()
        };
        let chosen = socket_call(
            &mut table,
            &choice_sock,
            json!({
                "op": "choose",
                "player": &ny_player,
                "series": &series,
                "revision": rev,
                "id": next_id
            }),
        );
        assert_eq!(chosen["status"], "chosen");
    }

    // 3. Between-Games / Start Game 2 screen at BOTH 1080x720 and 3756x2074!
    for &(w, h) in &[(1080u32, 720u32), (3756u32, 2074u32)] {
        table.resize(UVec2::new(w, h));
        let between = table.observe_settled();
        assert_stage_clear_and_controls_inside_stage(
            &between,
            &format!("between games open {w}x{h}"),
            &["open-dugout-", "round-history"],
        );
        let dugout = table.activate_component("open-dugout-ny");
        assert!(dugout["table"]["dugout_inspection"].is_object());
        assert_stage_clear_and_controls_inside_stage(
            &dugout,
            &format!("between games dugout open {w}x{h}"),
            &["close-dugout"],
        );
        let _ = table.activate_component("close-dugout");
    }

    // Start Game 2 via UI button -> flipped Home/Visitor, real acquisition in SF hand,
    // Game 1 result, transcript, and manager binding all preserved!
    table.resize(UVec2::new(1080, 720));
    let g2 = table.activate_choice("start-game-two");
    assert_eq!(g2["observation"]["standing"]["game"], 2);
    assert_eq!(g2["observation"]["standing"]["home"], "new_york");
    assert_eq!(g2["observation"]["standing"]["wins"], json!([1, 0]));
    assert_eq!(
        g2["observation"]["results"],
        json!([{
            "game": 1,
            "winner": "san_francisco",
            "runs": [4, 3],
        }])
    );
    let sf_hand = g2["observation"]["rosters"][0]["hand"].as_array().unwrap();
    assert_eq!(
        sf_hand[0]["identity"].as_str(),
        Some(buy_serial.as_str()),
        "SF's signed player {buy_serial} must be dealt at the top of SF's Game 2 hand"
    );
    assert!(
        g2["observation"]["rosters"][1].get("hand").is_none(),
        "NY's private hand must stay hidden from SF"
    );
    assert_eq!(g2["table"]["press_box"]["manager"]["name"], binding.name);
    assert_eq!(
        g2["table"]["press_box"]["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn non_manager_buy_round_demotion_keeps_incumbent_layout_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let save = dir.path().join("solo-demotion.json");
    let mut game = seed_53_buy_order(&save);
    game.submit(
        game.observe(SF)
            .submission(Action::ChooseOrder { first: NY }),
    )
    .unwrap();
    let shopping = game.observe(NY);
    let offer = &shopping.offers[4];
    game.submit(shopping.submission(Action::Sign {
        slot: 5,
        card: offer.player.card,
    }))
    .unwrap();
    drop(game);

    let mut solo = HeadlessBuySeat::open_inner(&save, NY, None, UVec2::new(1080, 720));
    let obs = solo.observe_settled();
    assert!(obs["table"].get("press_box").is_none());
    let texts = solo.all_text_strings();
    assert!(
        !texts.iter().any(|t| t.contains("| In Play ")),
        "solo non-manager demotion must keep incumbent 4-pile layout, not compact bar"
    );
}
