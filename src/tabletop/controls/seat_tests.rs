use super::*;
use crate::tabletop::{card_focus, manager, market, market_transfer, test_support};
use baseball_highlights_unfolded::{
    Action, Card, CardId, Decision, Game, Seat,
    manager::{ManagerBinding, Speaker, companion_path},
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
    text::{TextLayoutInfo, TextPlugin},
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

struct HeadlessSeat {
    app: App,
    seat: AgentSeat<AgentTable>,
    window: Entity,
    camera: Entity,
}

impl HeadlessSeat {
    fn open(path: &Path, team: Seat) -> Self {
        Self::open_inner(path, team, None, UVec2::new(1280, 800))
    }

    fn open_with_manager(path: &Path, team: Seat, config: manager::ManagerConfig) -> Self {
        Self::open_inner(path, team, Some(config), UVec2::new(1280, 800))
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
        Self::open_game(Game::open_game_one(path, None).unwrap(), team, config, size)
    }

    fn open_game(
        game: Game,
        team: Seat,
        config: Option<manager::ManagerConfig>,
        size: UVec2,
    ) -> Self {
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

    fn set_muted(&mut self, muted: bool) {
        let world = self.app.world_mut();
        world.resource_scope(|world, mut runtime: Mut<manager::ManagerRuntime>| {
            let session = world.resource::<Session>();
            runtime
                .set_muted(&session.game, muted)
                .expect("mute toggle accepted")
        });
    }

    fn manager_runtime(&self) -> &manager::ManagerRuntime {
        self.app.world().resource::<manager::ManagerRuntime>()
    }

    fn send(&mut self, request: Value) -> Value {
        self.seat
            .respond(&mut self.app, &request.to_string())
            .expect("headless seat stays open")
    }

    fn observe_settled(&mut self) -> Value {
        test_support::observe_settled_with_glyph_check(&mut self.app, &mut self.seat)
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

fn has_choice(reply: &Value, choice: &str) -> bool {
    reply["table"]["controls"]
        .as_array()
        .is_some_and(|controls| {
            controls
                .iter()
                .any(|control| control["choice"].as_str() == Some(choice))
        })
}

fn first_glove_component(reply: &Value) -> Option<String> {
    reply["table"]["controls"]
        .as_array()?
        .iter()
        .find_map(|control| {
            let name = control["component"].as_str()?;
            name.starts_with("glove-hit-box-").then(|| name.to_owned())
        })
}

/// Reach the Seed 53 between-games checkpoint (Game 1 SF 4-3 NY; Buy Round complete with
/// NY signing FA-067 Mickey Maris and SF signing FA-064 Brooks Nettles).
fn setup_seed_53_between_games(path: &Path) {
    let mut game = Game::open_game_one(path, Some(53)).unwrap();
    let held = |game: &Game, seat: Seat, serial: u8| -> Card {
        game.observe(seat).rosters[usize::from(seat == Seat::NewYork)]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .copied()
            .find(|c| c.identity.serial() == serial)
            .unwrap()
    };
    let submit = |game: &mut Game, seat: Seat, action: Action| {
        game.submit(game.observe(seat).submission(action)).unwrap();
    };
    let play = |game: &mut Game, seat: Seat, serial: u8| {
        let card = held(game, seat, serial);
        submit(game, seat, Action::PlayCard { card });
        if let Some(Decision::Glove { targets }) = &game.observe(seat).decision {
            submit(
                game,
                seat,
                Action::CancelHit {
                    target: targets[0].target,
                },
            );
        }
    };

    submit(&mut game, Seat::SanFrancisco, Action::KeepSix);
    submit(&mut game, Seat::NewYork, Action::KeepSix);
    for (ny, sf) in [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)] {
        play(&mut game, Seat::NewYork, ny);
        play(&mut game, Seat::SanFrancisco, sf);
    }
    submit(&mut game, Seat::NewYork, Action::DeclineVisitorSave);
    submit(&mut game, Seat::SanFrancisco, Action::OpenBuyRound);
    submit(
        &mut game,
        Seat::SanFrancisco,
        Action::ChooseOrder {
            first: Seat::NewYork,
        },
    );
    for (seat, slot) in [(Seat::NewYork, 3u8), (Seat::SanFrancisco, 2u8)] {
        let card = game.observe(seat).offers[usize::from(slot - 1)]
            .as_ref()
            .unwrap()
            .player
            .card;
        submit(&mut game, seat, Action::Sign { slot, card });
        let Some(Decision::Demote { eligible }) = game.observe(seat).decision else {
            panic!("demotion pending");
        };
        submit(
            &mut game,
            seat,
            Action::Demote {
                card: *eligible.last().unwrap(),
            },
        );
        submit(&mut game, seat, Action::Pass);
    }
}

fn play_regulation_card(seat: &mut HeadlessSeat, card_id: &str) {
    let choice = format!("play-{card_id}");
    let view = seat.observe_settled();
    if !has_choice(&view, &choice) {
        seat.activate_component(&format!("inspect-{card_id}"));
    }
    let after = seat.activate_choice(&choice);
    if let Some(glove_box) = first_glove_component(&after) {
        seat.activate_component(&glove_box);
        seat.activate_choice("commit-glove-target");
    }
}

#[test]
fn agent_seat_json_lines_plays_game_two_through_extras_scorebook_reopen_and_stale_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-53-agent-seat-g2.json");
    setup_seed_53_between_games(&path);

    let mut sf = HeadlessSeat::open(&path, Seat::SanFrancisco);
    let mut ny = HeadlessSeat::open(&path, Seat::NewYork);

    // 1. Between-games: SF (Game 2 Visitor) sees `start-game-two`; stale revision is refused!
    let sf_between = sf.observe_settled();
    assert_eq!(sf_between["status"].as_str(), Some("observed"));
    assert_eq!(
        sf_between["observation"]["next_game"]["game"].as_u64(),
        Some(2)
    );
    assert!(has_choice(&sf_between, "start-game-two"));
    let start_rev = sf_between["revision"].as_u64().unwrap();
    let stale = sf.send(json!({
        "op": "activate",
        "revision": start_rev - 1,
        "choice": "start-game-two",
    }));
    assert_eq!(stale["status"].as_str(), Some("refused"));
    assert_eq!(stale["ok"].as_bool(), Some(false));
    assert!(
        stale["error"]
            .as_str()
            .is_some_and(|message| message.contains("Outdated")),
        "stale activation must be refused with Outdated: {stale}"
    );

    // Activate `start-game-two` at the current revision.
    let sf_started = sf.activate_choice("start-game-two");
    assert_eq!(sf_started["revision"].as_u64(), Some(start_rev + 1));
    assert_eq!(
        sf_started["observation"]["standing"]["game"].as_u64(),
        Some(2)
    );
    assert!(has_choice(&sf_started, "keep-six"));

    // 2. Game 2 opening setup on both JSON-lines seats.
    sf.activate_choice("keep-six");
    let ny_opening = ny.observe_settled();
    assert!(has_choice(&ny_opening, "keep-six"));
    ny.activate_choice("keep-six");

    // 3. Game 2 regulation through a 6-6 tie, playing acquired Free Agents FA-067 (NY) and FA-064 (SF).
    for (sf_id, ny_id) in [
        ("ST-002", "ST-051"),
        ("ST-013", "ST-046"),
        ("ST-009", "ST-056"),
        ("ST-010", "ST-054"),
        ("ST-015", "FA-067"),
        ("FA-064", "ST-060"),
    ] {
        play_regulation_card(&mut sf, sf_id);
        play_regulation_card(&mut ny, ny_id);
    }

    // 4. Visitor Save over JSON-lines seat interface.
    let sf_save = sf.observe_settled();
    assert_eq!(
        sf_save["observation"]["game_one_end"]["status"].as_str(),
        Some("visitor_save")
    );
    assert!(has_choice(&sf_save, "decline-visitor-save"));
    sf.activate_choice("decline-visitor-save");

    // 5. Sealed extra-inning commitment privacy + stale rejection + joint reveal.
    let sf_extra_ready = sf.observe_settled();
    assert_eq!(
        sf_extra_ready["observation"]["extra_commitments"],
        json!([false, false])
    );
    let ny_before_sf_seal = ny.observe_settled();
    let ny_stale_rev = ny_before_sf_seal["revision"].as_u64().unwrap();

    // SF seals ST-011 face down.
    sf.activate_component("inspect-ST-011");
    sf.activate_choice("commit-extra-ST-011");

    // NY refreshes: sees SF committed flag, NEVER sees SF's sealed card in events or field!
    let ny_waiting = ny.observe_settled();
    assert_eq!(
        ny_waiting["observation"]["extra_commitments"],
        json!([true, false])
    );
    assert!(ny_waiting["observation"]["field"]["extra_pair"].is_null());
    assert_eq!(
        ny_waiting["observation"]["events"]
            .as_array()
            .unwrap()
            .len(),
        ny_before_sf_seal["observation"]["events"]
            .as_array()
            .unwrap()
            .len(),
        "sealing SF's extra card must not leak an event to NY"
    );

    // Stale revision refusal on NY after SF sealed.
    let ny_stale = ny.send(json!({
        "op": "activate",
        "revision": ny_stale_rev,
        "component": "inspect-ST-047",
    }));
    assert_eq!(ny_stale["status"].as_str(), Some("refused"));
    assert!(
        ny_stale["error"]
            .as_str()
            .is_some_and(|message| message.contains("Outdated"))
    );

    // NY seals ST-047 -> Joint Reveal -> NY chooses Pick Off runner target via JSON-lines!
    ny.activate_component("inspect-ST-047");
    let ny_revealed = ny.activate_choice("commit-extra-ST-047");
    let revealed_pair = ny_revealed["observation"]["field"]["extra_pair"]
        .as_array()
        .expect("joint reveal exposes both cards");
    assert_eq!(revealed_pair[0]["identity"].as_str(), Some("ST-011"));
    assert_eq!(revealed_pair[1]["identity"].as_str(), Some("ST-047"));
    ny.activate_component("runner-base-2");
    ny.activate_choice("commit-runner-targets");

    // Finish remaining 3 extra pairs (NY wins Game 2 8-7 -> series split 1-1).
    for (sf_id, ny_id) in [
        ("ST-006", "ST-057"),
        ("ST-008", "ST-048"),
        ("ST-012", "ST-053"),
    ] {
        sf.activate_component(&format!("inspect-{sf_id}"));
        sf.activate_choice(&format!("commit-extra-{sf_id}"));
        ny.activate_component(&format!("inspect-{ny_id}"));
        ny.activate_choice(&format!("commit-extra-{ny_id}"));
    }

    // 6. Second final Scorebook on both seats + exact reopen from disk + clean quit.
    let sf_final = sf.observe_settled();
    let ny_final = ny.observe_settled();
    for view in [&sf_final, &ny_final] {
        assert_eq!(view["observation"]["standing"]["game"].as_u64(), Some(2));
        assert_eq!(view["observation"]["standing"]["wins"], json!([1, 1]));
        assert_eq!(
            view["observation"]["game_one_end"],
            json!({ "status": "decided", "winner": "new_york" })
        );
        assert_eq!(view["observation"]["final_runs"], json!([7, 8]));
        assert_eq!(
            view["observation"]["results"],
            json!([
                { "game": 1, "home": "san_francisco", "winner": "san_francisco", "runs": [4, 3] },
                { "game": 2, "home": "new_york", "winner": "new_york", "runs": [7, 8] }
            ])
        );
        assert_eq!(view["observation"]["series_over"], json!(false));
        assert_eq!(
            view["table"]["stadium"]["prompt"].as_str(),
            Some("Game two final")
        );
        let finished_games: Vec<Value> = view["observation"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["event"].as_str() == Some("game_finished"))
            .cloned()
            .collect();
        assert_eq!(finished_games.len(), 2);
        assert_eq!(finished_games[0]["runs"], json!([4, 3]));
        assert_eq!(finished_games[1]["runs"], json!([7, 8]));
    }

    let mut sf_reopened = HeadlessSeat::open(&path, Seat::SanFrancisco);
    let mut ny_reopened = HeadlessSeat::open(&path, Seat::NewYork);
    assert_eq!(
        sf_reopened.observe_settled()["observation"],
        sf_final["observation"]
    );
    assert_eq!(
        ny_reopened.observe_settled()["observation"],
        ny_final["observation"]
    );
    assert_eq!(
        sf_reopened.send(json!({ "op": "quit" }))["status"].as_str(),
        Some("bye")
    );
    assert_eq!(
        ny_reopened.send(json!({ "op": "quit" }))["status"].as_str(),
        Some("bye")
    );
    assert!(
        !has_choice(&sf_final, "open-buy-round"),
        "only the winner opens it"
    );

    // 7. The series continues: NY won Game 2 and opens its Buy Round, then Game 3's Visitor
    // (Game 2's Home, NY) is offered "Start Game 3".
    let mut game = Game::open_game_one(&path, None).unwrap();
    let submit = |game: &mut Game, seat: Seat, action: Action| {
        game.submit(game.observe(seat).submission(action)).unwrap();
    };
    for seat in [Seat::SanFrancisco, Seat::NewYork] {
        if let Some(Decision::PlaceOnDeck { .. }) = game.observe(seat).decision {
            let destination = baseball_highlights_unfolded::OnDeckDestination::Dugout;
            submit(&mut game, seat, Action::PlaceOnDeck { destination });
        }
    }
    assert_eq!(
        game.observe(Seat::NewYork).decision,
        Some(Decision::OpenBuyRound)
    );
    submit(&mut game, Seat::NewYork, Action::OpenBuyRound);
    let chooser = game.observe(Seat::NewYork).order_chooser.unwrap();
    submit(
        &mut game,
        chooser,
        Action::ChooseOrder {
            first: Seat::SanFrancisco,
        },
    );
    submit(&mut game, Seat::SanFrancisco, Action::Pass);
    submit(&mut game, Seat::NewYork, Action::Pass);
    drop(game);

    let mut sf_between = HeadlessSeat::open(&path, Seat::SanFrancisco);
    let mut ny_between = HeadlessSeat::open(&path, Seat::NewYork);
    let sf_view = sf_between.observe_settled();
    assert!(!has_choice(&sf_view, "start-game-two"));
    let ny_view = ny_between.observe_settled();
    assert_eq!(ny_view["observation"]["next_game"]["game"], json!(3));
    assert_eq!(
        ny_view["observation"]["next_game"]["home"],
        json!("san_francisco")
    );
    let start = ny_view["table"]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|control| control["choice"].as_str() == Some("start-game-two"))
        .expect("NY starts Game 3");
    assert_eq!(start["label"].as_str(), Some("Start Game 3"));
    let started = ny_between.activate_choice("start-game-two");
    assert_eq!(
        started["observation"]["standing"],
        json!({ "game": 3, "home": "san_francisco", "wins": [1, 1] })
    );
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

    fn pump_while_held(&self, seat: &mut HeadlessSeat, duration: Duration) {
        let start = Instant::now();
        while start.elapsed() < duration {
            seat.app.update();
            assert!(
                self.done.try_recv().is_err(),
                "held socket wait answered prematurely"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn finish(self, seat: &mut HeadlessSeat) -> Value {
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

fn socket_call(seat: &mut HeadlessSeat, socket: &Path, request: Value) -> Value {
    PendingSocketCall::start(socket, request).finish(seat)
}

/// Set up audited Seed 61 Game 1 regulation:
/// NY is Home, SF is Visitor; SF sets ST-011 On Deck, NY chooses KeepSix.
fn setup_seed_61_regulation(path: &Path) {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let sf_on_deck = game.observe(Seat::SanFrancisco).rosters[0]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == 11)
        .unwrap();
    let sf_obs = game.observe(Seat::SanFrancisco);
    game.submit(sf_obs.submission(Action::SetOnDeck { card: sf_on_deck }))
        .unwrap();
    let ny_obs = game.observe(Seat::NewYork);
    game.submit(ny_obs.submission(Action::KeepSix)).unwrap();
}

#[test]
fn isolated_manager_two_socket_probe_covers_both_clubs_privacy_exchange_return_and_refusals() {
    let dir = tempfile::tempdir().unwrap();

    // =========================================================================
    // Assignment A: Human = SF, Opposing Manager = NY (Seed 61 Game 1 regulation)
    // =========================================================================
    let with_chat = dir.path().join("sf-human-with-chat.json");
    let without_chat = dir.path().join("sf-human-without-chat.json");
    setup_seed_61_regulation(&with_chat);
    fs::copy(&with_chat, &without_chat).unwrap();

    let choice_sock_a = dir.path().join("choice-a.sock");
    let talk_sock_a = dir.path().join("talk-a.sock");
    let human_sock_a = dir.path().join("human-a.sock");
    let comp_a = companion_path(&with_chat);
    let binding_ny = ManagerBinding {
        club: Seat::NewYork,
        name: "Casey Stengel".into(),
        provider: "deterministic-probe".into(),
    };

    let mut sf_table = HeadlessSeat::open_with_manager(
        &with_chat,
        Seat::SanFrancisco,
        manager::ManagerConfig {
            choice_socket: choice_sock_a.clone(),
            talk_socket: talk_sock_a.clone(),
            human_talk_socket: human_sock_a.clone(),
            companion_path: comp_a.clone(),
            binding: binding_ny.clone(),
        },
    );
    let mut control_sf = HeadlessSeat::open(&without_chat, Seat::SanFrancisco);

    // 1. Choice client over real Unix socket: human club refused, opposing club NY claimed.
    let claim_human = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({ "op": "join", "club": "san_francisco" }),
    );
    assert_eq!(claim_human["status"], "refused");

    let ny_joined = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({ "op": "join", "club": "new_york" }),
    );
    assert_eq!(ny_joined["status"], "joined", "NY join failed: {ny_joined}");
    let ny_player = ny_joined["player"].as_str().unwrap().to_owned();
    let series_a = ny_joined["series"].as_str().unwrap().to_owned();
    let rev_0 = ny_joined["revision"].as_u64().unwrap();
    let ny_choice_str = ny_joined.to_string();
    assert!(
        !ny_choice_str.contains("ST-011"),
        "SF On Deck leaked into NY choice view"
    );
    assert!(ny_joined["view"]["rosters"][0].get("hand").is_none());
    assert!(ny_joined["view"]["rosters"][0].get("on_deck").is_none());
    assert_eq!(
        ny_joined["view"]["rosters"][1]["hand"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert!(ny_joined["view"].get("transcript").is_none());

    // 2. Talk client over separate Unix socket: public-only view & refuses choose.
    let talk_joined_1 = socket_call(&mut sf_table, &talk_sock_a, json!({ "op": "join" }));
    assert_eq!(talk_joined_1["status"], "joined");
    let talk_session_1 = talk_joined_1["session"].as_str().unwrap().to_owned();
    let talk_view_str = talk_joined_1.to_string();
    assert!(
        !talk_view_str.contains("ST-011"),
        "SF On Deck leaked into public talk view"
    );
    assert!(
        !talk_view_str.contains(&with_chat.display().to_string()),
        "save path leaked into public talk view"
    );
    assert!(
        talk_joined_1["view"]["game"]["rosters"][0]
            .get("hand")
            .is_none()
    );
    assert!(
        talk_joined_1["view"]["game"]["rosters"][1]
            .get("hand")
            .is_none()
    );
    assert!(talk_joined_1["view"]["game"].get("options").is_none());

    let talk_choose_refused = socket_call(
        &mut sf_table,
        &talk_sock_a,
        json!({ "op": "choose", "player": &ny_player, "revision": rev_0, "id": "play-ST-005" }),
    );
    assert_eq!(talk_choose_refused["status"], "refused");
    assert_eq!(talk_choose_refused["reason"], "unsupported_operation");
    assert!(!talk_choose_refused.to_string().contains("ST-011"));
    assert!(
        !talk_choose_refused
            .to_string()
            .contains(&with_chat.display().to_string())
    );

    // 3. Move-like human exchange at pending human choice; commit human choice BEFORE reply arrives.
    let wait_talk_1 = PendingSocketCall::start(
        &talk_sock_a,
        json!({ "op": "wait", "session": &talk_session_1 }),
    );
    wait_talk_1.pump_while_held(&mut sf_table, Duration::from_millis(60));
    let ex1 = sf_table.human_say("Play ST-052 and Sign FA-104");
    assert_eq!(ex1, 1);
    let woken_talk_1 = wait_talk_1.finish(&mut sf_table);
    assert_eq!(woken_talk_1["status"], "exchange");
    assert_eq!(woken_talk_1["exchange"]["exchange_id"], 1);
    assert_eq!(
        sf_table.observe_settled()["revision"].as_u64(),
        Some(rev_0),
        "human chat must not change baseball revision"
    );

    // Verify NY choice view still contains ZERO human chat text!
    let ny_obs_after_chat = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({ "op": "observe", "player": &ny_player }),
    );
    assert!(
        !ny_obs_after_chat.to_string().contains("Sign FA-104"),
        "human chat leaked into choice view!"
    );

    // Human SF commits play-ST-005 through real HeadlessSeat BEFORE NY replies to exchange 1!
    let ny_turn_wait = PendingSocketCall::start(
        &choice_sock_a,
        json!({ "op": "wait", "player": &ny_player }),
    );
    ny_turn_wait.pump_while_held(&mut sf_table, Duration::from_millis(60));

    play_regulation_card(&mut sf_table, "ST-005");
    let sf_after_t1 = sf_table.observe_settled();
    assert_eq!(sf_after_t1["revision"].as_u64(), Some(rev_0 + 1));
    play_regulation_card(&mut control_sf, "ST-005");
    let control_after_t1 = control_sf.observe_settled();
    assert_eq!(control_after_t1["revision"].as_u64(), Some(rev_0 + 1));

    // Choice wait wakes immediately over choice.sock for NY's Turn 1 decision!
    let ny_woken = ny_turn_wait.finish(&mut sf_table);
    assert_eq!(ny_woken["status"], "decision");
    assert_eq!(ny_woken["revision"].as_u64(), Some(rev_0 + 1));
    assert_eq!(ny_woken["view"]["acting_manager"], "new_york");

    // Now NY's reply to exchange 1 arrives over talk.sock -> delivered once; duplicate refused.
    let reply_1 = socket_call(
        &mut sf_table,
        &talk_sock_a,
        json!({
            "op": "reply",
            "session": &talk_session_1,
            "exchange_id": ex1,
            "text": "Good opener, now watch New York answer."
        }),
    );
    assert_eq!(reply_1["status"], "replied");
    assert_eq!(reply_1["delivered_while_muted"], false);

    let dup_reply = socket_call(
        &mut sf_table,
        &talk_sock_a,
        json!({
            "op": "reply",
            "session": &talk_session_1,
            "exchange_id": ex1,
            "text": "Duplicate reply should be refused"
        }),
    );
    assert_eq!(dup_reply["status"], "refused");
    assert_eq!(dup_reply["reason"], "duplicate_exchange");

    // Supersede talk_session_1 with talk_session_2; late reply from talk_session_1 disregarded.
    let talk_joined_2 = socket_call(&mut sf_table, &talk_sock_a, json!({ "op": "join" }));
    assert_eq!(talk_joined_2["status"], "joined");
    let talk_session_2 = talk_joined_2["session"].as_str().unwrap().to_owned();
    let ex2 = sf_table.human_say("Saving your best arm for later?");
    assert_eq!(ex2, 2);
    let late_reply = socket_call(
        &mut sf_table,
        &talk_sock_a,
        json!({
            "op": "reply",
            "session": &talk_session_1,
            "exchange_id": ex2,
            "text": "Late superseded reply"
        }),
    );
    assert_eq!(late_reply["status"], "refused");
    assert_eq!(late_reply["reason"], "superseded_connection");

    // Mute ON before pre-existing exchange 2 reply arrives; check wait suppression & unmute wake.
    sf_table.set_muted(true);
    let muted_reply = socket_call(
        &mut sf_table,
        &talk_sock_a,
        json!({
            "op": "reply",
            "session": &talk_session_2,
            "exchange_id": ex2,
            "text": "Quiet dugout answer."
        }),
    );
    assert_eq!(muted_reply["status"], "replied");
    assert_eq!(muted_reply["delivered_while_muted"], true);
    assert!(
        !sf_table
            .manager_runtime()
            .visible_transcript()
            .iter()
            .any(|msg| msg.text == "Quiet dugout answer.")
    );

    let wait_while_muted = PendingSocketCall::start(
        &talk_sock_a,
        json!({ "op": "wait", "session": &talk_session_2 }),
    );
    wait_while_muted.pump_while_held(&mut sf_table, Duration::from_millis(60));
    let ex3 = sf_table.human_say("Checking back in after muting.");
    assert_eq!(ex3, 3);
    wait_while_muted.pump_while_held(&mut sf_table, Duration::from_millis(80));
    sf_table.set_muted(false);
    let woken_after_unmute = wait_while_muted.finish(&mut sf_table);
    assert_eq!(woken_after_unmute["status"], "exchange");
    assert_eq!(woken_after_unmute["exchange"]["exchange_id"], ex3);

    // 4. Opposing manager NY commits legal play-ST-052 over choice.sock + refusals checked.
    let wrong_series_before = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": "00000000000000000000000000000000",
            "revision": rev_0 + 1,
            "id": "play-ST-052"
        }),
    );
    assert_eq!(wrong_series_before["status"], "refused");
    assert_eq!(
        wrong_series_before["error"].as_str(),
        Some(Refusal::WrongSeries.to_string().as_str())
    );
    let stale_before = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({ "op": "choose", "player": &ny_player, "series": &series_a, "revision": rev_0, "id": "play-ST-052" }),
    );
    assert_eq!(stale_before["status"], "refused");
    let unseated_before = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({ "op": "choose", "player": "bogus-id", "series": &series_a, "revision": rev_0 + 1, "id": "play-ST-052" }),
    );
    assert_eq!(unseated_before["status"], "refused");

    let ny_chosen = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({ "op": "choose", "player": &ny_player, "series": &series_a, "revision": rev_0 + 1, "id": "play-ST-052" }),
    );
    assert_eq!(
        ny_chosen["status"], "chosen",
        "NY legal play failed: {ny_chosen}"
    );
    assert_eq!(ny_chosen["revision"].as_u64(), Some(rev_0 + 2));
    assert_eq!(ny_chosen["view"]["acting_manager"], "san_francisco");

    // Repeated submission (stale) & wrong-seat submission (now SF's turn) refused!
    let repeated_sub = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({ "op": "choose", "player": &ny_player, "series": &series_a, "revision": rev_0 + 1, "id": "play-ST-052" }),
    );
    assert_eq!(repeated_sub["status"], "refused");
    let wrong_seat_sub = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({ "op": "choose", "player": &ny_player, "series": &series_a, "revision": rev_0 + 2, "id": "play-ST-047" }),
    );
    assert_eq!(wrong_seat_sub["status"], "refused");

    // Mirror exact NY play on the without-chat control table and verify byte-for-byte series.json!
    let mut control_ny = HeadlessSeat::open(&without_chat, Seat::NewYork);
    play_regulation_card(&mut control_ny, "ST-052");
    let sf_view_after_ny = sf_table.observe_settled();
    assert_eq!(sf_view_after_ny["revision"].as_u64(), Some(rev_0 + 2));
    assert_eq!(
        sf_view_after_ny["observation"]["acting_manager"],
        "san_francisco"
    );
    let bytes_with_chat = fs::read(&with_chat).unwrap();
    let bytes_without_chat = fs::read(&without_chat).unwrap();
    assert_eq!(
        bytes_with_chat, bytes_without_chat,
        "series.json WITH chat exchange MUST be byte-for-byte identical to WITHOUT chat"
    );

    // 5. Disconnect & reopen: return to exact same manager, club, transcript, mute & pending choice.
    let _ = socket_call(
        &mut sf_table,
        &choice_sock_a,
        json!({ "op": "leave", "player": &ny_player }),
    );
    let talk_left = socket_call(
        &mut sf_table,
        &talk_sock_a,
        json!({ "op": "leave", "session": &talk_session_2 }),
    );
    assert_eq!(talk_left["status"], "left");
    let talk_after_leave = socket_call(
        &mut sf_table,
        &talk_sock_a,
        json!({ "op": "observe", "session": &talk_session_2 }),
    );
    assert_eq!(talk_after_leave["status"], "refused");
    assert_eq!(talk_after_leave["reason"], "unseated");
    drop(sf_table);

    let choice_sock_reopen = dir.path().join("choice-reopen.sock");
    let talk_sock_reopen = dir.path().join("talk-reopen.sock");
    let human_sock_reopen = dir.path().join("human-reopen.sock");
    let mut sf_reopened = HeadlessSeat::open_with_manager(
        &with_chat,
        Seat::SanFrancisco,
        manager::ManagerConfig {
            choice_socket: choice_sock_reopen.clone(),
            talk_socket: talk_sock_reopen.clone(),
            human_talk_socket: human_sock_reopen.clone(),
            companion_path: comp_a.clone(),
            binding: binding_ny.clone(),
        },
    );
    let reopened_sf_obs = sf_reopened.observe_settled();
    assert_eq!(reopened_sf_obs["revision"].as_u64(), Some(rev_0 + 2));
    assert_eq!(
        reopened_sf_obs["observation"]["acting_manager"],
        "san_francisco"
    );
    let reopened_rec = sf_reopened.manager_runtime().record();
    assert_eq!(reopened_rec.manager, binding_ny);
    assert!(!reopened_rec.muted);
    assert_eq!(reopened_rec.transcript.len(), 5);
    assert_eq!(reopened_rec.transcript[0].speaker, Speaker::Human);
    assert_eq!(reopened_rec.transcript[1].speaker, Speaker::Manager);
    assert_eq!(reopened_rec.pending_exchanges.len(), 1);
    assert_eq!(reopened_rec.pending_exchanges[0].exchange_id, ex3);

    // After reopen, old identity is refused as unseated; fresh join still refuses wrong-series, stale & wrong-seat!
    let unseated_after = socket_call(
        &mut sf_reopened,
        &choice_sock_reopen,
        json!({ "op": "observe", "player": &ny_player }),
    );
    assert_eq!(unseated_after["status"], "refused");
    let ny_rejoined = socket_call(
        &mut sf_reopened,
        &choice_sock_reopen,
        json!({ "op": "join", "club": "new_york" }),
    );
    assert_eq!(ny_rejoined["status"], "joined");
    let ny_player_2 = ny_rejoined["player"].as_str().unwrap().to_owned();
    let wrong_series_after = socket_call(
        &mut sf_reopened,
        &choice_sock_reopen,
        json!({
            "op": "choose",
            "player": &ny_player_2,
            "series": "00000000000000000000000000000000",
            "revision": rev_0 + 2,
            "id": "play-ST-047"
        }),
    );
    assert_eq!(wrong_series_after["status"], "refused");
    assert_eq!(
        wrong_series_after["error"].as_str(),
        Some(Refusal::WrongSeries.to_string().as_str())
    );
    let stale_after = socket_call(
        &mut sf_reopened,
        &choice_sock_reopen,
        json!({ "op": "choose", "player": &ny_player_2, "series": &series_a, "revision": rev_0 + 1, "id": "play-ST-047" }),
    );
    assert_eq!(stale_after["status"], "refused");
    let wrong_seat_after = socket_call(
        &mut sf_reopened,
        &choice_sock_reopen,
        json!({ "op": "choose", "player": &ny_player_2, "series": &series_a, "revision": rev_0 + 2, "id": "play-ST-047" }),
    );
    assert_eq!(wrong_seat_after["status"], "refused");

    // Reconnect public talk after reopen: interrupted wait re-wakes on persisted exchange #3,
    // reply clears pending_exchanges, subsequent wait holds, and clean leave yields "unseated".
    let talk_reopen_joined =
        socket_call(&mut sf_reopened, &talk_sock_reopen, json!({ "op": "join" }));
    assert_eq!(talk_reopen_joined["status"], "joined");
    let talk_session_reopen = talk_reopen_joined["session"].as_str().unwrap().to_owned();

    let wake_reopen_1 = socket_call(
        &mut sf_reopened,
        &talk_sock_reopen,
        json!({ "op": "wait", "session": &talk_session_reopen }),
    );
    assert_eq!(wake_reopen_1["status"], "exchange");
    assert_eq!(wake_reopen_1["again"], false);
    assert_eq!(wake_reopen_1["exchange"]["exchange_id"], ex3);

    // Interrupted wait (same session waits again without observe/reply) re-wakes on exchange #3!
    let wake_reopen_again = socket_call(
        &mut sf_reopened,
        &talk_sock_reopen,
        json!({ "op": "wait", "session": &talk_session_reopen }),
    );
    assert_eq!(wake_reopen_again["status"], "exchange");
    assert_eq!(wake_reopen_again["again"], true);
    assert_eq!(wake_reopen_again["exchange"]["exchange_id"], ex3);

    let reply_reopen_3 = socket_call(
        &mut sf_reopened,
        &talk_sock_reopen,
        json!({
            "op": "reply",
            "session": &talk_session_reopen,
            "exchange_id": ex3,
            "text": "Back in the booth and ready for Turn 2."
        }),
    );
    assert_eq!(reply_reopen_3["status"], "replied");
    assert_eq!(reply_reopen_3["exchange_id"], ex3);
    assert_eq!(sf_reopened.manager_runtime().record().transcript.len(), 6);
    assert!(
        sf_reopened
            .manager_runtime()
            .record()
            .pending_exchanges
            .is_empty()
    );

    let wait_after_reply = PendingSocketCall::start(
        &talk_sock_reopen,
        json!({ "op": "wait", "session": &talk_session_reopen }),
    );
    wait_after_reply.pump_while_held(&mut sf_reopened, Duration::from_millis(60));
    let reopen_talk_left = socket_call(
        &mut sf_reopened,
        &talk_sock_reopen,
        json!({ "op": "leave", "session": &talk_session_reopen }),
    );
    assert_eq!(reopen_talk_left["status"], "left");
    let ended_wait = wait_after_reply.finish(&mut sf_reopened);
    assert_eq!(ended_wait["status"], "ended");

    // Commit the resumed Turn 2 baseball choices after reopen (SF ST-003 -> NY ST-047) and
    // verify the reopened position advances cleanly with exact series.json byte parity!
    let ny_turn2_wait = PendingSocketCall::start(
        &choice_sock_reopen,
        json!({ "op": "wait", "player": &ny_player_2 }),
    );
    ny_turn2_wait.pump_while_held(&mut sf_reopened, Duration::from_millis(60));

    play_regulation_card(&mut sf_reopened, "ST-003");
    let sf_after_t2 = sf_reopened.observe_settled();
    assert_eq!(sf_after_t2["revision"].as_u64(), Some(rev_0 + 3));
    assert_eq!(sf_after_t2["observation"]["acting_manager"], "new_york");

    let ny_woken_t2 = ny_turn2_wait.finish(&mut sf_reopened);
    assert_eq!(ny_woken_t2["status"], "decision");
    assert_eq!(ny_woken_t2["revision"].as_u64(), Some(rev_0 + 3));

    let ny_chosen_t2 = socket_call(
        &mut sf_reopened,
        &choice_sock_reopen,
        json!({
            "op": "choose",
            "player": &ny_player_2,
            "series": &series_a,
            "revision": rev_0 + 3,
            "id": "play-ST-047"
        }),
    );
    assert_eq!(
        ny_chosen_t2["status"], "chosen",
        "NY Turn 2 play after reopen failed: {ny_chosen_t2}"
    );
    assert_eq!(ny_chosen_t2["revision"].as_u64(), Some(rev_0 + 4));
    assert_eq!(ny_chosen_t2["view"]["acting_manager"], "san_francisco");

    play_regulation_card(&mut control_sf, "ST-003");
    play_regulation_card(&mut control_ny, "ST-047");
    assert_eq!(
        fs::read(&with_chat).unwrap(),
        fs::read(&without_chat).unwrap(),
        "series.json must remain byte-for-byte identical after reopen, talk reply, and resumed choices"
    );
    drop(sf_reopened);

    // =========================================================================
    // Assignment B: Human = NY, Opposing Manager = SF (Seed 61 Game 1 regulation)
    // =========================================================================
    let ny_human_with_chat = dir.path().join("ny-human-with-chat.json");
    let ny_human_without_chat = dir.path().join("ny-human-without-chat.json");
    setup_seed_61_regulation(&ny_human_with_chat);
    fs::copy(&ny_human_with_chat, &ny_human_without_chat).unwrap();

    let choice_sock_b = dir.path().join("choice-b.sock");
    let talk_sock_b = dir.path().join("talk-b.sock");
    let human_sock_b = dir.path().join("human-b.sock");
    let comp_b = companion_path(&ny_human_with_chat);
    let binding_sf = ManagerBinding {
        club: Seat::SanFrancisco,
        name: "Bruce Bochy".into(),
        provider: "deterministic-probe".into(),
    };

    let mut ny_table = HeadlessSeat::open_with_manager(
        &ny_human_with_chat,
        Seat::NewYork,
        manager::ManagerConfig {
            choice_socket: choice_sock_b.clone(),
            talk_socket: talk_sock_b.clone(),
            human_talk_socket: human_sock_b.clone(),
            companion_path: comp_b,
            binding: binding_sf,
        },
    );

    let sf_joined = socket_call(
        &mut ny_table,
        &choice_sock_b,
        json!({ "op": "join", "club": "san_francisco" }),
    );
    assert_eq!(sf_joined["status"], "joined");
    let sf_player = sf_joined["player"].as_str().unwrap().to_owned();
    let series_b = sf_joined["series"].as_str().unwrap().to_owned();
    let rev_b0 = sf_joined["revision"].as_u64().unwrap();
    // SF choice view sees SF's private On Deck ST-011 and hand, NEVER NY's private hand.
    assert_eq!(
        sf_joined["view"]["rosters"][0]["on_deck"]["card"]["identity"],
        "ST-011"
    );
    assert!(sf_joined["view"]["rosters"][1].get("hand").is_none());

    // Public talk view for Assignment B hides BOTH SF's On Deck ST-011 AND both clubs' hands!
    let talk_b = socket_call(&mut ny_table, &talk_sock_b, json!({ "op": "join" }));
    assert_eq!(talk_b["status"], "joined");
    let talk_b_session = talk_b["session"].as_str().unwrap().to_owned();
    assert!(!talk_b.to_string().contains("ST-011"));
    assert!(talk_b["view"]["game"]["rosters"][0].get("hand").is_none());
    assert!(talk_b["view"]["game"]["rosters"][1].get("hand").is_none());

    // SF commits play-ST-005 over choice.sock -> human NY sees Turn 1 NY pending choice!
    let sf_chosen = socket_call(
        &mut ny_table,
        &choice_sock_b,
        json!({
            "op": "choose",
            "player": &sf_player,
            "series": &series_b,
            "revision": rev_b0,
            "id": "play-ST-005"
        }),
    );
    assert_eq!(sf_chosen["status"], "chosen");
    assert_eq!(sf_chosen["view"]["acting_manager"], "new_york");

    // Human NY sends move-like chat, commits play-ST-052 before reply, then receives reply once.
    let ex_b1 = ny_table.human_say("Play ST-011 right now!");
    play_regulation_card(&mut ny_table, "ST-052");
    let ny_after = ny_table.observe_settled();
    assert_eq!(ny_after["revision"].as_u64(), Some(rev_b0 + 2));
    let reply_b1 = socket_call(
        &mut ny_table,
        &talk_sock_b,
        json!({
            "op": "reply",
            "session": &talk_b_session,
            "exchange_id": ex_b1,
            "text": "We keep our dugout plans to ourselves."
        }),
    );
    assert_eq!(reply_b1["status"], "replied");

    // Mirror identical plays on without-chat control -> exact byte-for-byte series.json parity!
    let mut ctrl_sf_b = HeadlessSeat::open(&ny_human_without_chat, Seat::SanFrancisco);
    let mut ctrl_ny_b = HeadlessSeat::open(&ny_human_without_chat, Seat::NewYork);
    play_regulation_card(&mut ctrl_sf_b, "ST-005");
    play_regulation_card(&mut ctrl_ny_b, "ST-052");
    assert_eq!(
        fs::read(&ny_human_with_chat).unwrap(),
        fs::read(&ny_human_without_chat).unwrap(),
        "Assignment B series.json bytes must be byte-for-byte identical with vs without chat"
    );
}

