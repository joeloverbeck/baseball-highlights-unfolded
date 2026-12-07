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

    fn play_sf_regulation_card(&mut self, card_id: &str, remove_base: Option<u8>) {
        let choice = format!("play-{card_id}");
        let view = self.observe_settled();
        if !has_choice(&view, &choice) {
            self.activate_component(&format!("inspect-{card_id}"));
        }
        let after = self.activate_choice(&choice);
        if let Some(glove_box) = first_component_prefix(&after, "glove-hit-box-") {
            self.activate_component(&glove_box);
            self.activate_choice("commit-glove-target");
        } else if has_choice(&after, "commit-runner-targets") {
            if let Some(base) = remove_base {
                self.activate_component(&format!("runner-base-{base}"));
            }
            self.activate_choice("commit-runner-targets");
        }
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

fn ny_choose(
    table: &mut HeadlessTwoGameSeat,
    choice_sock: &Path,
    ny_player: &str,
    option_id: &str,
) {
    let obs = socket_call(
        table,
        choice_sock,
        json!({ "op": "observe", "player": ny_player }),
    );
    assert_eq!(obs["status"], "observed");
    let series = obs["series"].as_str().unwrap().to_owned();
    let revision = obs["revision"].as_u64().unwrap();
    let chosen = socket_call(
        table,
        choice_sock,
        json!({
            "op": "choose",
            "player": ny_player,
            "series": series,
            "revision": revision,
            "id": option_id,
        }),
    );
    assert_eq!(
        chosen["status"], "chosen",
        "NY choice '{option_id}' failed: {chosen}"
    );
    let _ = table.observe_settled();
}

fn ny_play_regulation_card(
    table: &mut HeadlessTwoGameSeat,
    choice_sock: &Path,
    ny_player: &str,
    card_id: &str,
    prefer_cancel_double: bool,
) {
    ny_choose(table, choice_sock, ny_player, &format!("play-{card_id}"));
    let obs = socket_call(
        table,
        choice_sock,
        json!({ "op": "observe", "player": ny_player }),
    );
    let options = obs["view"]["options"].as_array().unwrap();
    if options.is_empty() {
        return;
    }
    let follow_id = if prefer_cancel_double {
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
    ny_choose(table, choice_sock, ny_player, &follow_id);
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
        ny_choose(&mut table, &c1, &ny_player, "keep-six");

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
            ny_play_regulation_card(&mut table, &c1, &ny_player, ny_id, false);
        }

        // SF Visitor Save: Draw from Lineup -> stays 2-2, SF Lineup drops to 4.
        let _ = table.activate_choice("visitor-save-lineup");

        // Sealed Game 1 extra pair: SF commits ST-015, NY commits ST-059 -> NY wins 6-4.
        let _ = table.activate_component("inspect-ST-015");
        let _ = table.activate_choice("commit-extra-ST-015");
        ny_choose(&mut table, &c1, &ny_player, "commit-extra-ST-059");

        // SF places unused On Deck ST-011 in Dugout; NY opens Buy Round & chooses SF buys first.
        let _ = table.activate_choice("on-deck-to-dugout");
        ny_choose(&mut table, &c1, &ny_player, "open-buy-round");
        ny_choose(&mut table, &c1, &ny_player, "choose-order-sf");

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
        ny_choose(&mut table, &c1, &ny_player, "sign-slot-4-FA-099");
        ny_choose(&mut table, &c1, &ny_player, "demote-ST-059");
        ny_choose(&mut table, &c1, &ny_player, "pass");
        ny_choose(&mut table, &c1, &ny_player, "start-game");

        // Game 2 opening: both KeepSix.
        let _ = table.activate_choice("keep-six");
        ny_choose(&mut table, &c1, &ny_player, "keep-six");

        // Game 2 regulation turns 1-6 (NY Visitor acts first).
        ny_play_regulation_card(&mut table, &c1, &ny_player, "ST-049", false);
        table.play_sf_regulation_card("ST-012", None);

        ny_play_regulation_card(&mut table, &c1, &ny_player, "FA-099", false);
        table.play_sf_regulation_card("ST-001", None);

        ny_play_regulation_card(&mut table, &c1, &ny_player, "ST-055", false);
        table.play_sf_regulation_card("FA-104", None);

        ny_play_regulation_card(&mut table, &c1, &ny_player, "ST-046", true);
        table.play_sf_regulation_card("ST-014", None);

        ny_play_regulation_card(&mut table, &c1, &ny_player, "ST-058", false);
        table.play_sf_regulation_card("ST-002", Some(3));

        ny_play_regulation_card(&mut table, &c1, &ny_player, "ST-056", false);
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
        ny_choose(&mut reopened, &c2, &ny_player2, "decline-visitor-save");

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
                    { "game": 1, "winner": "new_york", "runs": [4, 6] },
                    { "game": 2, "winner": "san_francisco", "runs": [3, 2] },
                ])
            );
            assert_eq!(
                final_obs["observation"]["standing"],
                json!({ "game": 2, "home": "san_francisco", "wins": [1, 1] })
            );
            assert_eq!(
                final_obs["table"]["press_box"]["play_status"].as_str(),
                Some("Play: Final (SF 1 - NY 1)")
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
            Some("Play: Final (SF 1 - NY 1)")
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
        Some("Play: Final (SF 1 - NY 1)")
    );
    assert_eq!(
        persisted_final["table"]["press_box"]["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}
