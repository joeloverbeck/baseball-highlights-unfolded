use super::*;
use crate::tabletop::{card_focus, market_transfer, test_support};
use baseball_highlights_unfolded::{Action, Card, CardId, Decision, Game, Seat};
use bevy::{
    a11y::AccessibilityPlugin,
    camera::{ComputedCameraValues, RenderTargetInfo},
    image::TextureAtlasPlugin,
    input::InputPlugin,
    input_focus::InputFocusPlugin,
    picking::DefaultPickingPlugins,
    text::TextPlugin,
    time::TimeUpdateStrategy,
    ui::UiPlugin,
    window::WindowPlugin,
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use unfolded_tabletop::seat::Seat as AgentSeat;

struct HeadlessSeat {
    app: App,
    seat: AgentSeat<AgentTable>,
}

impl HeadlessSeat {
    fn open(path: &Path, team: Seat) -> Self {
        let game = Game::open_game_one(path, None).unwrap();
        let faces = (1..=60)
            .map(|serial| format!("ST-{serial:03}").parse::<CardId>().unwrap())
            .chain((61..=120).map(|serial| format!("FA-{serial:03}").parse::<CardId>().unwrap()));
        let (mut app, window) = test_support::tabletop(game, team, faces);
        let size = UVec2::new(1280, 800);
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
            .init_resource::<market_transfer::Playback>();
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
            Update,
            (
                draw,
                card_focus::interact,
                field::hand::present,
                field::glove::present,
            )
                .chain(),
        );
        app.finish();
        app.cleanup();
        app.update();
        let seat = AgentSeat::new(AgentTable, &mut app, camera, None);
        Self { app, seat }
    }

    fn send(&mut self, request: Value) -> Value {
        self.seat
            .respond(&mut self.app, &request.to_string())
            .expect("headless seat stays open")
    }

    fn observe_settled(&mut self) -> Value {
        let reply = self.send(json!({ "op": "observe" }));
        if reply["settled"].as_bool() == Some(true) {
            return reply;
        }
        let settled = self.send(json!({ "op": "settle", "steps": 6 }));
        assert_eq!(
            settled["settled"].as_bool(),
            Some(true),
            "seat should settle after refresh: {settled}"
        );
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
        let card = game.observe(seat).offers[usize::from(slot - 1)].player.card;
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
                { "game": 1, "winner": "san_francisco", "runs": [4, 3] },
                { "game": 2, "winner": "new_york", "runs": [7, 8] }
            ])
        );
        assert_eq!(
            view["table"]["stadium"]["prompt"].as_str(),
            Some("Game two final")
        );
        assert!(!has_choice(view, "open-buy-round"));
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
}