#[test]
fn manager_runtime_three_sockets_choose_wait_reply_wait_and_human_talk_socket() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("three-sockets.json");
    setup_seed_61_regulation(&save_path);

    let choice_sock = dir.path().join("choice.sock");
    let talk_sock = dir.path().join("talk.sock");
    let human_sock = dir.path().join("human-talk.sock");
    let comp = companion_path(&save_path);
    let binding = ManagerBinding {
        club: Seat::NewYork,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };

    let mut sf_table = HeadlessSeat::open_with_manager(
        &save_path,
        Seat::SanFrancisco,
        manager::ManagerConfig {
            choice_socket: choice_sock.clone(),
            talk_socket: talk_sock.clone(),
            human_talk_socket: human_sock.clone(),
            companion_path: comp,
            binding,
        },
    );

    // 1. talk.sock refuses human-only ops; human-talk.sock serves status & say.
    let refused_on_talk = socket_call(
        &mut sf_table,
        &talk_sock,
        json!({ "op": "say", "text": "Sneaky injection" }),
    );
    assert_eq!(refused_on_talk["status"], "refused");
    assert_eq!(refused_on_talk["reason"], "unsupported_operation");

    let st0 = socket_call(&mut sf_table, &human_sock, json!({ "op": "status" }));
    assert_eq!(st0["status"], "ok");
    assert_eq!(st0["talk_connected"], false);

    // 2. Join choice & talk sockets; human plays SF Turn 1 card -> NY uses choose with wait:true!
    let ny_joined = socket_call(
        &mut sf_table,
        &choice_sock,
        json!({ "op": "join", "club": "new_york", "session": "codex:t-choice" }),
    );
    assert_eq!(ny_joined["status"], "joined");
    let ny_player = ny_joined["player"].as_str().unwrap().to_owned();
    let series = ny_joined["series"].as_str().unwrap().to_owned();

    play_regulation_card(&mut sf_table, "ST-005");
    let rev1 = sf_table.observe_settled()["revision"].as_u64().unwrap();

    let ny_choose_wait = PendingSocketCall::start(
        &choice_sock,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": &series,
            "revision": rev1,
            "id": "play-ST-052",
            "wait": true,
            "timeout_seconds": 10
        }),
    );
    ny_choose_wait.pump_while_held(&mut sf_table, Duration::from_millis(80));

    // Human plays Turn 2 SF card -> wakes NY's held choose--wait with decision + standing: applied!
    play_regulation_card(&mut sf_table, "ST-003");
    let woke_ny = ny_choose_wait.finish(&mut sf_table);
    assert_eq!(woke_ny["status"], "decision");
    assert_eq!(woke_ny["choice"]["id"], "play-ST-052");
    assert_eq!(woke_ny["choice"]["standing"], "applied");

    // 3. Human terminal talk: say -> agent talk join + wait -> reply with wait:true -> human wait_reply!
    let talk_joined = socket_call(
        &mut sf_table,
        &talk_sock,
        json!({ "op": "join", "session_id": "codex:t-talk" }),
    );
    let talk_session = talk_joined["session"].as_str().unwrap().to_owned();

    let st1 = socket_call(&mut sf_table, &human_sock, json!({ "op": "status" }));
    assert_eq!(st1["talk_connected"], true);

    let sent = socket_call(
        &mut sf_table,
        &human_sock,
        json!({ "op": "say", "text": "Good start to the game!" }),
    );
    assert_eq!(sent["status"], "sent");
    let ex1 = sent["exchange_id"].as_u64().unwrap();

    let human_wait = PendingSocketCall::start(
        &human_sock,
        json!({ "op": "wait_reply", "exchange_id": ex1, "timeout_seconds": 10 }),
    );
    let agent_reply_wait = PendingSocketCall::start(
        &talk_sock,
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": ex1,
            "text": "Plenty of innings left, skip.",
            "wait": true,
            "timeout_seconds": 10
        }),
    );

    let got_reply = human_wait.finish(&mut sf_table);
    assert_eq!(got_reply["status"], "replied");
    assert_eq!(got_reply["reply"]["text"], "Plenty of innings left, skip.");

    // Second human say wakes agent's held reply--wait!
    let sent2 = socket_call(
        &mut sf_table,
        &human_sock,
        json!({ "op": "say", "text": "Watch the bottom of the second." }),
    );
    let ex2 = sent2["exchange_id"].as_u64().unwrap();
    let agent_woke2 = agent_reply_wait.finish(&mut sf_table);
    assert_eq!(agent_woke2["status"], "exchange");
    assert_eq!(agent_woke2["exchange"]["exchange_id"], ex2);
    assert_eq!(agent_woke2["replied"]["exchange_id"], ex1);
}

fn rect_from_json(value: &Value) -> Rect {
    let arr = value.as_array().expect("rect json is [x, y, w, h]");
    let x = arr[0].as_f64().unwrap() as f32;
    let y = arr[1].as_f64().unwrap() as f32;
    let w = arr[2].as_f64().unwrap() as f32;
    let h = arr[3].as_f64().unwrap() as f32;
    Rect::new(x, y, x + w, y + h)
}

fn assert_stage_and_dock_clear_and_choices_inside_stage(obs: &Value, context: &str) {
    let pb = &obs["table"]["press_box"];
    assert!(
        pb.is_object(),
        "expected press_box in observe payload ({context}): {obs}"
    );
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
        if control["choice"].is_string() {
            assert_eq!(
                control["on_screen"].as_bool(),
                Some(true),
                "legal choice {} must be on_screen ({context}): {control}",
                control["choice"]
            );
            let pos = control["position"].as_array().unwrap();
            let x = pos[0].as_f64().unwrap() as f32;
            let y = pos[1].as_f64().unwrap() as f32;
            assert!(
                x >= stage.min.x - 1.0
                    && x <= stage.max.x + 1.0
                    && y >= stage.min.y - 1.0
                    && y <= stage.max.y + 1.0,
                "legal choice {} at ({x}, {y}) must stay inside stage_rect {stage:?} ({context})",
                control["choice"]
            );
        }
    }
}

fn choice_positions(obs: &Value) -> Vec<(String, [f64; 2])> {
    let mut out: Vec<_> = obs["table"]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|control| {
            let name = control["choice"].as_str()?.to_owned();
            let pos = control["position"].as_array()?;
            Some((name, [pos[0].as_f64().unwrap(), pos[1].as_f64().unwrap()]))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn assert_composer_caret_visible(app: &mut App) -> u32 {
    let (text, layout, node, transform, clip) = app
        .world_mut()
        .query_filtered::<(
            &Text,
            &TextLayoutInfo,
            &ComputedNode,
            &UiGlobalTransform,
            &CalculatedClip,
        ), With<press_box::ComposerDraftText>>()
        .single(app.world())
        .expect("one visible composer draft");
    assert!(text.ends_with('|'), "the composer has keyboard focus");
    let run = layout.run_geometry.last().expect("laid-out caret line");
    let origin = node.content_box().min;
    for corner in [run.bounds.min, run.bounds.max] {
        let point = *transform * (origin + corner);
        assert!(
            clip.contains_point(point),
            "caret line corner {point:?} is outside the visible composer: {clip:?}"
        );
    }
    layout
        .glyphs
        .last()
        .expect("laid-out caret glyph")
        .line_index
}

#[test]
fn press_box_composer_keeps_the_caret_line_visible_across_wrapped_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("draft.json");
    let game = Game::open_game_one(&path, Some(61)).unwrap();
    let mut table = table_on(
        dir.path(),
        &path,
        "draft",
        game,
        Seat::SanFrancisco,
        UVec2::new(1280, 800),
    );
    table.activate_component("press-box-toggle");
    table.activate_component("press-box-composer");
    table.type_text("Good luck tonight.");
    assert_eq!(assert_composer_caret_visible(&mut table.app), 0);

    table.type_text(&" Watch the runner and read the signs.".repeat(12));
    let line = assert_composer_caret_visible(&mut table.app);
    assert!(line >= 6, "the draft must exceed the composer's height cap");

    for _ in 0..64 {
        table.type_text("x");
        if assert_composer_caret_visible(&mut table.app) > line {
            test_support::press(
                &mut table.app,
                table.window,
                KeyCode::Backspace,
                Key::Backspace,
            );
            table.app.update();
            assert_eq!(assert_composer_caret_visible(&mut table.app), line);
            return;
        }
    }
    panic!("the extra characters should wrap onto another line");
}

#[test]
fn press_box_ui_layout_focus_scroll_remarks_mute_and_non_shift_at_both_window_sizes() {
    let dir = tempfile::tempdir().unwrap();

    // 0. When ManagerRuntime is absent, press_box MUST be completely absent from observe!
    let solo_path = dir.path().join("solo-no-manager.json");
    let _ = Game::open_game_one(&solo_path, Some(53)).unwrap();
    let mut solo = HeadlessSeat::open(&solo_path, Seat::SanFrancisco);
    let solo_obs = solo.observe_settled();
    assert!(
        solo_obs["table"].get("press_box").is_none(),
        "press_box must be absent when ManagerRuntime is not installed"
    );
    drop(solo);

    // 1. Opening + Regulation + Visitor Save geometry, focus, composer, remarks, scroll, mute, reopen!
    let save_path = dir.path().join("seed-53-press-box.json");
    let _ = Game::open_game_one(&save_path, Some(53)).unwrap();
    let choice_sock = dir.path().join("pb-choice.sock");
    let talk_sock = dir.path().join("pb-talk.sock");
    let human_sock = dir.path().join("pb-human.sock");
    let comp_path = companion_path(&save_path);
    let binding = ManagerBinding {
        club: Seat::NewYork,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };

    let mut table = HeadlessSeat::open_with_manager_sized(
        &save_path,
        Seat::SanFrancisco,
        manager::ManagerConfig {
            choice_socket: choice_sock.clone(),
            talk_socket: talk_sock.clone(),
            human_talk_socket: human_sock.clone(),
            companion_path: comp_path.clone(),
            binding: binding.clone(),
        },
        UVec2::new(1080, 720),
    );

    // Check Opening at 1080x720 (closed strip -> open dock) and 3756x2074 (closed -> open),
    // including card help and Buy Row inspection with dock open!
    for &(w, h) in &[(1080u32, 720u32), (3756u32, 2074u32)] {
        table.resize(UVec2::new(w, h));
        let closed = table.observe_settled();
        assert_eq!(closed["table"]["press_box"]["open"], false);
        assert_eq!(closed["table"]["press_box"]["compact_only"], false);
        assert_eq!(closed["table"]["press_box"]["choice_connected"], false);
        assert_eq!(closed["table"]["press_box"]["talk_connected"], false);
        assert_stage_and_dock_clear_and_choices_inside_stage(
            &closed,
            &format!("opening closed {w}x{h}"),
        );

        let opened = table.activate_component("press-box-toggle");
        assert_eq!(opened["table"]["press_box"]["open"], true);
        assert_eq!(opened["table"]["press_box"]["compact_only"], false);
        assert_stage_and_dock_clear_and_choices_inside_stage(
            &opened,
            &format!("opening open {w}x{h}"),
        );

        // With dock open and composer_focused == false, Tab card focus + help + Buy Row inspection work!
        let tabbed = table.press_key("Tab");
        assert!(
            tabbed["table"]["focus"].is_object(),
            "Tab must focus a card while dock is open and composer is unfocused ({w}x{h})"
        );
        assert!(
            tabbed["table"]["hand_inspection"].is_object(),
            "card help must open via keyboard while dock is open ({w}x{h}), focus={}",
            tabbed["table"]["focus"]
        );
        let buy_row = table.activate_component("inspect-buy-row");
        assert!(
            buy_row["table"]["controls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["component"].as_str() == Some("close-inspection")),
            "Buy Row inspection must open with dock open ({w}x{h})"
        );
        // Pressing Escape with dock open and composer unfocused closes Buy Row inspection cleanly!
        let back = table.press_key("Escape");
        assert!(
            back["table"]["controls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["component"].as_str() == Some("inspect-buy-row")),
            "Escape must close Buy Row inspection when dock is open and composer is unfocused ({w}x{h})"
        );
        assert_stage_and_dock_clear_and_choices_inside_stage(
            &back,
            &format!("opening back {w}x{h}"),
        );

        // Close dock back for next size iteration.
        let closed_again = table.activate_component("press-box-toggle");
        assert_eq!(closed_again["table"]["press_box"]["open"], false);
    }

    // Back to 1080x720: test opening card selection + composer draft + keyboard isolation + toggle survival!
    table.resize(UVec2::new(1080, 720));
    let opened = table.activate_component("press-box-toggle");
    assert_eq!(opened["table"]["press_box"]["open"], true);

    // Select an opening hand card (opening_card) before focusing composer.
    let first_hand_component = opened["table"]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|c| {
            let name = c["component"].as_str()?;
            name.starts_with("inspect-ST-").then(|| name.to_owned())
        })
        .expect("opening hand card selection component exists");
    let selected_obs = table.activate_component(&first_hand_component);
    let selected_before = table.app.world().resource::<Interface>().opening_card;
    assert!(selected_before.is_some(), "opening card must be selected");
    let focus_before_typing = selected_obs["table"]["focus"].clone();

    // Focus composer, type draft + Backspace + Tab + Space (proving gameplay hotkeys & Tab do NOT fire!).
    let focused_comp = table.activate_component("press-box-composer");
    assert_eq!(focused_comp["table"]["press_box"]["composer_focused"], true);
    table.type_text("Good luck!");
    // Backspace pops the trailing '!'
    {
        let window = table.window;
        table
            .app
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
        table.app.update();
    }
    let after_tab_while_typing = table.press_key("Tab");
    assert_eq!(
        after_tab_while_typing["table"]["press_box"]["composer_focused"], true,
        "Tab must not blur composer"
    );
    assert_eq!(
        after_tab_while_typing["table"]["focus"], focus_before_typing,
        "Tab while composer_focused must not move card_focus"
    );
    table.type_text(" tonight");
    let typed = table.observe_settled();
    assert_eq!(typed["table"]["press_box"]["draft"], "Good luck tonight");
    assert_eq!(
        table.app.world().resource::<Interface>().opening_card,
        selected_before,
        "typing in composer must preserve selected opening card"
    );

    // Escape blurs composer (preserving draft and keeping dock open).
    let blurred = table.press_key("Escape");
    assert_eq!(blurred["table"]["press_box"]["composer_focused"], false);
    assert_eq!(blurred["table"]["press_box"]["open"], true);
    assert_eq!(blurred["table"]["press_box"]["draft"], "Good luck tonight");

    // Closing dock preserves BOTH draft AND selected opening_card!
    let closed_with_draft = table.activate_component("press-box-toggle");
    assert_eq!(closed_with_draft["table"]["press_box"]["open"], false);
    assert_eq!(
        closed_with_draft["table"]["press_box"]["draft"],
        "Good luck tonight"
    );
    assert_eq!(
        table.app.world().resource::<Interface>().opening_card,
        selected_before,
        "closing dock must preserve selected opening card"
    );

    // Reopen dock -> draft and selected opening_card still intact!
    let reopened = table.activate_component("press-box-toggle");
    assert_eq!(reopened["table"]["press_box"]["open"], true);
    assert_eq!(reopened["table"]["press_box"]["draft"], "Good luck tonight");
    assert_eq!(
        table.app.world().resource::<Interface>().opening_card,
        selected_before
    );

    // Join choice.sock and talk.sock -> opponent delivers an opening remark via op: "remark"!
    let ny_choice = socket_call(
        &mut table,
        &choice_sock,
        json!({ "op": "join", "club": "new_york" }),
    );
    let ny_player = ny_choice["player"].as_str().unwrap().to_owned();
    let series = ny_choice["series"].as_str().unwrap().to_owned();
    let talk_joined = socket_call(&mut table, &talk_sock, json!({ "op": "join" }));
    let talk_session = talk_joined["session"].as_str().unwrap().to_owned();

    let opening_remark = socket_call(
        &mut table,
        &talk_sock,
        json!({
            "op": "remark",
            "session": &talk_session,
            "remark_id": "g1-opening",
            "text": "Casey here from the New York dugout. Ready for first pitch?"
        }),
    );
    assert_eq!(opening_remark["status"], "remarked");

    // Observe: connected flags true, remark rendered in visible_transcript!
    let with_remark = table.observe_settled();
    assert_eq!(with_remark["table"]["press_box"]["choice_connected"], true);
    assert_eq!(with_remark["table"]["press_box"]["talk_connected"], true);
    assert_eq!(
        with_remark["table"]["press_box"]["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        with_remark["table"]["press_box"]["visible_transcript"][0]["text"],
        "Casey here from the New York dugout. Ready for first pitch?"
    );

    // Send human draft via press-box-send -> waiting_on_talk == true while waiting_on_play == false (human turn)!
    let after_send = table.activate_component("press-box-send");
    assert_eq!(after_send["table"]["press_box"]["draft"], "");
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

    // Commit human opening choice (KeepSix) WHILE reply is outstanding!
    // Then waiting_on_play == true AND waiting_on_talk == true simultaneously (distinct indicators!).
    let after_keep = table.activate_choice("keep-six");
    assert_eq!(after_keep["table"]["press_box"]["waiting_on_play"], true);
    assert_eq!(after_keep["table"]["press_box"]["waiting_on_talk"], true);
    assert_eq!(
        after_keep["table"]["press_box"]["play_status"],
        "Play: Waiting on NY (joined)"
    );
    assert_eq!(
        after_keep["table"]["press_box"]["talk_status"],
        "Talk: Waiting on reply"
    );

    // NY commits KeepSix + Turn 1 play-ST-059 -> now human SF has a regulation decision!
    let ny_rev = after_keep["revision"].as_u64().unwrap();
    let ny_keep = socket_call(
        &mut table,
        &choice_sock,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": &series,
            "revision": ny_rev,
            "id": "keep-six"
        }),
    );
    assert_eq!(ny_keep["status"], "chosen");
    let rev_t1 = ny_keep["revision"].as_u64().unwrap();
    let ny_t1 = socket_call(
        &mut table,
        &choice_sock,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": &series,
            "revision": rev_t1,
            "id": "play-ST-059"
        }),
    );
    assert_eq!(ny_t1["status"], "chosen");

    // Regulation screen at 1080x720 and 3756x2074: verify zero overlap and legal controls inside stage_rect.
    for &(w, h) in &[(3756u32, 2074u32), (1080u32, 720u32)] {
        table.resize(UVec2::new(w, h));
        let reg = table.observe_settled();
        assert_stage_and_dock_clear_and_choices_inside_stage(
            &reg,
            &format!("regulation open {w}x{h}"),
        );
    }

    // Record exact legal baseball control [x, y] positions AND active card_focus BEFORE incoming reply!
    let before_reply = table.press_key("Tab");
    let positions_before = choice_positions(&before_reply);
    let focus_before_reply = before_reply["table"]["focus"].clone();
    assert!(!positions_before.is_empty());
    assert!(focus_before_reply.is_object());

    // Deliver manager reply while SF's regulation choice and card_focus are active!
    let ex1 = before_reply["table"]["press_box"]["pending_exchanges"][0]["exchange_id"]
        .as_u64()
        .unwrap();
    let rep1 = socket_call(
        &mut table,
        &talk_sock,
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": ex1,
            "text": "Good luck to you too, skip. Watch the fastball."
        }),
    );
    assert_eq!(rep1["status"], "replied");

    let after_reply = table.observe_settled();
    assert_eq!(
        choice_positions(&after_reply),
        positions_before,
        "incoming manager reply MUST NOT shift any legal baseball control position!"
    );
    assert_eq!(
        after_reply["table"]["focus"], focus_before_reply,
        "incoming manager reply MUST NOT steal or disturb card_focus!"
    );
    assert_eq!(after_reply["table"]["press_box"]["waiting_on_talk"], false);

    // Populate enough messages to overflow transcript viewport, scroll up (pinned_to_bottom == false),
    // deliver a new incoming reply -> verify scroll_offset stays preserved and unread_replies increments!
    for i in 1..=14 {
        let ex = table.human_say(&format!(
            "Inning chatter line #{i} from San Francisco dugout."
        ));
        let rep = socket_call(
            &mut table,
            &talk_sock,
            json!({
                "op": "reply",
                "session": &talk_session,
                "exchange_id": ex,
                "text": format!("Reply #{i}: Casey Stengel keeping an eye on the corners and bullpen.")
            }),
        );
        assert_eq!(rep["status"], "replied");
    }
    let full = table.observe_settled();
    let max_scroll = full["table"]["press_box"]["max_scroll"].as_f64().unwrap();
    assert!(
        max_scroll > 50.0,
        "overflowing transcript must have positive max_scroll, got {max_scroll}"
    );
    assert_eq!(full["table"]["press_box"]["pinned_to_bottom"], true);

    // Scroll up twice so we are clearly reading earlier messages (pinned_to_bottom == false).
    let _ = table.activate_component("press-box-scroll-up");
    let scrolled_up = table.activate_component("press-box-scroll-up");
    assert_eq!(scrolled_up["table"]["press_box"]["pinned_to_bottom"], false);
    let saved_scroll = scrolled_up["table"]["press_box"]["scroll_offset"]
        .as_f64()
        .unwrap();
    assert!(
        saved_scroll < max_scroll - 10.0,
        "scroll_offset {saved_scroll} should move up from {max_scroll}"
    );

    // Deliver a new opponent remark while user is scrolled up -> scroll_offset preserved, unread_replies == 1!
    let unread_remark = socket_call(
        &mut table,
        &talk_sock,
        json!({
            "op": "remark",
            "session": &talk_session,
            "remark_id": "mid-t1-note",
            "text": "Still reading the old notes, skip? We are ready when you are."
        }),
    );
    assert_eq!(unread_remark["status"], "remarked");
    let after_scroll_arrival = table.observe_settled();
    assert_eq!(
        after_scroll_arrival["table"]["press_box"]["pinned_to_bottom"],
        false
    );
    assert!(
        (after_scroll_arrival["table"]["press_box"]["scroll_offset"]
            .as_f64()
            .unwrap()
            - saved_scroll)
            .abs()
            < 0.5,
        "incoming message must preserve scroll_offset when scrolled up"
    );
    assert_eq!(
        after_scroll_arrival["table"]["press_box"]["unread_replies"],
        1
    );

    // Scrolling back to the bottom restores pinned_to_bottom == true and clears unread_replies!
    let mut back_to_bottom = after_scroll_arrival;
    for _ in 0..8 {
        if back_to_bottom["table"]["press_box"]["pinned_to_bottom"] == true {
            break;
        }
        back_to_bottom = table.activate_component("press-box-scroll-down");
    }
    assert_eq!(
        back_to_bottom["table"]["press_box"]["pinned_to_bottom"],
        true
    );
    assert_eq!(back_to_bottom["table"]["press_box"]["unread_replies"], 0);

    // Toggle mute ON via press-box-mute while a reply is outstanding -> reply arrives muted -> reopen preserves mute!
    let muted_ex = table.human_say("Can you hear me if I mute the booth?");
    let muted_obs = table.activate_component("press-box-mute");
    assert_eq!(muted_obs["table"]["press_box"]["muted"], true);
    assert_eq!(
        muted_obs["table"]["press_box"]["talk_status"],
        "Talk: Muted"
    );
    let muted_rep = socket_call(
        &mut table,
        &talk_sock,
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": muted_ex,
            "text": "Whispered while muted — hidden until unmuted."
        }),
    );
    assert_eq!(muted_rep["status"], "replied");
    assert_eq!(muted_rep["delivered_while_muted"], true);
    let hidden_obs = table.observe_settled();
    let hidden_count = hidden_obs["table"]["press_box"]["visible_transcript"]
        .as_array()
        .unwrap()
        .len();
    assert!(
        !hidden_obs["table"]["press_box"]["visible_transcript"]
            .to_string()
            .contains("Whispered while muted"),
        "muted reply must stay hidden while muted"
    );
    let rev_before_reopen = hidden_obs["revision"].as_u64().unwrap();
    drop(table);

    // Reopen save -> muted == true, transcript, manager binding, and pending SF decision all persist!
    let choice_sock_2 = dir.path().join("pb-choice-2.sock");
    let talk_sock_2 = dir.path().join("pb-talk-2.sock");
    let human_sock_2 = dir.path().join("pb-human-2.sock");
    let mut reopened_table = HeadlessSeat::open_with_manager_sized(
        &save_path,
        Seat::SanFrancisco,
        manager::ManagerConfig {
            choice_socket: choice_sock_2,
            talk_socket: talk_sock_2,
            human_talk_socket: human_sock_2,
            companion_path: comp_path,
            binding: binding.clone(),
        },
        UVec2::new(1080, 720),
    );
    let reopened_obs = reopened_table.observe_settled();
    assert_eq!(reopened_obs["revision"].as_u64(), Some(rev_before_reopen));
    assert_eq!(reopened_obs["table"]["press_box"]["muted"], true);
    assert_eq!(
        reopened_obs["table"]["press_box"]["manager"]["name"],
        binding.name
    );
    assert_eq!(
        reopened_obs["table"]["press_box"]["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        hidden_count
    );

    // Unmute via press-box-mute -> reveals the muted reply!
    let unmuted_obs = reopened_table.activate_component("press-box-mute");
    assert_eq!(unmuted_obs["table"]["press_box"]["muted"], false);
    assert_eq!(
        unmuted_obs["table"]["press_box"]["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        hidden_count + 1
    );
    assert!(
        unmuted_obs["table"]["press_box"]["visible_transcript"]
            .to_string()
            .contains("Whispered while muted"),
        "unmuting must reveal reply delivered while muted"
    );
}

#[test]
fn regulation_and_visitor_save_with_press_box_both_human_seats_to_sf_4_3_ny() {
    let dir = tempfile::tempdir().unwrap();

    // Helper for the opposing manager playing one regulation turn (+ Glove if prompted) over choice.sock.
    let agent_play =
        |table: &mut HeadlessSeat, sock: &Path, player: &str, series: &str, serial: u8| {
            let obs = socket_call(table, sock, json!({ "op": "observe", "player": player }));
            let rev = obs["revision"].as_u64().unwrap();
            let chosen = socket_call(
                table,
                sock,
                json!({
                    "op": "choose",
                    "player": player,
                    "series": series,
                    "revision": rev,
                    "id": format!("play-ST-{serial:03}")
                }),
            );
            assert_eq!(
                chosen["status"], "chosen",
                "opponent play ST-{serial:03} failed: {chosen}"
            );
            if let Some(options) = chosen["view"]["options"].as_array()
                && let Some(cancel) = options.iter().find_map(|opt| {
                    let id = opt["id"].as_str()?;
                    id.starts_with("cancel-hit-").then(|| id.to_owned())
                })
            {
                let glove_rev = chosen["revision"].as_u64().unwrap();
                let gloved = socket_call(
                    table,
                    sock,
                    json!({
                        "op": "choose",
                        "player": player,
                        "series": series,
                        "revision": glove_rev,
                        "id": cancel
                    }),
                );
                assert_eq!(
                    gloved["status"], "chosen",
                    "opponent glove failed: {gloved}"
                );
            }
        };

    let turns: [(u8, u8); 6] = [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)];

    // =========================================================================
    // Assignment A: Human = SF, Opposing Manager = NY (full Seed 53 Game 1 -> SF 4-3 NY)
    // =========================================================================
    {
        let save = dir.path().join("seed-53-human-sf.json");
        let _ = Game::open_game_one(&save, Some(53)).unwrap();
        let choice_sock = dir.path().join("sf-choice.sock");
        let talk_sock = dir.path().join("sf-talk.sock");
        let human_sock = dir.path().join("sf-human.sock");
        let comp = companion_path(&save);
        let mut table = HeadlessSeat::open_with_manager_sized(
            &save,
            Seat::SanFrancisco,
            manager::ManagerConfig {
                choice_socket: choice_sock.clone(),
                talk_socket: talk_sock.clone(),
                human_talk_socket: human_sock,
                companion_path: comp,
                binding: ManagerBinding {
                    club: Seat::NewYork,
                    name: "Casey Stengel".into(),
                    provider: "codex".into(),
                },
            },
            UVec2::new(1080, 720),
        );

        // Before NY joins: human commits KeepSix -> Press Box shows Waiting on NY (not joined).
        let after_sf_open = table.activate_choice("keep-six");
        assert_eq!(
            after_sf_open["table"]["press_box"]["play_status"],
            "Play: Waiting on NY (not joined)"
        );

        // NY joins choice.sock (cannot claim human SF!).
        let wrong_claim = socket_call(
            &mut table,
            &choice_sock,
            json!({ "op": "join", "club": "san_francisco" }),
        );
        assert_eq!(wrong_claim["status"], "refused");
        let ny_join = socket_call(
            &mut table,
            &choice_sock,
            json!({ "op": "join", "club": "new_york" }),
        );
        let ny_player = ny_join["player"].as_str().unwrap().to_owned();
        let series = ny_join["series"].as_str().unwrap().to_owned();
        assert_eq!(
            table.observe_settled()["table"]["press_box"]["play_status"],
            "Play: Waiting on NY (joined)"
        );

        // NY commits KeepSix.
        let rev = table.observe_settled()["revision"].as_u64().unwrap();
        assert_eq!(
            socket_call(
                &mut table,
                &choice_sock,
                json!({ "op": "choose", "player": &ny_player, "series": &series, "revision": rev, "id": "keep-six" })
            )["status"],
            "chosen"
        );

        // All 6 regulation turns (+ Glove): NY acts first, then SF acts.
        for (ny_card, sf_card) in turns {
            // While NY acts, human SF cannot play out of turn.
            let waiting_obs = table.observe_settled();
            assert_eq!(waiting_obs["table"]["press_box"]["waiting_on_play"], true);
            agent_play(&mut table, &choice_sock, &ny_player, &series, ny_card);

            // While SF acts, NY choice.sock is refused for wrong seat!
            let sf_turn = table.observe_settled();
            assert_eq!(sf_turn["table"]["press_box"]["waiting_on_play"], false);
            assert_eq!(
                sf_turn["table"]["press_box"]["play_status"],
                "Play: Your turn"
            );
            let wrong_seat = socket_call(
                &mut table,
                &choice_sock,
                json!({
                    "op": "choose",
                    "player": &ny_player,
                    "series": &series,
                    "revision": sf_turn["revision"].as_u64().unwrap(),
                    "id": "decline-visitor-save"
                }),
            );
            assert_eq!(wrong_seat["status"], "refused");
            play_regulation_card(&mut table, &format!("ST-{sf_card:03}"));
        }

        // Visitor Save belongs to NY!
        let vs_obs = table.observe_settled();
        assert_eq!(vs_obs["table"]["press_box"]["waiting_on_play"], true);
        let vs_rev = vs_obs["revision"].as_u64().unwrap();
        let declined = socket_call(
            &mut table,
            &choice_sock,
            json!({
                "op": "choose",
                "player": &ny_player,
                "series": &series,
                "revision": vs_rev,
                "id": "decline-visitor-save"
            }),
        );
        assert_eq!(declined["status"], "chosen");

        let final_obs = table.observe_settled();
        assert_eq!(final_obs["observation"]["field"]["diamonds"][0]["score"], 4);
        assert_eq!(final_obs["observation"]["field"]["diamonds"][1]["score"], 3);
        assert!(has_choice(&final_obs, "open-buy-round"));
        assert_eq!(
            final_obs["table"]["press_box"]["play_status"],
            "Play: Your turn"
        );
    }

    // =========================================================================
    // Assignment B: Human = NY, Opposing Manager = SF (full Seed 53 Game 1 -> SF 4-3 NY,
    // including Human Visitor Save with Press Box open at 1080x720 and 3756x2074!)
    // =========================================================================
    {
        let save = dir.path().join("seed-53-human-ny.json");
        let _ = Game::open_game_one(&save, Some(53)).unwrap();
        let choice_sock = dir.path().join("ny-choice.sock");
        let talk_sock = dir.path().join("ny-talk.sock");
        let human_sock = dir.path().join("ny-human.sock");
        let comp = companion_path(&save);
        let mut table = HeadlessSeat::open_with_manager_sized(
            &save,
            Seat::NewYork,
            manager::ManagerConfig {
                choice_socket: choice_sock.clone(),
                talk_socket: talk_sock,
                human_talk_socket: human_sock,
                companion_path: comp,
                binding: ManagerBinding {
                    club: Seat::SanFrancisco,
                    name: "Bruce Bochy".into(),
                    provider: "codex".into(),
                },
            },
            UVec2::new(1080, 720),
        );

        let wrong_claim = socket_call(
            &mut table,
            &choice_sock,
            json!({ "op": "join", "club": "new_york" }),
        );
        assert_eq!(wrong_claim["status"], "refused");
        let sf_join = socket_call(
            &mut table,
            &choice_sock,
            json!({ "op": "join", "club": "san_francisco" }),
        );
        let sf_player = sf_join["player"].as_str().unwrap().to_owned();
        let series = sf_join["series"].as_str().unwrap().to_owned();

        // Both commit KeepSix.
        let _ = table.activate_choice("keep-six");
        let rev = table.observe_settled()["revision"].as_u64().unwrap();
        assert_eq!(
            socket_call(
                &mut table,
                &choice_sock,
                json!({ "op": "choose", "player": &sf_player, "series": &series, "revision": rev, "id": "keep-six" })
            )["status"],
            "chosen"
        );

        // Open Press Box for regulation & Visitor Save!
        let _ = table.activate_component("press-box-toggle");

        for (ny_card, sf_card) in turns {
            let ny_turn = table.observe_settled();
            assert_eq!(ny_turn["table"]["press_box"]["waiting_on_play"], false);
            let wrong_seat = socket_call(
                &mut table,
                &choice_sock,
                json!({
                    "op": "choose",
                    "player": &sf_player,
                    "series": &series,
                    "revision": ny_turn["revision"].as_u64().unwrap(),
                    "id": format!("play-ST-{sf_card:03}")
                }),
            );
            assert_eq!(wrong_seat["status"], "refused");
            play_regulation_card(&mut table, &format!("ST-{ny_card:03}"));

            let wait_sf = table.observe_settled();
            assert_eq!(
                wait_sf["table"]["press_box"]["play_status"],
                "Play: Waiting on SF (joined)"
            );
            agent_play(&mut table, &choice_sock, &sf_player, &series, sf_card);
        }

        // Visitor Save belongs to Human NY! Verify layout at BOTH 1080x720 and 3756x2074 with dock open!
        for &(w, h) in &[(1080u32, 720u32), (3756u32, 2074u32)] {
            table.resize(UVec2::new(w, h));
            let vs = table.observe_settled();
            assert!(has_choice(&vs, "decline-visitor-save"));
            assert_stage_and_dock_clear_and_choices_inside_stage(
                &vs,
                &format!("visitor save open {w}x{h}"),
            );
        }
        let final_obs = table.activate_choice("decline-visitor-save");
        assert_eq!(final_obs["observation"]["field"]["diamonds"][0]["score"], 4);
        assert_eq!(final_obs["observation"]["field"]["diamonds"][1]["score"], 3);
        assert_eq!(
            final_obs["table"]["press_box"]["play_status"],
            "Play: Waiting on SF (joined)"
        );
        // SF's next decision on choice.sock is open-buy-round!
        let sf_final = socket_call(
            &mut table,
            &choice_sock,
            json!({ "op": "observe", "player": &sf_player }),
        );
        assert!(
            sf_final["view"]["options"]
                .as_array()
                .unwrap()
                .iter()
                .any(|opt| opt["id"].as_str() == Some("open-buy-round")),
            "SF must receive open-buy-round after NY declines Visitor Save: {sf_final}"
        );
    }
}

/// Each drawn empty Buy Row slot and offer face as (center, size), left to right.
fn buy_row_rects(app: &mut App) -> (Vec<(Vec2, Vec2)>, Vec<(Card, Vec2, Vec2)>) {
    let mut empty: Vec<_> = app
        .world_mut()
        .query_filtered::<(&ComputedNode, &UiGlobalTransform), With<market::EmptySlot>>()
        .iter(app.world())
        .map(|(node, at)| (at.translation, node.size()))
        .collect();
    empty.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let mut faces: Vec<_> = app
        .world_mut()
        .query::<(&market::OfferFace, &ComputedNode, &UiGlobalTransform)>()
        .iter(app.world())
        .map(|(face, node, at)| (face.0, at.translation, node.size()))
        .collect();
    faces.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    (empty, faces)
}

/// The desk at an empty Buy Row slot: a plain outline in the slot's place with no face,
/// price or Sign, beside an empty Free Agent Deck.
fn assert_empty_slots(seat: &mut HeadlessSeat, empty_slots: &[u8], context: &str) {
    let view = seat.observe_settled();
    let observation = &view["observation"];
    assert_eq!(observation["free_agent_deck"], 0, "{context}");
    for slot in 1..=6u8 {
        let empty = empty_slots.contains(&slot);
        let offer = &observation["offers"][usize::from(slot - 1)];
        assert_eq!(
            offer.is_null(),
            empty,
            "slot {slot} offer ({context}): {offer}"
        );
        let controls = view["table"]["controls"].as_array().unwrap();
        let inspect = format!("inspect-slot-{slot}");
        let sign = format!("sign-{slot}-");
        assert_eq!(
            controls
                .iter()
                .any(|control| control["component"].as_str() == Some(inspect.as_str())),
            !empty,
            "slot {slot} inspection ({context})"
        );
        if empty {
            assert!(
                !controls.iter().any(|control| control["choice"]
                    .as_str()
                    .is_some_and(|choice| choice.starts_with(&sign))),
                "an empty slot offers no Sign ({context})"
            );
        }
    }

    let app = &mut seat.app;
    let (empty, faces) = buy_row_rects(app);
    assert_eq!(empty.len(), empty_slots.len(), "{context}");
    assert_eq!(faces.len(), 6 - empty_slots.len(), "{context}");
    // Slots are evenly spaced, so each empty outline sits where its face would be.
    let first = faces[0].1;
    let stride = faces[1].1.x - first.x;
    for (&(center, size), &slot) in empty.iter().zip(empty_slots) {
        let expected = Vec2::new(first.x + stride * f32::from(slot - 1), first.y);
        assert!(
            center.distance(expected) < 1.5 && (size - faces[0].2).abs().max_element() < 1.5,
            "empty slot {slot} at {center:?} {size:?}, expected {expected:?} {:?} ({context})",
            faces[0].2
        );
        // Nothing is drawn in the outline or in the price band beneath it.
        let area =
            Rect::from_center_size(center + Vec2::Y * size.y * 0.15, size * Vec2::new(1., 1.3));
        let mut drawn = app.world_mut().query::<(
            Entity,
            &ComputedNode,
            &UiGlobalTransform,
            Option<&Text>,
            Option<&ImageNode>,
        )>();
        for (entity, node, at, text, image) in drawn.iter(app.world()) {
            if (text.is_some() || image.is_some()) && area.contains(at.translation) {
                panic!(
                    "{entity:?} {:?} drawn in empty slot {slot} at {:?} size {:?} ({context})",
                    text.map(|text| text.0.clone()),
                    at.translation,
                    node.size()
                );
            }
        }
    }
    let empty_nodes: Vec<_> = app
        .world_mut()
        .query_filtered::<(&Node, &BorderColor, Option<&Children>), With<market::EmptySlot>>()
        .iter(app.world())
        .map(|(node, border, children)| (node.border, *border, children.map_or(0, |c| c.len())))
        .collect();
    for (border, color, children) in empty_nodes {
        assert!(
            matches!(border.left, Val::Px(width) if width > 0.),
            "{context}"
        );
        assert_ne!(
            color.left,
            Color::NONE,
            "the outline is visible ({context})"
        );
        assert_eq!(children, 0, "the outline is plain ({context})");
    }

    let texts: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    let deck = texts.iter().position(|text| text == "Free Agent Deck");
    assert!(deck.is_some(), "{context}");
    assert!(
        texts.iter().any(|text| text == "Empty"),
        "the Free Agent Deck pile reads Empty ({context}): {texts:?}"
    );
}

#[test]
fn last_free_agent_review_desk_leaves_the_bought_slot_empty_and_signs_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("last-free-agent.json");
    let game = test_support::last_free_agent_slot_emptied(&path);
    let mut seat = HeadlessSeat::open_game(game, Seat::SanFrancisco, None, UVec2::new(1080, 720));
    seat.app.add_systems(
        Update,
        market::present
            .after(card_focus::interact)
            .before(field::hand::present),
    );
    assert_empty_slots(&mut seat, &[5], "SF buys at 1080x720");
    seat.resize(UVec2::new(3756, 2074));
    assert_empty_slots(&mut seat, &[5], "SF buys at 3756x2074");

    // The remaining offers stay usable: San Francisco signs Maury Aparicio from slot 6.
    let view = seat.observe_settled();
    let maury = &view["observation"]["offers"][5]["player"]["card"];
    assert_eq!(maury["identity"], "FA-066");
    let sign = format!("sign-6-{}", maury["instance"]);
    seat.activate_component("inspect-slot-6");
    let after = seat.activate_choice(&sign);
    let demote = after["observation"]["decision"]["eligible"][0].clone();
    let demote = format!(
        "demote-{}-{}",
        demote["identity"].as_str().unwrap(),
        demote["instance"]
    );
    seat.activate_component(&format!(
        "inspect-{}",
        after["observation"]["decision"]["eligible"][0]["identity"]
            .as_str()
            .unwrap()
    ));
    seat.activate_choice(&demote);
    assert_empty_slots(&mut seat, &[5, 6], "after SF signs at 3756x2074");
    drop(seat);

    // Reopening replays both empty slots on the other seat.
    let game = Game::open_buy_round_fixture(
        &path,
        baseball_highlights_unfolded::BuyRoundFixture::LastFreeAgent,
    )
    .unwrap();
    let mut seat = HeadlessSeat::open_game(game, Seat::NewYork, None, UVec2::new(1080, 720));
    assert_empty_slots(&mut seat, &[5, 6], "NY reopens at 1080x720");
    seat.activate_component("round-history");
    let history = seat.observe_settled()["table"]["round_history"].clone();
    for line in [
        "NY signed Frankie Foxx for $4. The Free Agent Deck is empty, so slot 5 stays empty.",
        "SF signed Maury Aparicio for $5. The Free Agent Deck is empty, so slot 6 stays empty.",
    ] {
        assert!(
            history
                .as_array()
                .unwrap()
                .iter()
                .any(|shown| shown == line),
            "{line} in {history}"
        );
    }
}

/// A table for `team` at the staged position with an opposing manager's Press Box strip.
fn world_series_table(dir: &Path, path: &Path, team: Seat, size: UVec2) -> HeadlessSeat {
    let opponent = team.opponent();
    let binding = ManagerBinding {
        club: opponent,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };
    let tag = team.abbreviation().to_ascii_lowercase();
    HeadlessSeat::open_with_manager_sized(
        path,
        team,
        manager::ManagerConfig {
            choice_socket: dir.join(format!("{tag}-choice.sock")),
            talk_socket: dir.join(format!("{tag}-talk.sock")),
            human_talk_socket: dir.join(format!("{tag}-human.sock")),
            companion_path: companion_path(path),
            binding,
        },
        size,
    )
}

/// The drawn rect of each `T` node, with its marker.
fn ticket_parts<T: Component + Clone>(app: &mut App) -> Vec<(T, Rect)> {
    app.world_mut()
        .query::<(&T, &ComputedNode, &UiGlobalTransform)>()
        .iter(app.world())
        .map(|(part, node, at)| {
            (
                part.clone(),
                Rect::from_center_size(at.translation, node.size()),
            )
        })
        .collect()
}

fn assert_rect_near(actual: Rect, expected: Rect, tolerance: f32, context: &str) {
    assert!(
        (actual.min - expected.min).abs().max_element() <= tolerance
            && (actual.max - expected.max).abs().max_element() <= tolerance,
        "{actual:?} != {expected:?} ({context})"
    );
}

fn club_from_wire(value: &Value) -> Seat {
    match value.as_str() {
        Some("san_francisco") => Seat::SanFrancisco,
        Some("new_york") => Seat::NewYork,
        other => panic!("club {other:?}"),
    }
}

fn assert_font(font: FontSize, expected: f32, what: &str, context: &str) {
    assert!(
        matches!(font, FontSize::Px(size) if (size - expected).abs() < 0.05),
        "{what} {font:?}, expected {expected} px ({context})"
    );
}

/// A colour as sRGB bytes.
fn rgb(color: Color) -> [u8; 3] {
    let [r, g, b, _] = color.to_srgba().to_u8_array();
    [r, g, b]
}

/// A fill or outline's sRGB bytes, or None when it is not drawn.
fn visible(color: Color) -> Option<[u8; 3]> {
    (color.alpha() > 0.).then(|| rgb(color))
}

/// The ticket at the after-Game-7 position: one column per game of the eleven, at the
/// review's placement (1.2 times the 536 x 100 design at 1080 x 720, scaled with the
/// Press Box UI scale and centred at 3756 x 2074).
fn assert_series_ticket(seat: &mut HeadlessSeat, context: &str) {
    use crate::tabletop::ticket;

    let view = seat.observe_settled();
    let stage = rect_from_json(&view["table"]["press_box"]["stage_rect"]);
    let window = Vec2::new(
        rect_from_json(&view["table"]["press_box"]["dock_rect"])
            .max
            .x,
        rect_from_json(&view["table"]["press_box"]["dock_rect"])
            .max
            .y,
    );
    let ui = (window.x / 1080.).min(window.y / 720.).max(1.);
    let app = &mut seat.app;

    let tickets = ticket_parts::<ticket::Ticket>(app);
    assert_eq!(tickets.len(), 1, "{context}");
    let at = tickets[0].1;
    let size = Vec2::new(536., 100.) * 1.2 * ui;
    // Centred on the stage, 14 px (scaled) above the Press Box strip.
    let expected = Rect::from_corners(
        Vec2::new(
            (stage.width() - size.x) / 2.,
            stage.max.y - 14. * ui - size.y,
        ),
        Vec2::new((stage.width() + size.x) / 2., stage.max.y - 14. * ui),
    );
    assert_rect_near(at, expected, 1., context);
    if window == Vec2::new(1080., 720.) {
        assert_rect_near(
            at,
            Rect::new(218.4, 548., 218.4 + 643.2, 668.),
            1.,
            "review placement at 1080 x 720",
        );
    }

    let mut numbers = ticket_parts::<ticket::GameNumber>(app);
    numbers.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
    let games: Vec<u8> = numbers.iter().map(|(number, _)| number.0).collect();
    assert_eq!(games, (1..=11).collect::<Vec<_>>(), "{context}");
    for (_, rect) in &numbers {
        assert!(at.contains(rect.center()), "{rect:?} in {at:?} ({context})");
    }

    // Each column's Home club on a club-coloured band. Played games and the next game
    // read from the series; later games alternate Home from the next game's.
    let observation = &view["observation"];
    let results = observation["results"].as_array().unwrap();
    let next = &observation["next_game"];
    let next_game = next["game"].as_u64().unwrap() as u8;
    let next_home = club_from_wire(&next["home"]);
    assert_eq!((results.len(), next_game), (7, 8), "{context}");
    let home_of = |game: u8| -> Seat {
        if game < next_game {
            club_from_wire(&results[usize::from(game - 1)]["home"])
        } else if (game - next_game).is_multiple_of(2) {
            next_home
        } else {
            next_home.opponent()
        }
    };
    // The rules: each game's Home club is the previous game's Visitor.
    for game in 2..=11 {
        assert_eq!(
            home_of(game),
            home_of(game - 1).opponent(),
            "game {game} Home"
        );
    }
    // The selected design's colours (art/manager-review/world-series/ticket.png).
    let cream = [247, 232, 204];
    let amber = [154, 91, 18];
    let muted = [156, 138, 112];
    let ink = [36, 26, 18];
    let band = |seat: Seat| match seat {
        Seat::SanFrancisco => [71, 45, 33],
        Seat::NewYork => [31, 67, 81],
    };
    let shade = |seat: Seat| match seat {
        Seat::SanFrancisco => [230, 186, 123],
        Seat::NewYork => [161, 187, 184],
    };
    let ui_px = |size: f32| size * ui;

    let mut bands = app
        .world_mut()
        .query::<(&ticket::Band, &BackgroundColor, &BorderColor, &Children)>();
    let mut words = app.world_mut().query::<(&Text, &TextColor, &TextFont)>();
    let bands: Vec<_> = bands
        .iter(app.world())
        .map(|(band, fill, outline, children)| {
            let (text, color, font) = words.get(app.world(), children[0]).unwrap();
            (
                band.0,
                fill.0,
                outline.left,
                text.0.clone(),
                color.0,
                font.font_size,
            )
        })
        .collect();
    assert_eq!(bands.len(), 11, "{context}");
    for (game, fill, outline, text, color, font) in bands {
        let home = home_of(game);
        assert_eq!(
            text,
            format!("at {}", home.abbreviation()),
            "game {game} ({context})"
        );
        assert_font(font, ui_px(11.), "Home label", context);
        let expected = if game < next_game {
            (Some(band(home)), None, cream)
        } else if game == next_game {
            (None, Some(amber), amber)
        } else {
            (None, None, muted)
        };
        assert_eq!(
            (visible(fill), visible(outline), rgb(color)),
            expected,
            "game {game} band ({context})"
        );
    }

    // Each club's row of runs: each game's recorded final, the winner's shaded in its
    // colour; a hyphen for unplayed games.
    let mut cells = app
        .world_mut()
        .query::<(&ticket::Runs, &BackgroundColor, &Children)>();
    let cells: Vec<_> = cells
        .iter(app.world())
        .map(|(runs, fill, children)| {
            let (text, color, font) = words.get(app.world(), children[0]).unwrap();
            (
                runs.game,
                runs.seat,
                fill.0,
                text.0.clone(),
                color.0,
                font.font_size,
            )
        })
        .collect();
    assert_eq!(cells.len(), 22, "{context}");
    let mut won = [0u8; 2];
    for (game, seat, fill, text, color, font) in cells {
        let row = usize::from(seat == Seat::NewYork);
        assert_font(font, ui_px(17.), "runs", context);
        if game < next_game {
            let result = &results[usize::from(game - 1)];
            let winner = club_from_wire(&result["winner"]);
            assert_eq!(
                text,
                result["runs"][row].to_string(),
                "game {game} {seat:?} ({context})"
            );
            assert_eq!(rgb(color), ink, "{context}");
            assert_eq!(
                visible(fill),
                (winner == seat).then(|| shade(seat)),
                "game {game} {seat:?} shading ({context})"
            );
            won[row] += u8::from(winner == seat);
        } else {
            assert_eq!(
                (text.as_str(), rgb(color), visible(fill)),
                ("-", muted, None),
                "game {game} ({context})"
            );
        }
    }

    // The Wins column agrees with the standing and with the games each club won.
    let standing = observation["standing"]["wins"].clone();
    assert_eq!(standing, json!(won), "{context}");
    assert_eq!(won, [3, 4], "NY leads 4-3 after Game 7");
    let mut wins = app.world_mut().query::<(&ticket::Wins, &Text)>();
    let mut shown: Vec<_> = wins
        .iter(app.world())
        .map(|(wins, text)| (wins.0 == Seat::NewYork, text.0.clone()))
        .collect();
    shown.sort();
    assert_eq!(
        shown,
        vec![(false, "3".to_string()), (true, "4".to_string())],
        "{context}"
    );

    // The next game's number is amber; later games' are muted.
    let mut numbers = app.world_mut().query::<(&ticket::GameNumber, &TextColor)>();
    for (number, color) in numbers.iter(app.world()) {
        let expected = match number.0.cmp(&next_game) {
            std::cmp::Ordering::Less => ink,
            std::cmp::Ordering::Equal => amber,
            std::cmp::Ordering::Greater => muted,
        };
        assert_eq!(
            rgb(color.0),
            expected,
            "game {} number ({context})",
            number.0
        );
    }

    // The club panels keep their size and place, clear of the ticket, and the In Play note
    // sits under the title, above them.
    let panels = ticket_parts::<between_games::ClubPanel>(app);
    assert_eq!(panels.len(), 2, "{context}");
    for (panel, rect) in &panels {
        let left = if panel.0 == Seat::SanFrancisco {
            0.02
        } else {
            0.67
        };
        assert_rect_near(
            *rect,
            Rect::new(
                stage.width() * left,
                stage.height() * 0.25,
                stage.width() * (left + 0.31),
                stage.height() * 0.78,
            ),
            1.,
            context,
        );
        assert!(
            rect.max.y < at.min.y,
            "panel {rect:?} above ticket {at:?} ({context})"
        );
    }
    let mut texts = app
        .world_mut()
        .query::<(&Text, &ComputedNode, &UiGlobalTransform)>();
    let mut text_rect = |wanted: &str| {
        texts
            .iter(app.world())
            .find(|(text, _, _)| text.0.starts_with(wanted))
            .map(|(_, node, at)| Rect::from_center_size(at.translation, node.size()))
            .unwrap_or_else(|| panic!("{wanted:?} drawn ({context})"))
    };
    let title = text_rect("Buy Round complete");
    let note = text_rect("The remaining In Play cards");
    assert!(
        note.min.y >= title.max.y && note.max.y < panels[0].1.min.y,
        "note {note:?} under title {title:?} ({context})"
    );
    assert!(at.max.y < stage.max.y, "{context}");
}

#[test]
fn series_ticket_between_games_seven_and_eight_at_both_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("after-game-7.json");
    drop(test_support::between_games_seven_and_eight(&path));

    let mut sf = world_series_table(dir.path(), &path, Seat::SanFrancisco, UVec2::new(1080, 720));
    assert_series_ticket(&mut sf, "SF at 1080 x 720");
    sf.resize(UVec2::new(3756, 2074));
    assert_series_ticket(&mut sf, "SF at 3756 x 2074");
    drop(sf);

    // The other seat reads the same series, with its own opposing manager's record.
    let ny_path = dir.path().join("after-game-7-ny.json");
    fs::copy(&path, &ny_path).unwrap();
    let mut ny = world_series_table(dir.path(), &ny_path, Seat::NewYork, UVec2::new(3756, 2074));
    assert_series_ticket(&mut ny, "NY at 3756 x 2074");
    ny.resize(UVec2::new(1080, 720));
    assert_series_ticket(&mut ny, "NY at 1080 x 720");
}

/// What the rules and the selected design say a finished series shows, for one staged trace.
struct SeriesEnd {
    /// The result page's headline and subline.
    headline: &'static str,
    subline: &'static str,
    /// The deciding game's Scorebook heading and headline.
    final_heading: &'static str,
    desk_headline: &'static str,
    /// Each club's runs and series wins on the Scorebook, SF then NY.
    rows: [[&'static str; 3]; 2],
    /// The final of the game before the deciding one, which no Scorebook shows.
    prior: &'static str,
}

/// New York takes Game 11 at San Francisco 5-2 and the World Series 6 games to 5.
const ELEVEN_GAMES_END: SeriesEnd = SeriesEnd {
    headline: "New York wins the World Series",
    subline: "6 games to 5 | decided in Game 11 at San Francisco, 5-2",
    final_heading: "Game eleven final",
    desk_headline: "New York wins the World Series, 6-5.",
    rows: [
        ["San Francisco", "2 runs", "5 series wins"],
        ["New York", "5 runs", "6 series wins"],
    ],
    prior: "Game 10 final",
};

/// San Francisco takes Game 8 at New York 7-4 and the World Series 6 games to 2.
const EARLY_END_RESULT: SeriesEnd = SeriesEnd {
    headline: "San Francisco wins the World Series",
    subline: "6 games to 2 | decided in Game 8 at New York, 7-4",
    final_heading: "Game eight final",
    desk_headline: "San Francisco wins the World Series, 6-2.",
    rows: [
        ["San Francisco", "7 runs", "6 series wins"],
        ["New York", "4 runs", "2 series wins"],
    ],
    prior: "Game 7 final",
};

/// Every text drawn on the table's board, not the Press Box.
fn board_texts(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let boards: Vec<Entity> = world
        .query_filtered::<Entity, With<Board>>()
        .iter(world)
        .collect();
    let mut texts = world.query::<(Entity, &Text)>();
    let world = app.world();
    texts
        .iter(world)
        .filter(|(entity, _)| {
            let mut node = Some(*entity);
            while let Some(current) = node {
                if boards.contains(&current) {
                    return true;
                }
                node = world.get::<ChildOf>(current).map(ChildOf::parent);
            }
            false
        })
        .map(|(_, text)| text.0.clone())
        .collect()
}

fn component<'a>(reply: &'a Value, name: &str) -> Option<&'a Value> {
    reply["table"]["controls"]
        .as_array()?
        .iter()
        .find(|control| control["component"].as_str() == Some(name))
}

fn assert_no_choices(reply: &Value, context: &str) {
    let choices: Vec<_> = reply["table"]["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|control| !control["choice"].is_null())
        .collect();
    assert!(
        choices.is_empty(),
        "no baseball choice after the series ({context}): {choices:?}"
    );
}

/// The bytes the series wrote: its save and the opposing manager's record.
fn written(path: &Path) -> [Option<Vec<u8>>; 2] {
    [fs::read(path).ok(), fs::read(companion_path(path)).ok()]
}

/// Press `key`, naming the control it is expected to press when it can commit.
fn press_focused(seat: &mut HeadlessSeat, key: &str, focused: &str) -> Value {
    let revision = seat.observe_settled()["revision"].as_u64().unwrap();
    let reply = seat.send(json!({
        "op": "key", "revision": revision, "key": key, "focused": focused,
    }));
    assert_eq!(
        reply["status"].as_str(),
        Some("pressed"),
        "{key} on {focused}: {reply}"
    );
    seat.observe_settled()
}

/// Tab until the focused control reads `label`.
fn tab_to(seat: &mut HeadlessSeat, label: &str, context: &str) {
    for _ in 0..16 {
        if seat.press_key("Tab")["table"]["focus"]["label"].as_str() == Some(label) {
            return;
        }
    }
    panic!("Tab never reached {label:?} ({context})");
}

fn on_result_page(reply: &Value) -> bool {
    component(reply, "back-to-final-play").is_some()
}

/// The deciding game's final desk: the World Series headline, each club's runs and
/// series wins, and Open World Series result in place of Open Buy Round, with no revenue,
/// buy order or earlier final.
fn assert_deciding_desk(seat: &mut HeadlessSeat, end: &SeriesEnd, context: &str) {
    let reply = seat.observe_settled();
    assert!(!on_result_page(&reply), "{context}");
    let open = component(&reply, "open-world-series-result")
        .unwrap_or_else(|| panic!("Open World Series result offered ({context})"));
    assert_eq!(open["label"], "Open World Series result", "{context}");
    assert_eq!(open["on_screen"], true, "{context}");
    assert_no_choices(&reply, context);
    for nav in ["inspect-buy-row", "inspect-on-deck"] {
        assert!(
            component(&reply, nav).is_none(),
            "{nav} after the series ({context})"
        );
    }
    for nav in ["inspect-sf-dugout", "inspect-ny-dugout"] {
        assert!(component(&reply, nav).is_some(), "{nav} ({context})");
    }
    let texts = board_texts(&mut seat.app);
    let shows = |wanted: &str| texts.iter().any(|text| text == wanted);
    for wanted in [end.final_heading, end.desk_headline]
        .into_iter()
        .chain(end.rows.iter().flatten().copied())
    {
        assert!(
            shows(wanted),
            "{wanted:?} on the desk ({context}): {texts:?}"
        );
    }
    for absent in ["In Play revenue", "Open Buy Round", end.prior] {
        assert!(
            !shows(absent),
            "{absent:?} on the deciding desk ({context})"
        );
    }
    for absent in ["chooses who buys first", " wins game ", "$"] {
        assert!(
            !texts.iter().any(|text| text.contains(absent)),
            "{absent:?} on the deciding desk ({context}): {texts:?}"
        );
    }
}

/// The World Series result page: headline, subline, the ticket at 1.85 times its design,
/// each club's tally and the page's actions, with the Press Box strip open.
fn assert_result_page(seat: &mut HeadlessSeat, end: &SeriesEnd, context: &str) {
    use crate::tabletop::{ticket, world_series};

    let reply = seat.observe_settled();
    let observation = &reply["observation"];
    assert_eq!(observation["series_over"], true, "{context}");
    assert_no_choices(&reply, context);
    let stage = rect_from_json(&reply["table"]["press_box"]["stage_rect"]);
    let dock = rect_from_json(&reply["table"]["press_box"]["dock_rect"]);
    let window = dock.max;
    let ui = (window.x / 1080.).min(window.y / 720.).max(1.);
    assert!(
        dock.min.y >= stage.max.y,
        "Press Box strip stays ({context})"
    );

    let viewer = if observation["seat"] == "san_francisco" {
        "SF"
    } else {
        "NY"
    };
    let texts = board_texts(&mut seat.app);
    for wanted in [
        format!("Expert Series | {viewer} manager"),
        end.headline.to_string(),
        end.subline.to_string(),
    ] {
        assert!(texts.contains(&wanted), "{wanted:?} ({context}): {texts:?}");
    }
    // Results only: no signing recap, revenue or Buy Round.
    for absent in ["Signed", "$", "Buy Round", "Start Game"] {
        assert!(
            !texts.iter().any(|text| text.contains(absent)),
            "{absent:?} on the result page ({context})"
        );
    }

    // The ticket: 992 x 185 at (44, 136) at 1080 x 720, scaled and centred beyond.
    let app = &mut seat.app;
    let tickets = ticket_parts::<ticket::Ticket>(app);
    assert_eq!(tickets.len(), 1, "{context}");
    let at = tickets[0].1;
    let size = Vec2::new(536., 100.) * 1.85 * ui;
    let left = (stage.width() - size.x) / 2.;
    assert_rect_near(
        at,
        Rect::new(left, 136. * ui, left + size.x, 136. * ui + size.y),
        1.,
        context,
    );
    if window == Vec2::new(1080., 720.) {
        assert_rect_near(
            at,
            Rect::new(44., 136., 1036., 321.),
            1.,
            "review placement",
        );
    }
    // Each game's recorded final; unplayed games read a hyphen.
    let results = observation["results"].as_array().unwrap();
    let mut cells = app.world_mut().query::<(&ticket::Runs, &Children)>();
    let mut words = app.world_mut().query::<&Text>();
    let cells: Vec<_> = cells
        .iter(app.world())
        .map(|(runs, children)| {
            let text = words.get(app.world(), children[0]).unwrap();
            (runs.game, runs.seat, text.0.clone())
        })
        .collect();
    assert_eq!(cells.len(), 22, "{context}");
    for (game, seat, text) in cells {
        let expected = results
            .get(usize::from(game - 1))
            .map_or("-".to_string(), |result| {
                result["runs"][usize::from(seat == Seat::NewYork)].to_string()
            });
        assert_eq!(text, expected, "game {game} {seat:?} ({context})");
    }

    // Each club's tally: one pip per required win, filled for each game it won; the
    // winner's outlined in gold.
    let mut won = [0u8; 2];
    for result in results {
        won[usize::from(club_from_wire(&result["winner"]) == Seat::NewYork)] += 1;
    }
    assert_eq!(observation["standing"]["wins"], json!(won), "{context}");
    let winner = if won[0] == 6 {
        Seat::SanFrancisco
    } else {
        Seat::NewYork
    };
    assert_eq!(
        won.iter().filter(|wins| **wins == 6).count(),
        1,
        "{context}"
    );
    let mut pips = app.world_mut().query::<&world_series::Pip>();
    let pips: Vec<_> = pips.iter(app.world()).cloned().collect();
    let mut tallies = app.world_mut().query::<(
        &world_series::Tally,
        &BorderColor,
        &ComputedNode,
        &UiGlobalTransform,
    )>();
    let tallies: Vec<_> = tallies
        .iter(app.world())
        .map(|(tally, outline, node, at)| {
            (
                tally.0,
                visible(outline.left),
                Rect::from_center_size(at.translation, node.size()),
            )
        })
        .collect();
    assert_eq!(tallies.len(), 2, "{context}");
    for (seat, outline, rect) in tallies {
        let side = usize::from(seat == Seat::NewYork);
        let mine: Vec<_> = pips.iter().filter(|pip| pip.seat == seat).collect();
        assert_eq!(mine.len(), 6, "one pip per required win ({context})");
        assert_eq!(
            mine.iter().filter(|pip| pip.won).count(),
            usize::from(won[side]),
            "{seat:?} pips ({context})"
        );
        // Gold edges the winner's tally; the loser's edge is its panel.
        let gold = Some([245, 199, 122]);
        assert_eq!(
            outline == gold,
            seat == winner,
            "{seat:?} tally outline {outline:?} ({context})"
        );
        assert!(
            rect.min.y > at.max.y && rect.max.y < stage.max.y,
            "{context}"
        );
    }

    // The page's actions, all on the stage.
    for (name, label) in [
        ("back-to-final-play", "Back to the final play"),
        ("leave-ballpark", "Leave the ballpark"),
        ("inspect-sf-dugout", "Inspect SF Dugout"),
        ("inspect-ny-dugout", "Inspect NY Dugout"),
    ] {
        let control = component(&reply, name).unwrap_or_else(|| panic!("{name} ({context})"));
        assert_eq!(control["label"], label, "{context}");
        assert_eq!(control["on_screen"], true, "{context}");
        let x = control["position"][0].as_f64().unwrap() as f32;
        let y = control["position"][1].as_f64().unwrap() as f32;
        assert!(
            stage.contains(Vec2::new(x, y)),
            "{name} at {x},{y} ({context})"
        );
    }
    assert!(
        component(&reply, "open-world-series-result").is_none(),
        "{context}"
    );
}

/// Every view of the finished series from one seat: the result page it opens on, the
/// round trip to the final play, both Dugouts and keyboard reach. None of it writes.
fn assert_series_views(seat: &mut HeadlessSeat, path: &Path, end: &SeriesEnd, context: &str) {
    let opened = seat.observe_settled();
    let revision = opened["revision"].clone();
    let before = written(path);
    assert_result_page(seat, end, context);

    // Back to the final play shows the deciding desk, which reopens the result.
    seat.activate_component("back-to-final-play");
    assert_deciding_desk(seat, end, context);
    seat.activate_component("open-world-series-result");
    assert_result_page(seat, end, context);

    // Both Dugouts, as the series left them.
    for (name, wire, club, side) in [
        ("inspect-sf-dugout", "san_francisco", "San Francisco", 0),
        ("inspect-ny-dugout", "new_york", "New York", 1),
    ] {
        let reply = seat.activate_component(name);
        let reading = &reply["table"]["dugout_inspection"];
        assert_eq!(reading["seat"], wire, "{context}");
        let dugout = &reply["observation"]["rosters"][side]["dugout"];
        assert_eq!(reading["players"], *dugout, "{context}");
        let count = dugout.as_array().unwrap().len();
        let title = format!("{club} Dugout ({count} face up)");
        assert!(
            board_texts(&mut seat.app).contains(&title),
            "{title} ({context})"
        );
        let closed = seat.activate_component("close-dugout");
        assert!(closed["table"]["dugout_inspection"].is_null(), "{context}");
        assert!(on_result_page(&closed), "{context}");
    }

    // Keyboard: Tab walks the page's actions in order and Enter presses them.
    let mut order = Vec::new();
    for _ in 0..4 {
        let reply = seat.press_key("Tab");
        order.push(
            reply["table"]["focus"]["label"]
                .as_str()
                .unwrap_or("")
                .to_owned(),
        );
    }
    assert_eq!(
        order,
        [
            "Back to the final play",
            "Leave the ballpark",
            "Inspect SF Dugout",
            "Inspect NY Dugout"
        ],
        "{context}"
    );
    let reply = press_focused(seat, "Enter", "Inspect NY Dugout");
    assert_eq!(
        reply["table"]["dugout_inspection"]["seat"], "new_york",
        "{context}"
    );
    let reply = seat.press_key("Escape");
    assert!(reply["table"]["dugout_inspection"].is_null(), "{context}");
    tab_to(seat, "Inspect SF Dugout", context);
    let reply = press_focused(seat, "Enter", "Inspect SF Dugout");
    assert_eq!(
        reply["table"]["dugout_inspection"]["seat"], "san_francisco",
        "{context}"
    );
    tab_to(seat, "Close Dugout", context);
    let reply = press_focused(seat, "Enter", "Close Dugout");
    assert!(on_result_page(&reply), "{context}");
    tab_to(seat, "Back to the final play", context);
    press_focused(seat, "Enter", "Back to the final play");
    assert_deciding_desk(seat, end, context);
    tab_to(seat, "Open World Series result", context);
    press_focused(seat, "Enter", "Open World Series result");
    assert_result_page(seat, end, context);

    // Views for this seat only: nothing saved, nothing sent.
    assert_eq!(seat.observe_settled()["revision"], revision, "{context}");
    assert_eq!(written(path), before, "{context}");
}

/// Leaving the ballpark closes the table as closing its window does, writing nothing.
fn assert_leaves(seat: &mut HeadlessSeat, path: &Path, keyboard: bool, context: &str) {
    let before = written(path);
    let revision = seat.observe_settled()["revision"].as_u64().unwrap();
    let request = if keyboard {
        tab_to(seat, "Leave the ballpark", context);
        json!({"op": "key", "revision": revision, "key": "Enter", "focused": "Leave the ballpark"})
    } else {
        json!({"op": "activate", "revision": revision, "component": "leave-ballpark"})
    };
    let exited = match seat.seat.respond(&mut seat.app, &request.to_string()) {
        Err(exited) => exited,
        Ok(_) => seat
            .seat
            .respond(&mut seat.app, r#"{"op":"observe"}"#)
            .expect_err("the table closes after Leave the ballpark"),
    };
    assert_eq!(*exited.exit(), AppExit::Success, "{context}");
    assert_eq!(written(path), before, "{context}");
}

#[test]
fn world_series_result_eleven_games_from_both_seats_at_both_sizes() {
    use test_support::world_series::{ELEVEN_GAMES, Stop, stage};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("eleven-games.json");
    drop(stage(&path, ELEVEN_GAMES, Stop::End));
    let ny_path = dir.path().join("eleven-games-ny.json");
    fs::copy(&path, &ny_path).unwrap();

    // A finished series reopens on its result page.
    let mut sf = world_series_table(dir.path(), &path, Seat::SanFrancisco, UVec2::new(1080, 720));
    assert_series_views(&mut sf, &path, &ELEVEN_GAMES_END, "SF at 1080 x 720");
    sf.resize(UVec2::new(3756, 2074));
    assert_series_views(&mut sf, &path, &ELEVEN_GAMES_END, "SF at 3756 x 2074");
    let sf_page = board_texts(&mut sf.app);
    assert_leaves(&mut sf, &path, false, "SF");

    let mut ny = world_series_table(dir.path(), &ny_path, Seat::NewYork, UVec2::new(3756, 2074));
    assert_series_views(&mut ny, &ny_path, &ELEVEN_GAMES_END, "NY at 3756 x 2074");
    // Both seats read the same page apart from the viewer label.
    let mut ny_page = board_texts(&mut ny.app);
    let mut sf_page = sf_page;
    for (page, viewer) in [(&mut sf_page, "SF"), (&mut ny_page, "NY")] {
        let label = format!("Expert Series | {viewer} manager");
        assert_eq!(page.iter().filter(|text| **text == label).count(), 1);
        page.retain(|text| *text != label);
        page.sort();
    }
    assert_eq!(sf_page, ny_page);
    ny.resize(UVec2::new(1080, 720));
    assert_series_views(&mut ny, &ny_path, &ELEVEN_GAMES_END, "NY at 1080 x 720");
    assert_leaves(&mut ny, &ny_path, true, "NY");
}

/// A table for `team` on `game`, with an opposing manager whose record sits beside `path`
/// and whose sockets are named by `tag` in `dir`.
fn table_on(
    dir: &Path,
    path: &Path,
    tag: &str,
    game: Game,
    team: Seat,
    size: UVec2,
) -> HeadlessSeat {
    HeadlessSeat::open_game(
        game,
        team,
        Some(manager::ManagerConfig {
            choice_socket: dir.join(format!("{tag}-choice.sock")),
            talk_socket: dir.join(format!("{tag}-talk.sock")),
            human_talk_socket: dir.join(format!("{tag}-human.sock")),
            companion_path: companion_path(path),
            binding: ManagerBinding {
                club: team.opponent(),
                name: "Casey Stengel".into(),
                provider: "codex".into(),
            },
        }),
        size,
    )
}

#[test]
fn world_series_ends_on_the_deciding_desk_then_reopens_on_the_result() {
    use test_support::world_series::{EARLY_END, Stop, next_choice, play_direct, stage};

    let dir = tempfile::tempdir().unwrap();
    let staged = dir.path().join("game-eight.json");
    drop(stage(&staged, EARLY_END, Stop::Started { game: 8 }));
    // How many choices Game 8 takes, from a copy played straight to the end.
    let probe = dir.path().join("probe.json");
    fs::copy(&staged, &probe).unwrap();
    let choices = play_direct(
        &mut Game::open_game_one(&probe, None).unwrap(),
        EARLY_END.script,
        Stop::End,
    )
    .len();

    for (team, size) in [
        (Seat::NewYork, UVec2::new(1080, 720)),
        (Seat::SanFrancisco, UVec2::new(3756, 2074)),
    ] {
        let context = format!("{team:?} at {size}");
        let tag = team.abbreviation().to_ascii_lowercase();
        let path = dir.path().join(format!("live-{tag}.json"));
        fs::copy(&staged, &path).unwrap();
        let mut game = Game::open_game_one(&path, None).unwrap();
        for _ in 1..choices {
            let (chooser, option) = next_choice(&game, EARLY_END.script).unwrap();
            game.submit(game.observe(chooser).submission(option.action))
                .unwrap();
        }
        assert!(!game.observe(team).series_over, "{context}");
        let mut seat = table_on(dir.path(), &path, &tag, game, team, size);
        seat.observe_settled();

        // The deciding choice ends the series while the table is open: the play settles
        // on the deciding game's final desk, not on the result.
        {
            let mut session = seat.app.world_mut().resource_mut::<Session>();
            let (chooser, option) = next_choice(&session.game, EARLY_END.script).unwrap();
            let submission = session.game.observe(chooser).submission(option.action);
            session.game.submit(submission).unwrap();
        }
        seat.app.update();
        assert_deciding_desk(&mut seat, &EARLY_END_RESULT, &context);
        assert!(!on_result_page(&seat.observe_settled()), "{context}");
        seat.activate_component("open-world-series-result");
        assert_result_page(&mut seat, &EARLY_END_RESULT, &context);
        drop(seat);

        // Reopening the finished series lands on its result.
        let sockets = dir.path().join(format!("reopened-{tag}"));
        fs::create_dir(&sockets).unwrap();
        let mut reopened = world_series_table(&sockets, &path, team, size);
        assert_series_views(&mut reopened, &path, &EARLY_END_RESULT, &context);
        assert_leaves(&mut reopened, &path, team == Seat::NewYork, &context);
    }
}

#[test]
fn world_series_recovery_lands_on_the_result_from_both_seats() {
    use baseball_highlights_unfolded::{Refusal, manager::CompanionStore};
    use test_support::world_series::{ELEVEN_GAMES, Stop, stage};

    let dir = tempfile::tempdir().unwrap();
    let finished = dir.path().join("finished.json");
    let series = stage(&finished, ELEVEN_GAMES, Stop::End)
        .observe(Seat::SanFrancisco)
        .series;
    // The opposing manager's record beside the finished save.
    drop(
        CompanionStore::open(
            companion_path(&finished),
            &series,
            ManagerBinding {
                club: Seat::NewYork,
                name: "Casey Stengel".into(),
                provider: "codex".into(),
            },
        )
        .unwrap(),
    );
    // A copy whose active file is damaged: only its previous record is left to recover.
    let damaged = dir.path().join("damaged.json");
    fs::copy(&finished, &damaged).unwrap();
    fs::copy(
        unfolded_record_replacement::previous_path(&finished),
        unfolded_record_replacement::previous_path(&damaged),
    )
    .unwrap();
    fs::write(&damaged, b"not a save").unwrap();

    for (team, size, original) in [
        (Seat::SanFrancisco, UVec2::new(1080, 720), &finished),
        (Seat::NewYork, UVec2::new(3756, 2074), &finished),
        (Seat::NewYork, UVec2::new(1080, 720), &damaged),
    ] {
        let context = format!("{team:?} at {size} from {}", original.display());
        let tag = format!("{}-{}", team.abbreviation().to_ascii_lowercase(), size.x);
        let path = dir.path().join(format!("recovered-{tag}.json"));
        // The desktop's own --recover-from path, with the SF manager's Press Box record.
        let game = crate::recover_game_with_companion(
            crate::Launch::GameOne,
            None,
            original,
            &path,
            team,
            original == &finished && team == Seat::SanFrancisco,
        )
        .unwrap();
        let mut seat = table_on(dir.path(), &path, &tag, game, team, size);
        assert!(on_result_page(&seat.observe_settled()), "{context}");
        assert_result_page(&mut seat, &ELEVEN_GAMES_END, &context);
        seat.activate_component("back-to-final-play");
        assert_deciding_desk(&mut seat, &ELEVEN_GAMES_END, &context);

        // Nothing is pending: every baseball submission is refused as series-over.
        let bytes = written(&path);
        {
            let mut session = seat.app.world_mut().resource_mut::<Session>();
            let view = session.game.observe(team);
            for action in [Action::StartGame, Action::OpenBuyRound, Action::KeepSix] {
                let refusal = session.game.submit(view.submission(action)).unwrap_err();
                assert!(
                    matches!(
                        refusal,
                        Refusal::SeriesOver {
                            winner: Seat::NewYork,
                            wins: [5, 6]
                        }
                    ),
                    "{refusal:?} ({context})"
                );
            }
        }
        assert_eq!(written(&path), bytes, "{context}");
    }
}

#[test]
fn ordinary_final_scorebook_keeps_its_buy_round() {
    use test_support::world_series::{ELEVEN_GAMES, Stop, next_choice, stage};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("game-ten-final.json");
    let mut game = stage(&path, ELEVEN_GAMES, Stop::Final { game: 10 });
    // San Francisco won Game 10 8-3; its On Deck placement comes before the Buy Round.
    while game.observe(Seat::SanFrancisco).decision != Some(Decision::OpenBuyRound) {
        let (seat, option) = next_choice(&game, ELEVEN_GAMES.script).unwrap();
        game.submit(game.observe(seat).submission(option.action))
            .unwrap();
    }
    drop(game);
    for size in [UVec2::new(1080, 720), UVec2::new(3756, 2074)] {
        let mut sf = world_series_table(dir.path(), &path, Seat::SanFrancisco, size);
        let reply = sf.observe_settled();
        assert!(has_choice(&reply, "open-buy-round"), "{size}");
        assert!(component(&reply, "open-world-series-result").is_none());
        assert!(!on_result_page(&reply));
        for nav in [
            "inspect-buy-row",
            "inspect-on-deck",
            "inspect-sf-dugout",
            "inspect-ny-dugout",
        ] {
            assert!(component(&reply, nav).is_some(), "{nav}");
        }
        let texts = board_texts(&mut sf.app);
        for wanted in [
            "Game ten final",
            "San Francisco wins game ten.",
            "In Play revenue",
            "Open Buy Round",
            "8 runs",
            "5 series wins",
        ] {
            assert!(
                texts.iter().any(|text| text == wanted),
                "{wanted:?}: {texts:?}"
            );
        }
        assert!(
            texts
                .iter()
                .any(|text| text.contains("chooses who buys first"))
        );
        assert!(!texts.iter().any(|text| text.contains("World Series")));
        assert!(!texts.iter().any(|text| text == "Game 9 final"));
        for numeral in ["Game 10 final", "San Francisco wins game 10."] {
            assert!(!texts.iter().any(|text| text == numeral), "{numeral:?}");
        }
        drop(sf);
    }
}

/// The drawn Scorebook elements, then those that overlap one another or that a panel
/// painted later covers. The Scorebook is everything on the board from the left edge of
/// its `heading` rightward. A control, such as a card face or a button, is one element
/// with all it draws.
fn scorebook_collisions(app: &mut App, heading: &str) -> (Vec<String>, Vec<String>) {
    use bevy::ui::ComputedStackIndex;

    struct Drawn {
        entity: Entity,
        rect: Rect,
        stack: u32,
        name: String,
        element: bool,
        fill: bool,
    }

    let world = app.world_mut();
    let boards: Vec<Entity> = world
        .query_filtered::<Entity, With<Board>>()
        .iter(world)
        .collect();
    let mut query = world.query::<(
        Entity,
        &ComputedNode,
        &UiGlobalTransform,
        &ComputedStackIndex,
        Option<&Text>,
        Option<&Control>,
        Option<&BackgroundColor>,
    )>();
    let world = app.world();
    let ancestors = |entity: Entity| {
        let mut chain = Vec::new();
        let mut node = world.get::<ChildOf>(entity).map(ChildOf::parent);
        while let Some(current) = node {
            chain.push(current);
            node = world.get::<ChildOf>(current).map(ChildOf::parent);
        }
        chain
    };
    let controls: Vec<Entity> = query
        .iter(world)
        .filter(|(.., control, _)| control.is_some())
        .map(|(entity, ..)| entity)
        .collect();
    let drawn: Vec<Drawn> = query
        .iter(world)
        .filter_map(|(entity, node, at, stack, text, control, fill)| {
            let above = ancestors(entity);
            if node.is_empty()
                || !above.iter().any(|node| boards.contains(node))
                || above.iter().any(|node| controls.contains(node))
            {
                return None;
            }
            let name = match (text, control) {
                (_, Some(control)) => format!("control {:?}", control.label()),
                (Some(text), None) => format!("text {:?}", text.0),
                (None, None) => format!("panel {entity:?}"),
            };
            Some(Drawn {
                entity,
                rect: Rect::from_center_size(at.translation, node.size()),
                stack: stack.0,
                name,
                element: text.is_some() || control.is_some(),
                fill: fill.is_some_and(|fill| fill.0.alpha() > 0.),
            })
        })
        .collect();
    let left = drawn
        .iter()
        .find(|node| node.name == format!("text {heading:?}"))
        .unwrap_or_else(|| panic!("{heading:?} heads the Scorebook"))
        .rect
        .min
        .x;
    let scorebook: Vec<&Drawn> = drawn
        .iter()
        .filter(|node| node.rect.min.x >= left - 0.5)
        .collect();
    let overlap = |a: Rect, b: Rect| {
        let shared = a.intersect(b);
        shared.width() > 0.5 && shared.height() > 0.5
    };
    let mut collisions = Vec::new();
    for (index, a) in scorebook.iter().enumerate() {
        if !a.element {
            continue;
        }
        let around = ancestors(a.entity);
        for b in &scorebook[index + 1..] {
            if b.element
                && overlap(a.rect, b.rect)
                && !ancestors(b.entity).contains(&a.entity)
                && !around.contains(&b.entity)
            {
                collisions.push(format!("{} overlaps {}", a.name, b.name));
            }
        }
        for b in &scorebook {
            if b.fill
                && b.stack > a.stack
                && overlap(a.rect, b.rect)
                && !ancestors(b.entity).contains(&a.entity)
            {
                collisions.push(format!("{} hides {}", b.name, a.name));
            }
        }
    }
    let elements = scorebook
        .iter()
        .filter(|node| node.element)
        .map(|node| node.name.clone())
        .collect();
    (elements, collisions)
}

/// An ordinary final from Game 2 on also carries the series so far. Its Scorebook keeps
/// every element clear of every other, from both seats at both sizes, while the winner
/// places its unused On Deck card and once it may open the Buy Round.
#[test]
fn ordinary_final_scorebook_elements_stay_clear() {
    use test_support::world_series::{ELEVEN_GAMES, Stop, next_choice, stage};

    let dir = tempfile::tempdir().unwrap();
    let placing = dir.path().join("placing");
    let buying = dir.path().join("buying");
    fs::create_dir(&placing).unwrap();
    fs::create_dir(&buying).unwrap();
    let save = |dir: &Path, seat: Seat| dir.join(format!("{}.json", seat.abbreviation()));
    let game = stage(
        &save(&placing, Seat::SanFrancisco),
        ELEVEN_GAMES,
        Stop::Final { game: 10 },
    );
    // San Francisco won Game 10; it places its unused On Deck card before the Buy Round.
    assert!(matches!(
        game.observe(Seat::SanFrancisco).decision,
        Some(Decision::PlaceOnDeck { .. })
    ));
    drop(game);
    fs::copy(
        save(&placing, Seat::SanFrancisco),
        save(&buying, Seat::SanFrancisco),
    )
    .unwrap();
    let mut game = Game::open_game_one(save(&buying, Seat::SanFrancisco), None).unwrap();
    while game.observe(Seat::SanFrancisco).decision != Some(Decision::OpenBuyRound) {
        let (seat, option) = next_choice(&game, ELEVEN_GAMES.script).unwrap();
        game.submit(game.observe(seat).submission(option.action))
            .unwrap();
    }
    drop(game);
    for phase in [&placing, &buying] {
        fs::copy(save(phase, Seat::SanFrancisco), save(phase, Seat::NewYork)).unwrap();
    }

    let actions = [
        (
            "placing On Deck",
            &placing,
            Seat::SanFrancisco,
            "control \"Send to Dugout\"",
        ),
        (
            "placing On Deck",
            &placing,
            Seat::NewYork,
            "text \"Waiting for San Francisco to place On Deck\"",
        ),
        (
            "Buy Round",
            &buying,
            Seat::SanFrancisco,
            "control \"Open Buy Round\"",
        ),
        (
            "Buy Round",
            &buying,
            Seat::NewYork,
            "text \"Waiting for San Francisco to open the Buy Round\"",
        ),
    ];
    for (phase, folder, seat, action) in actions {
        {
            let mut table =
                world_series_table(folder, &save(folder, seat), seat, UVec2::new(1080, 720));
            for size in [UVec2::new(1080, 720), UVec2::new(3756, 2074)] {
                table.resize(size);
                table.observe_settled();
                let context = format!("{phase}, {} at {size}", seat.abbreviation());
                let (elements, collisions) = scorebook_collisions(&mut table.app, "Game ten final");
                for wanted in [action, "text \"San Francisco\"", "text \"5 series wins\""] {
                    assert!(
                        elements.iter().any(|element| element == wanted),
                        "{wanted} in the Scorebook ({context}): {elements:#?}"
                    );
                }
                assert!(collisions.is_empty(), "{context}: {collisions:#?}");
            }
        }
    }
}
