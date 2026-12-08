//! Settlement, interruption, refresh, reopen, multi-crossing frame, and next-game
//! verification for the field-edge score ribbon and desktop playback (Spec #291, Ticket #294).
use super::{
    Session, card_focus, controls,
    pins::{self, PinScenes, Pins, RunnerPin},
    play_motion::{
        self, AnimatedPin, AnimatedProp, Playback, Skip, seed_61_deciding_extra_pair_checkpoint,
    },
    press_box::PressBoxUi,
    score_ribbon::{self, HeaderRuns, RibbonRoot, RibbonText},
    shuffle, stage,
    test_support::{assert_supported_ui_glyphs, tabletop},
};
use accesskit::Action as AccessibleAction;
use baseball_highlights_unfolded::{Action, Card, CardId, Decision, Game, PinchHitSource, Seat};
use bevy::{
    a11y::ActionRequest,
    camera::NormalizedRenderTarget,
    picking::{
        backend::HitData,
        events::{Pointer, PointerClick},
        pointer::{Location, PointerButton, PointerId},
    },
    prelude::*,
};
use std::{fs, path::Path, time::Duration};

fn seat_index(seat: Seat) -> usize {
    match seat {
        Seat::SanFrancisco => 0,
        Seat::NewYork => 1,
    }
}

fn held_card(game: &Game, seat: Seat, serial: u8) -> Card {
    game.observe(seat).rosters[seat_index(seat)]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap()
}

fn all_faces() -> impl Iterator<Item = CardId> {
    (1_u8..=120).map(|serial| {
        let prefix = if serial <= 60 { "ST" } else { "FA" };
        format!("{prefix}-{serial:03}").parse().unwrap()
    })
}

fn setup_settlement_app(game: Game, seat: Seat) -> App {
    let playback = Playback::new(&game, seat);
    let shuffle_pb = shuffle::Playback::new(&game, seat);
    let (mut app, _) = tabletop(game, seat, all_faces());
    app.insert_resource(playback)
        .insert_resource(shuffle_pb)
        .insert_resource(Pins::Ready(PinScenes::dummy()))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<PressBoxUi>()
        .add_message::<ActionRequest>()
        .add_systems(
            Update,
            (
                controls::refresh,
                shuffle::advance,
                play_motion::advance,
                controls::draw,
                stage::draw,
                play_motion::draw,
                play_motion::animate,
                play_motion::status,
                score_ribbon::sync,
                card_focus::interact,
                pins::present_ticket,
            )
                .chain(),
        );
    app.update();
    app
}

fn step_app(app: &mut App, secs: f32) {
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs_f32(secs));
    app.update();
}

fn header_scores(app: &mut App) -> [String; 2] {
    let mut out = [String::new(), String::new()];
    for (HeaderRuns(team), text) in app
        .world_mut()
        .query::<(&HeaderRuns, &Text)>()
        .iter(app.world())
    {
        out[seat_index(*team)] = text.0.clone();
    }
    out
}

fn ribbon_snapshot(app: &mut App) -> (Visibility, String, String, String) {
    let vis = *app
        .world_mut()
        .query_filtered::<&Visibility, With<RibbonRoot>>()
        .single(app.world())
        .expect("RibbonRoot must exist on match field");
    let mut sf = String::new();
    let mut tally = String::new();
    let mut ny = String::new();
    for (slot, text) in app
        .world_mut()
        .query::<(&RibbonText, &Text)>()
        .iter(app.world())
    {
        match slot {
            RibbonText::SfRuns => sf = text.0.clone(),
            RibbonText::Tally => tally = text.0.clone(),
            RibbonText::NyRuns => ny = text.0.clone(),
            _ => {}
        }
    }
    (vis, sf, tally, ny)
}

fn all_ui_texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect()
}

fn settled_pins(app: &mut App) -> Vec<(Seat, u8, Card)> {
    let mut out: Vec<_> = app
        .world_mut()
        .query::<&RunnerPin>()
        .iter(app.world())
        .map(|pin| (pin.seat, pin.base, pin.runner.card))
        .collect();
    out.sort_by_key(|(seat, base, _)| (seat_index(*seat), *base));
    out
}

fn trigger_pointer_click(app: &mut App, entity: Entity) {
    let event = PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: NormalizedRenderTarget::None {
                    width: 1280,
                    height: 800,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
        duration: Duration::ZERO,
        count: 1,
    };
    app.world_mut().trigger(event);
}

fn seal_deciding_extra_pair(app: &mut App) {
    for (seat, serial) in [(Seat::SanFrancisco, 15), (Seat::NewYork, 58)] {
        let card = held_card(&app.world().resource::<Session>().game, seat, serial);
        let sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(seat)
            .submission(Action::PlayCard { card });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();
    }
}

/// Advance `app` in small 50ms steps until visible scores reach `target`.
fn step_until_visible_score(app: &mut App, viewer: Seat, target: [u16; 2]) {
    for _ in 0..400 {
        let scores = {
            let pb = app.world().resource::<Playback>();
            let view = app.world().resource::<Session>().game.observe(viewer);
            pb.visible_scores(view.field.as_ref().unwrap())
        };
        if scores == target {
            return;
        }
        step_app(app, 0.05);
    }
    panic!("playback never reached visible score {target:?}");
}

fn settle_uninterrupted(app: &mut App) {
    for _ in 0..400 {
        if !app.world().resource::<Playback>().moving() {
            return;
        }
        step_app(app, 0.05);
    }
    panic!("playback did not settle within 20s");
}

fn assert_settled_deciding_pair_ui(
    app: &mut App,
    viewer: Seat,
    expected_pins: &[(Seat, u8, Card)],
    expect_ribbon_hidden: bool,
) {
    {
        let pb = app.world().resource::<Playback>();
        assert!(!pb.moving(), "seat {:?}: playback must be settled", viewer);
        assert!(
            !pb.holds_outcome(),
            "seat {:?}: outcome hold must be released",
            viewer
        );
        if expect_ribbon_hidden {
            assert!(
                pb.score_cue().is_none(),
                "seat {:?}: score cue must be cleared immediately",
                viewer
            );
        }
    }
    assert_eq!(header_scores(app), ["SF  16", "NY  14"]);
    if expect_ribbon_hidden {
        assert_eq!(ribbon_snapshot(app).0, Visibility::Hidden);
    }
    let texts = all_ui_texts(app);
    assert!(
        texts.iter().any(|t| t == "SF  1     NY  0"),
        "seat {:?}: SERIES WINS must tick to 1-0: {texts:?}",
        viewer
    );
    assert!(
        texts.iter().any(|t| t == "San Francisco wins game one."),
        "seat {:?}: winner wording must appear: {texts:?}",
        viewer
    );
    assert!(
        texts.iter().any(|t| t == "Game one final"),
        "seat {:?}: Game one final prompt must appear: {texts:?}",
        viewer
    );
    assert!(
        texts.iter().any(|t| t == "16 runs") && texts.iter().any(|t| t == "14 runs"),
        "seat {:?}: Scorebook rows must appear: {texts:?}",
        viewer
    );
    match viewer {
        Seat::SanFrancisco => assert!(
            texts.iter().any(|t| t == "Open Buy Round"),
            "SF must see Open Buy Round decision: {texts:?}"
        ),
        Seat::NewYork => assert!(
            texts
                .iter()
                .any(|t| t == "Waiting for San Francisco to open the Buy Round"),
            "NY must see waiting decision: {texts:?}"
        ),
    }
    assert_eq!(settled_pins(app), expected_pins);
    assert_eq!(
        app.world_mut()
            .query::<&AnimatedPin>()
            .iter(app.world())
            .count(),
        0
    );
    assert_eq!(
        app.world_mut()
            .query::<&AnimatedProp>()
            .iter(app.world())
            .count(),
        0
    );
    assert_supported_ui_glyphs(app.world_mut());
}

fn open_checkpoint_copy(dir: &Path, name: &str, bytes: &[u8]) -> (std::path::PathBuf, Game) {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    let game = Game::open_game_one(&path, Some(61)).unwrap();
    (path, game)
}

#[derive(Clone, Copy, Debug)]
enum SkipPath {
    Pointer,
    Space,
    Accessible,
}

#[test]
fn all_three_skip_paths_and_decay_clear_match_uninterrupted_from_both_seats() {
    let dir = tempfile::tempdir().unwrap();
    let base_path = dir.path().join("base-13-13.json");
    let _ = seed_61_deciding_extra_pair_checkpoint(&base_path);
    let checkpoint_bytes = fs::read(&base_path).unwrap();

    for viewer in [Seat::SanFrancisco, Seat::NewYork] {
        // 1. Reference uninterrupted playback to settlement.
        let (ref_path, ref_game) = open_checkpoint_copy(
            dir.path(),
            &format!("uninterrupted-{}.json", viewer.abbreviation()),
            &checkpoint_bytes,
        );
        let mut ref_app = setup_settlement_app(ref_game, viewer);
        seal_deciding_extra_pair(&mut ref_app);
        let committed_save_bytes = fs::read(&ref_path).unwrap();
        assert!(ref_app.world().resource::<Playback>().moving());

        settle_uninterrupted(&mut ref_app);
        let ref_pins = settled_pins(&mut ref_app);
        let ref_obs = ref_app.world().resource::<Session>().game.observe(viewer);
        assert_settled_deciding_pair_ui(&mut ref_app, viewer, &ref_pins, false);
        // Playback must never mutate the save file on disk.
        assert_eq!(fs::read(&ref_path).unwrap(), committed_save_bytes);

        // Post-settlement decay fade: ribbon is visible immediately after settlement;
        // Space is ignored while Press Box composer owns keys, and clears immediately otherwise.
        assert_eq!(ribbon_snapshot(&mut ref_app).0, Visibility::Visible);
        assert!(ref_app.world().resource::<Playback>().score_cue().is_some());

        ref_app
            .world_mut()
            .resource_mut::<PressBoxUi>()
            .composer_focused = true;
        ref_app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        step_app(&mut ref_app, 0.016);
        ref_app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::Space);
        assert_eq!(
            ribbon_snapshot(&mut ref_app).0,
            Visibility::Visible,
            "Space must not clear ribbon while Press Box composer has keyboard focus"
        );

        ref_app
            .world_mut()
            .resource_mut::<PressBoxUi>()
            .composer_focused = false;
        ref_app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        step_app(&mut ref_app, 0.016);
        ref_app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::Space);
        assert!(
            ref_app.world().resource::<Playback>().score_cue().is_none(),
            "Space during post-settlement decay must clear cue immediately"
        );
        assert_eq!(ribbon_snapshot(&mut ref_app).0, Visibility::Hidden);
        assert_eq!(header_scores(&mut ref_app), ["SF  16", "NY  14"]);
        assert_eq!(fs::read(&ref_path).unwrap(), committed_save_bytes);

        // 2. Test every Skip path at two mid-scoring checkpoints:
        //    - after NY's 13-14 crossing (mid-pair, before SF ties)
        //    - after SF's 14-14 tying crossing (while SF's final 2 runs are still in motion)
        for interrupt_score in [[13_u16, 14], [14_u16, 14]] {
            for path_kind in [SkipPath::Pointer, SkipPath::Space, SkipPath::Accessible] {
                let name = format!(
                    "skip-{}-{:?}-{}-{}.json",
                    viewer.abbreviation(),
                    path_kind,
                    interrupt_score[0],
                    interrupt_score[1]
                );
                let (skip_path, skip_game) =
                    open_checkpoint_copy(dir.path(), &name, &checkpoint_bytes);
                let mut app = setup_settlement_app(skip_game, viewer);
                seal_deciding_extra_pair(&mut app);

                step_until_visible_score(&mut app, viewer, interrupt_score);
                assert!(app.world().resource::<Playback>().moving());
                assert!(app.world().resource::<Playback>().holds_outcome());
                assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Visible);
                assert_eq!(
                    header_scores(&mut app),
                    [
                        format!("SF  {}", interrupt_score[0]),
                        format!("NY  {}", interrupt_score[1]),
                    ]
                );

                match path_kind {
                    SkipPath::Pointer => {
                        let skip_entity = app
                            .world_mut()
                            .query_filtered::<Entity, With<Skip>>()
                            .single(app.world())
                            .expect("Skip button must exist during active base running");
                        trigger_pointer_click(&mut app, skip_entity);
                        step_app(&mut app, 0.016);
                    }
                    SkipPath::Space => {
                        app.world_mut()
                            .resource_mut::<ButtonInput<KeyCode>>()
                            .press(KeyCode::Space);
                        step_app(&mut app, 0.016);
                        app.world_mut()
                            .resource_mut::<ButtonInput<KeyCode>>()
                            .release(KeyCode::Space);
                    }
                    SkipPath::Accessible => {
                        let skip_entity = app
                            .world_mut()
                            .query_filtered::<Entity, With<Skip>>()
                            .single(app.world())
                            .expect("Skip button must exist during active base running");
                        app.world_mut()
                            .write_message(ActionRequest(accesskit::ActionRequest {
                                action: AccessibleAction::Click,
                                target_tree: accesskit::TreeId::ROOT,
                                target_node: accesskit::NodeId(skip_entity.to_bits()),
                                data: None,
                            }));
                        step_app(&mut app, 0.016);
                    }
                }

                assert_settled_deciding_pair_ui(&mut app, viewer, &ref_pins, true);
                let skip_obs = app.world().resource::<Session>().game.observe(viewer);
                assert_eq!(
                    skip_obs, ref_obs,
                    "seat {:?} {:?} at {:?}: committed Observation must match uninterrupted play",
                    viewer, path_kind, interrupt_score
                );
                assert_eq!(
                    fs::read(&skip_path).unwrap(),
                    committed_save_bytes,
                    "seat {:?} {:?}: Skip must not alter committed save bytes",
                    viewer,
                    path_kind
                );

                // Extra frames after Skip must keep ribbon hidden and score settled.
                step_app(&mut app, 1.0);
                assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Hidden);
                assert_eq!(header_scores(&mut app), ["SF  16", "NY  14"]);
            }
        }
    }
}

/// Build seed-61 Game 1 up to the first tied extra-inning pair in `FINISH_PAIRS` where
/// both clubs score and remain tied, returning `(save_bytes, next_sf_serial, next_ny_serial,
/// before_scores, after_scores, followup_sf_serial)`.
fn seed_61_tied_scoring_extra_pair_checkpoint(
    dir: &Path,
) -> (Vec<u8>, u8, u8, [u16; 2], [u16; 2], u8) {
    let path = dir.join("tied-extra-builder.json");
    let mut game = Game::open_game_one(&path, Some(61)).unwrap();
    let sf_reserve = held_card(&game, Seat::SanFrancisco, 11);
    game.submit(
        game.observe(Seat::SanFrancisco)
            .submission(Action::SetOnDeck { card: sf_reserve }),
    )
    .unwrap();
    game.submit(game.observe(Seat::NewYork).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(Seat::SanFrancisco, sf), (Seat::NewYork, ny)] {
            let card = held_card(&game, seat, serial);
            game.submit(game.observe(seat).submission(Action::PlayCard { card }))
                .unwrap();
            let view = game.observe(seat);
            let action = match &view.decision {
                Some(Decision::Glove { targets }) => Action::CancelHit {
                    target: targets[0].target,
                },
                Some(Decision::RemoveRunners { .. }) => Action::RemoveRunners { bases: [false; 3] },
                _ => continue,
            };
            game.submit(view.submission(action)).unwrap();
        }
    }
    game.submit(
        game.observe(Seat::SanFrancisco)
            .submission(Action::DeclineVisitorSave),
    )
    .unwrap();
    let extra_play = |game: &mut Game, seat: Seat, serial: u8, pinch: Option<PinchHitSource>| {
        let card = held_card(game, seat, serial);
        let action = match pinch {
            Some(source) => Action::PinchHit { card, source },
            None => Action::PlayCard { card },
        };
        game.submit(game.observe(seat).submission(action)).unwrap();
    };
    extra_play(&mut game, Seat::SanFrancisco, 15, None);
    extra_play(&mut game, Seat::NewYork, 59, Some(PinchHitSource::Lineup));
    game.submit(
        game.observe(Seat::NewYork)
            .submission(Action::RemoveRunners {
                bases: [false, true, false],
            }),
    )
    .unwrap();
    for (sf, ny) in [(9, 57), (13, 51), (8, 55), (14, 49), (1, 58)] {
        extra_play(
            &mut game,
            Seat::SanFrancisco,
            sf,
            (sf == 14).then_some(PinchHitSource::Lineup),
        );
        extra_play(
            &mut game,
            Seat::NewYork,
            ny,
            (ny == 58).then_some(PinchHitSource::Lineup),
        );
    }
    extra_play(
        &mut game,
        Seat::SanFrancisco,
        6,
        Some(PinchHitSource::OnDeck),
    );
    extra_play(&mut game, Seat::NewYork, 59, None);

    let pairs = [
        (12_u8, 58_u8),
        (14, 60),
        (13, 49),
        (9, 57),
        (8, 46),
        (1, 60),
        (15, 58),
    ];
    for idx in 0..(pairs.len() - 1) {
        let (sf, ny) = pairs[idx];
        let before_bytes = fs::read(&path).unwrap();
        let before_field = game.observe(Seat::SanFrancisco).field.unwrap();
        let before_scores = [
            before_field.diamonds[0].score,
            before_field.diamonds[1].score,
        ];
        extra_play(&mut game, Seat::SanFrancisco, sf, None);
        extra_play(&mut game, Seat::NewYork, ny, None);
        let after_obs = game.observe(Seat::SanFrancisco);
        let after_field = after_obs.field.unwrap();
        let after_scores = [after_field.diamonds[0].score, after_field.diamonds[1].score];
        if after_scores[0] > before_scores[0]
            && after_scores[1] > before_scores[1]
            && after_scores[0] == after_scores[1]
            && after_obs.extra_commitments == Some([false, false])
        {
            return (
                before_bytes,
                sf,
                ny,
                before_scores,
                after_scores,
                pairs[idx + 1].0,
            );
        }
    }
    panic!("seed 61 must have at least one tied scoring extra-inning pair between 10-10 and 13-13");
}

#[test]
fn legal_choice_interruption_during_regulation_and_tied_extra_scoring_settles_without_stale_cue() {
    let dir = tempfile::tempdir().unwrap();

    // Part A: Regulation scoring play interrupted mid-motion (both before crossing and while
    // the scoring ribbon is visible) by NY's next legal PlayCard decision.
    for interrupt_after_crossing in [false, true] {
        let path = dir.path().join(format!(
            "reg-interrupt-{}.json",
            if interrupt_after_crossing {
                "after-cross"
            } else {
                "before-cross"
            }
        ));
        let mut game = Game::open_game_one(&path, Some(3)).unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            game.submit(game.observe(seat).submission(Action::KeepSix))
                .unwrap();
        }
        let sf8 = held_card(&game, Seat::SanFrancisco, 8);
        game.submit(
            game.observe(Seat::SanFrancisco)
                .submission(Action::PlayCard { card: sf8 }),
        )
        .unwrap();
        let ny60 = held_card(&game, Seat::NewYork, 60);
        game.submit(
            game.observe(Seat::NewYork)
                .submission(Action::PlayCard { card: ny60 }),
        )
        .unwrap();

        let mut app = setup_settlement_app(game, Seat::NewYork);
        assert_eq!(header_scores(&mut app), ["SF  0", "NY  0"]);

        // SF plays ST-011 (Clutch Double -> SF scores 0-0 -> 1-0, then NY Triple resolves).
        let sf11 = held_card(
            &app.world().resource::<Session>().game,
            Seat::SanFrancisco,
            11,
        );
        let sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(Seat::SanFrancisco)
            .submission(Action::PlayCard { card: sf11 });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();
        assert!(app.world().resource::<Playback>().moving());

        if interrupt_after_crossing {
            // Advance until SF's 1-0 run has crossed while NY's Triple beat is still in motion.
            step_until_visible_score(&mut app, Seat::NewYork, [1, 0]);
            assert!(
                app.world().resource::<Playback>().moving(),
                "NY Triple beat should still be in motion after SF's Clutch Double scores"
            );
            assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Visible);
            assert_eq!(header_scores(&mut app), ["SF  1", "NY  0"]);
        } else {
            // Still before SF's run crosses home plate (0-0 visible, ribbon hidden).
            step_app(&mut app, 0.25);
            assert!(app.world().resource::<Playback>().moving());
            assert_eq!(header_scores(&mut app), ["SF  0", "NY  0"]);
            assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Hidden);
        }

        // Interrupt mid-scoring with NY's legal PlayCard choice (ST-048)!
        let ny48 = held_card(&app.world().resource::<Session>().game, Seat::NewYork, 48);
        let ny_sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(Seat::NewYork)
            .submission(Action::PlayCard { card: ny48 });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(ny_sub)
            .unwrap();
        app.update();

        // Immediately after legal interruption: prior cue must be cleared (no stale SF +1),
        // and SF's prior run (1-0) must be settled once without double-crediting!
        assert!(
            app.world().resource::<Playback>().score_cue().is_none(),
            "Legal-choice interruption must clear prior scoring cue immediately"
        );
        assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Hidden);
        assert_eq!(
            header_scores(&mut app),
            ["SF  1", "NY  0"],
            "Prior run must settle cleanly at 1-0 without double credit"
        );

        // Let any new motion from NY's play settle and compare against exact-replay reopen.
        settle_uninterrupted(&mut app);
        let reopened = Game::open_game_one(&path, Some(3)).unwrap();
        let expected_obs = reopened.observe(Seat::NewYork);
        let expected_field = expected_obs.field.as_ref().unwrap();
        let mut reopen_app = setup_settlement_app(reopened, Seat::NewYork);
        assert_eq!(
            app.world()
                .resource::<Session>()
                .game
                .observe(Seat::NewYork),
            expected_obs
        );
        assert_eq!(
            header_scores(&mut app),
            [
                format!("SF  {}", expected_field.diamonds[0].score),
                format!("NY  {}", expected_field.diamonds[1].score),
            ]
        );
        assert_eq!(settled_pins(&mut app), settled_pins(&mut reopen_app));
    }

    // Part B: Tied extra-inning scoring pair interrupted mid-scoring by SF committing
    // the next legal extra-inning card (compact extra desk with active ribbon!).
    let (tied_bytes, sf_pair, ny_pair, before_scores, after_scores, _next_sf) =
        seed_61_tied_scoring_extra_pair_checkpoint(dir.path());
    let (tied_path, tied_game) =
        open_checkpoint_copy(dir.path(), "tied-extra-interrupt.json", &tied_bytes);
    let mut app = setup_settlement_app(tied_game, Seat::SanFrancisco);
    assert_eq!(
        header_scores(&mut app),
        [
            format!("SF  {}", before_scores[0]),
            format!("NY  {}", before_scores[1]),
        ]
    );

    // Reveal the tied scoring extra-inning pair.
    for (seat, serial) in [(Seat::SanFrancisco, sf_pair), (Seat::NewYork, ny_pair)] {
        let card = held_card(&app.world().resource::<Session>().game, seat, serial);
        let sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(seat)
            .submission(Action::PlayCard { card });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();
    }
    assert!(app.world().resource::<Playback>().moving());

    // Step until at least one run crosses (ribbon visible) while playback is still moving!
    let mut saw_mid_scoring_ribbon = false;
    for _ in 0..300 {
        step_app(&mut app, 0.05);
        let (moving, cue_visible) = {
            let pb = app.world().resource::<Playback>();
            (pb.moving(), pb.score_cue().is_some())
        };
        if moving && cue_visible {
            saw_mid_scoring_ribbon = true;
            break;
        }
        if !moving {
            break;
        }
    }
    assert!(
        saw_mid_scoring_ribbon,
        "Tied extra-inning scoring pair must expose an active ribbon while still in motion"
    );
    assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Visible);

    // Mid-scoring, SF selects and clicks "Commit from hand" through the real tabletop UI!
    let select_entity = app
        .world_mut()
        .query::<(Entity, &controls::Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            matches!(control.input, controls::Input::SelectOpeningCard(_)).then_some(entity)
        })
        .expect("Extra-inning hand card must be selectable during active scoring playback");
    trigger_pointer_click(&mut app, select_entity);
    step_app(&mut app, 0.016);
    // Playback should still be active (selecting a card locally does not commit a rules choice).
    assert!(
        app.world().resource::<Playback>().moving(),
        "Local card selection must not prematurely settle scoring playback"
    );
    let commit_entity = app
        .world_mut()
        .query::<(Entity, &controls::Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            (control.label() == "Commit from hand"
                && matches!(control.input, controls::Input::Submit(_)))
            .then_some(entity)
        })
        .expect("Commit from hand control must be clickable during active scoring playback");
    trigger_pointer_click(&mut app, commit_entity);
    step_app(&mut app, 0.016);

    {
        let pb = app.world().resource::<Playback>();
        assert!(
            !pb.moving(),
            "New extra-inning commitment must settle prior pair"
        );
        assert!(!pb.holds_outcome());
        assert!(
            pb.score_cue().is_none(),
            "New extra-inning commitment must clear prior scoring cue immediately"
        );
    }
    assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Hidden);
    assert_eq!(
        header_scores(&mut app),
        [
            format!("SF  {}", after_scores[0]),
            format!("NY  {}", after_scores[1]),
        ],
        "Settled score must match committed tied score without double credit"
    );
    let obs = app
        .world()
        .resource::<Session>()
        .game
        .observe(Seat::SanFrancisco);
    assert_eq!(obs.extra_commitments, Some([true, false]));

    let reopened = Game::open_game_one(&tied_path, Some(61)).unwrap();
    assert_eq!(obs, reopened.observe(Seat::SanFrancisco));
}

#[test]
fn multi_revision_refresh_jump_lands_directly_on_committed_position_with_no_stale_cue() {
    let dir = tempfile::tempdir().unwrap();
    let base_path = dir.path().join("refresh-base-13-13.json");
    let _ = seed_61_deciding_extra_pair_checkpoint(&base_path);
    let checkpoint_bytes = fs::read(&base_path).unwrap();

    for viewer in [Seat::SanFrancisco, Seat::NewYork] {
        // Build reference uninterrupted observation for comparison.
        let (ref_path, ref_game) = open_checkpoint_copy(
            dir.path(),
            &format!("refresh-ref-{}.json", viewer.abbreviation()),
            &checkpoint_bytes,
        );
        let mut ref_app = setup_settlement_app(ref_game, viewer);
        seal_deciding_extra_pair(&mut ref_app);
        settle_uninterrupted(&mut ref_app);
        let ref_pins = settled_pins(&mut ref_app);
        let ref_obs = ref_app.world().resource::<Session>().game.observe(viewer);
        let ref_bytes = fs::read(&ref_path).unwrap();

        // Start a fresh viewer app at 13-13, then externally advance the save by +2 revisions
        // (SF ST-015 + NY ST-058 -> 16-14 final) without the app observing revision +1.
        let (jump_path, jump_game) = open_checkpoint_copy(
            dir.path(),
            &format!("refresh-jump-{}.json", viewer.abbreviation()),
            &checkpoint_bytes,
        );
        let mut app = setup_settlement_app(jump_game, viewer);
        assert_eq!(header_scores(&mut app), ["SF  13", "NY  13"]);

        {
            let mut external = Game::open_game_one(&jump_path, Some(61)).unwrap();
            for (seat, serial) in [(Seat::SanFrancisco, 15), (Seat::NewYork, 58)] {
                let card = held_card(&external, seat, serial);
                let sub = external.observe(seat).submission(Action::PlayCard { card });
                external.submit(sub).unwrap();
            }
        }

        // Advance past the 250ms controls::refresh polling cadence.
        step_app(&mut app, 0.26);

        assert_settled_deciding_pair_ui(&mut app, viewer, &ref_pins, true);
        assert_eq!(
            app.world().resource::<Session>().game.observe(viewer),
            ref_obs
        );
        assert_eq!(fs::read(&jump_path).unwrap(), ref_bytes);

        // Further frames must never start a delayed replay or re-show the cue.
        step_app(&mut app, 4.0);
        assert!(!app.world().resource::<Playback>().moving());
        assert!(app.world().resource::<Playback>().score_cue().is_none());
        assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Hidden);
        assert_eq!(header_scores(&mut app), ["SF  16", "NY  14"]);
        assert_eq!(fs::read(&jump_path).unwrap(), ref_bytes);
    }

    // Also verify a multi-revision refresh jump that interrupts an actively visible
    // scoring cue (mid-scoring tied extra pair -> +3 revisions straight to 16-14 final).
    let (tied_bytes, sf_pair, ny_pair, _, _, _) =
        seed_61_tied_scoring_extra_pair_checkpoint(dir.path());
    let (active_path, active_game) =
        open_checkpoint_copy(dir.path(), "refresh-from-active-cue.json", &tied_bytes);
    let mut app = setup_settlement_app(active_game, Seat::NewYork);
    for (seat, serial) in [(Seat::SanFrancisco, sf_pair), (Seat::NewYork, ny_pair)] {
        let card = held_card(&app.world().resource::<Session>().game, seat, serial);
        let sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(seat)
            .submission(Action::PlayCard { card });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();
    }
    // Step until ribbon is visible mid-scoring.
    for _ in 0..300 {
        step_app(&mut app, 0.05);
        if app.world().resource::<Playback>().score_cue().is_some() {
            break;
        }
    }
    assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Visible);

    // Externally advance the save by +2 revisions (next pair revealed -> >1 revision jump!).
    {
        let mut external = Game::open_game_one(&active_path, Some(61)).unwrap();
        let sf_next = external.observe(Seat::SanFrancisco).rosters[0]
            .hand
            .as_ref()
            .unwrap()[0];
        let ny_next = external.observe(Seat::NewYork).rosters[1]
            .hand
            .as_ref()
            .unwrap()[0];
        let sf_sub = external
            .observe(Seat::SanFrancisco)
            .submission(Action::PlayCard { card: sf_next });
        external.submit(sf_sub).unwrap();
        let ny_sub = external
            .observe(Seat::NewYork)
            .submission(Action::PlayCard { card: ny_next });
        external.submit(ny_sub).unwrap();
    }
    step_app(&mut app, 0.26);

    let expected = Game::open_game_one(&active_path, Some(61))
        .unwrap()
        .observe(Seat::NewYork);
    let expected_field = expected.field.as_ref().unwrap();
    assert!(!app.world().resource::<Playback>().moving());
    assert!(app.world().resource::<Playback>().score_cue().is_none());
    assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Hidden);
    assert_eq!(
        header_scores(&mut app),
        [
            format!("SF  {}", expected_field.diamonds[0].score),
            format!("NY  {}", expected_field.diamonds[1].score),
        ]
    );
    assert_eq!(
        app.world()
            .resource::<Session>()
            .game
            .observe(Seat::NewYork),
        expected
    );
}

#[test]
fn reopen_during_mid_scoring_and_after_settlement_lands_directly_from_both_seats() {
    let dir = tempfile::tempdir().unwrap();
    let base_path = dir.path().join("reopen-base-13-13.json");
    let _ = seed_61_deciding_extra_pair_checkpoint(&base_path);
    let checkpoint_bytes = fs::read(&base_path).unwrap();

    for viewer in [Seat::SanFrancisco, Seat::NewYork] {
        let (path, game) = open_checkpoint_copy(
            dir.path(),
            &format!("reopen-live-{}.json", viewer.abbreviation()),
            &checkpoint_bytes,
        );
        let mut live_app = setup_settlement_app(game, viewer);
        seal_deciding_extra_pair(&mut live_app);

        // 1. Mid-scoring snapshot (after NY's 13-14 crossing while SF's runs are still in motion).
        step_until_visible_score(&mut live_app, viewer, [13, 14]);
        assert!(live_app.world().resource::<Playback>().moving());
        assert_eq!(ribbon_snapshot(&mut live_app).0, Visibility::Visible);
        let mid_scoring_save_bytes = fs::read(&path).unwrap();

        // 2. Finish uninterrupted playback to establish the canonical settled reference.
        settle_uninterrupted(&mut live_app);
        let ref_pins = settled_pins(&mut live_app);
        let ref_obs = live_app.world().resource::<Session>().game.observe(viewer);
        let post_settle_save_bytes = fs::read(&path).unwrap();
        assert_eq!(
            mid_scoring_save_bytes, post_settle_save_bytes,
            "Playback must never write to the save while animating or settling"
        );

        // Reopen from the mid-scoring save AND from the post-settlement save for BOTH seats.
        for (label, bytes) in [
            ("mid-scoring", &mid_scoring_save_bytes),
            ("post-settlement", &post_settle_save_bytes),
        ] {
            let (reopen_path, reopened) = open_checkpoint_copy(
                dir.path(),
                &format!("reopen-{label}-{}.json", viewer.abbreviation()),
                bytes,
            );
            let mut reopen_app = setup_settlement_app(reopened, viewer);
            assert_settled_deciding_pair_ui(&mut reopen_app, viewer, &ref_pins, true);
            assert_eq!(
                reopen_app
                    .world()
                    .resource::<Session>()
                    .game
                    .observe(viewer),
                ref_obs,
                "seat {:?} {label} reopen must match uninterrupted Observation",
                viewer
            );
            assert_eq!(
                fs::read(&reopen_path).unwrap(),
                post_settle_save_bytes,
                "Reopen must preserve exact committed save bytes"
            );

            // Stepping forward must never replay the cue or alter the settled board.
            step_app(&mut reopen_app, 3.0);
            assert!(!reopen_app.world().resource::<Playback>().moving());
            assert!(
                reopen_app
                    .world()
                    .resource::<Playback>()
                    .score_cue()
                    .is_none()
            );
            assert_eq!(ribbon_snapshot(&mut reopen_app).0, Visibility::Hidden);
            assert_eq!(header_scores(&mut reopen_app), ["SF  16", "NY  14"]);
            assert_eq!(fs::read(&reopen_path).unwrap(), post_settle_save_bytes);
        }
    }
}

#[test]
fn single_rendered_frame_crossing_multiple_arrivals_and_beats_credits_each_run_once_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let base_path = dir.path().join("jump-base-13-13.json");
    let _ = seed_61_deciding_extra_pair_checkpoint(&base_path);
    let checkpoint_bytes = fs::read(&base_path).unwrap();

    for viewer in [Seat::SanFrancisco, Seat::NewYork] {
        // Reference uninterrupted outcome for comparison.
        let (ref_path, ref_game) = open_checkpoint_copy(
            dir.path(),
            &format!("jump-ref-{}.json", viewer.abbreviation()),
            &checkpoint_bytes,
        );
        let mut ref_app = setup_settlement_app(ref_game, viewer);
        seal_deciding_extra_pair(&mut ref_app);
        settle_uninterrupted(&mut ref_app);
        let ref_pins = settled_pins(&mut ref_app);
        let ref_obs = ref_app.world().resource::<Session>().game.observe(viewer);
        let ref_bytes = fs::read(&ref_path).unwrap();

        // Case A: Single large frame crossing Beat 0 (NY 13-14) AND Beat 1 (SF 14-14) across a
        // club change into Beat 2 while still in motion, followed by a single frame crossing BOTH
        // arrivals on SF's final 2-run hit (14-14 -> 16-14) BEFORE beat settlement (when the beat
        // continues past the second runner's arrival) and then settling cleanly.
        let (probe_path, probe_game) = open_checkpoint_copy(
            dir.path(),
            &format!("jump-probe-{}.json", viewer.abbreviation()),
            &checkpoint_bytes,
        );
        let _ = probe_path;
        let mut probe_app = setup_settlement_app(probe_game, viewer);
        seal_deciding_extra_pair(&mut probe_app);
        let mut t = 0.0_f32;
        let mut t_15_14 = None;
        let mut t_16_14 = None;
        let mut t_settle = None;
        for _ in 0..1200 {
            step_app(&mut probe_app, 0.01);
            t += 0.01;
            let (scores, moving) = {
                let pb = probe_app.world().resource::<Playback>();
                let view = probe_app.world().resource::<Session>().game.observe(viewer);
                (pb.visible_scores(view.field.as_ref().unwrap()), pb.moving())
            };
            if t_15_14.is_none() && scores == [15, 14] {
                t_15_14 = Some(t);
            }
            if t_16_14.is_none() && scores == [16, 14] {
                t_16_14 = Some(t);
            }
            if !moving {
                t_settle = Some(t);
                break;
            }
        }
        let t_15_14 = t_15_14.expect("deciding pair must pass through 15-14");
        let t_16_14 = t_16_14.expect("deciding pair must pass through 16-14");
        let t_settle = t_settle.expect("deciding pair must settle");
        assert!(
            t_15_14 < t_16_14 && t_16_14 <= t_settle,
            "Deciding pair must cross 15-14 before 16-14 before/at settlement: t_15_14={t_15_14:.3}, t_16_14={t_16_14:.3}, t_settle={t_settle:.3}"
        );

        let (path_a, game_a) = open_checkpoint_copy(
            dir.path(),
            &format!("jump-split-{}.json", viewer.abbreviation()),
            &checkpoint_bytes,
        );
        let mut app_a = setup_settlement_app(game_a, viewer);
        seal_deciding_extra_pair(&mut app_a);

        // One frame jumps straight across NY's 13-14 and SF's 14-14 across two beats and a club
        // change into Beat 2 (just before 15-14), while playback is still in motion!
        let pre_beat2_cross = t_15_14 - 0.05;
        step_app(&mut app_a, pre_beat2_cross);
        assert!(app_a.world().resource::<Playback>().moving());
        assert!(app_a.world().resource::<Playback>().holds_outcome());
        assert_eq!(header_scores(&mut app_a), ["SF  14", "NY  14"]);
        assert_eq!(
            ribbon_snapshot(&mut app_a),
            (
                Visibility::Visible,
                "14".to_string(),
                "SF +1".to_string(),
                "14".to_string()
            )
        );

        // One single frame jumps straight from 14-14 past BOTH 15-14 AND 16-14 on the same hit!
        let after_16_14 = t_settle + 0.02;
        step_app(&mut app_a, after_16_14 - pre_beat2_cross);
        assert_settled_deciding_pair_ui(&mut app_a, viewer, &ref_pins, false);
        assert_eq!(
            ribbon_snapshot(&mut app_a),
            (
                Visibility::Visible,
                "16".to_string(),
                "SF +2".to_string(),
                "14".to_string()
            )
        );
        // Smooth post-settlement decay clears cleanly without changing totals.
        step_app(&mut app_a, 2.5);
        assert_eq!(ribbon_snapshot(&mut app_a).0, Visibility::Hidden);
        assert_eq!(header_scores(&mut app_a), ["SF  16", "NY  14"]);
        assert_eq!(
            app_a.world().resource::<Session>().game.observe(viewer),
            ref_obs
        );
        assert_eq!(fs::read(&path_a).unwrap(), ref_bytes);

        // Case B: One huge frame (15.0s) from 13-13 straight across ALL 3 beats & ALL 4 arrivals
        // (NY +1, SF +1, SF +1, SF +2) past settlement in a single rendered frame.
        let (path_b, game_b) = open_checkpoint_copy(
            dir.path(),
            &format!("jump-all-{}.json", viewer.abbreviation()),
            &checkpoint_bytes,
        );
        let mut app_b = setup_settlement_app(game_b, viewer);
        seal_deciding_extra_pair(&mut app_b);

        step_app(&mut app_b, 15.0);
        assert_settled_deciding_pair_ui(&mut app_b, viewer, &ref_pins, false);
        assert_eq!(
            ribbon_snapshot(&mut app_b),
            (
                Visibility::Visible,
                "16".to_string(),
                "SF +2".to_string(),
                "14".to_string()
            )
        );
        step_app(&mut app_b, 2.5);
        assert_eq!(ribbon_snapshot(&mut app_b).0, Visibility::Hidden);
        assert_eq!(header_scores(&mut app_b), ["SF  16", "NY  14"]);
        assert_eq!(
            app_b.world().resource::<Session>().game.observe(viewer),
            ref_obs
        );
        assert_eq!(fs::read(&path_b).unwrap(), ref_bytes);
    }

    // Case C: Single frame crossing BOTH arrivals on a 2-run hit BEFORE that beat finishes
    // (Beat 2 of the deciding pair has a late throw / route finish or trailing time, OR we step
    // to right before Beat 2's first arrival and step past both arrivals before beat end!).
    // Verify with exact timing from the deciding pair's 2-run hit when beat stays in motion,
    // plus a 2-run HR (`GloveReview::Maris` cancelling Single so HR scores 2 runs in one beat).
    let maris_path = dir.path().join("maris-2run-jump.json");
    let maris_game = Game::open_glove_review(
        &maris_path,
        baseball_highlights_unfolded::GloveReview::Maris,
    )
    .unwrap();
    let mut maris_app = setup_settlement_app(maris_game, Seat::NewYork);
    {
        let sf = maris_app
            .world()
            .resource::<Session>()
            .game
            .observe(Seat::SanFrancisco);
        let Some(Decision::Glove { targets }) = sf.decision.clone() else {
            panic!("expected Maris Glove decision");
        };
        // Cancel box 1 (Single) so box 2 (2-run HomeRun: 2B runner + Maris) resolves!
        let sub = sf.submission(Action::CancelHit {
            target: targets[0].target,
        });
        maris_app
            .world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        maris_app.update();
    }
    assert!(maris_app.world().resource::<Playback>().moving());
    let before_maris = header_scores(&mut maris_app);
    assert_eq!(before_maris, ["SF  1", "NY  2"]);
    // One single frame jumping past both scoring runners of the 2-run HR!
    step_app(&mut maris_app, 6.0);
    assert_eq!(header_scores(&mut maris_app), ["SF  1", "NY  4"]);
    assert_eq!(
        ribbon_snapshot(&mut maris_app),
        (
            Visibility::Visible,
            "1".to_string(),
            "NY +2".to_string(),
            "4".to_string()
        )
    );
    step_app(&mut maris_app, 2.5);
    assert_eq!(ribbon_snapshot(&mut maris_app).0, Visibility::Hidden);
    assert_eq!(header_scores(&mut maris_app), ["SF  1", "NY  4"]);
}

/// Submit legal choices in Game 2 until a play actually scores a run (returning the committed
/// score right after that scoring play).
fn play_until_game_two_first_scoring_play(app: &mut App, viewer: Seat) -> [u16; 2] {
    for _ in 0..80 {
        let game = &app.world().resource::<Session>().game;
        let actor = game
            .observe(Seat::SanFrancisco)
            .acting_manager
            .or_else(|| {
                [Seat::SanFrancisco, Seat::NewYork]
                    .into_iter()
                    .find(|&s| game.observe(s).decision.is_some())
            })
            .expect("Game 2 must have an acting manager before finishing");
        let view = game.observe(actor);
        let action = match &view.decision {
            Some(Decision::ArrangeOpening { .. }) => Action::KeepSix,
            Some(Decision::PlayCard { hand, .. }) => Action::PlayCard { card: hand[0].card },
            Some(Decision::Glove { targets }) => Action::CancelHit {
                target: targets[0].target,
            },
            Some(Decision::RemoveRunners { .. }) => Action::RemoveRunners { bases: [false; 3] },
            Some(Decision::VisitorSave { .. }) => Action::DeclineVisitorSave,
            other => panic!("unexpected Game 2 decision before first run: {other:?}"),
        };
        let sub = view.submission(action);
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();

        let field = app
            .world()
            .resource::<Session>()
            .game
            .observe(viewer)
            .field
            .expect("Game 2 stays on field");
        let committed = [field.diamonds[0].score, field.diamonds[1].score];
        if committed[0] > 0 || committed[1] > 0 {
            return committed;
        }
        // Settle any non-scoring play quickly before submitting the next card.
        settle_uninterrupted(app);
    }
    panic!("Game 2 did not produce a scoring play within 80 decisions");
}

#[test]
fn next_mini_game_clears_ribbon_resets_runs_keeps_game_one_record_and_animates_game_two_scoring() {
    let dir = tempfile::tempdir().unwrap();
    let base_path = dir.path().join("g2-base-13-13.json");
    let _ = seed_61_deciding_extra_pair_checkpoint(&base_path);
    let checkpoint_bytes = fs::read(&base_path).unwrap();

    for viewer in [Seat::SanFrancisco, Seat::NewYork] {
        let (path, game) = open_checkpoint_copy(
            dir.path(),
            &format!("g1-to-g2-{}.json", viewer.abbreviation()),
            &checkpoint_bytes,
        );
        let mut app = setup_settlement_app(game, viewer);
        seal_deciding_extra_pair(&mut app);
        settle_uninterrupted(&mut app);

        // Confirm Game 1's final SF +2 ribbon is STILL VISIBLE in post-settlement decay fade!
        assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Visible);
        assert!(app.world().resource::<Playback>().score_cue().is_some());

        // Transition Game 1 -> OpenBuyRound while ribbon is decaying: cue must clear immediately!
        // When viewing as SF, click the real "Open Buy Round" Control button; as NY, SF submits.
        if viewer == Seat::SanFrancisco {
            let open_btn = app
                .world_mut()
                .query::<(Entity, &controls::Control)>()
                .iter(app.world())
                .find_map(|(entity, control)| {
                    (control.label() == "Open Buy Round"
                        && matches!(control.input, controls::Input::Submit(_)))
                    .then_some(entity)
                })
                .expect("SF must see clickable Open Buy Round control");
            trigger_pointer_click(&mut app, open_btn);
            step_app(&mut app, 0.016);
        } else {
            let sf = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco);
            let sub = sf.submission(Action::OpenBuyRound);
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .submit(sub)
                .unwrap();
            app.update();
        }
        assert!(
            app.world().resource::<Playback>().score_cue().is_none(),
            "Opening Buy Round must clear Game 1's decaying score cue immediately"
        );

        // Complete Buy Round -> Between Games -> StartGame into Game 2.
        {
            let chooser = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco)
                .order_chooser
                .unwrap();
            let sub = app
                .world()
                .resource::<Session>()
                .game
                .observe(chooser)
                .submission(Action::ChooseOrder {
                    first: Seat::SanFrancisco,
                });
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .submit(sub)
                .unwrap();
        }
        app.update();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let sub = app
                .world()
                .resource::<Session>()
                .game
                .observe(seat)
                .submission(Action::Pass);
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .submit(sub)
                .unwrap();
            app.update();
        }
        {
            let starter = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco)
                .acting_manager
                .unwrap();
            let sub = app
                .world()
                .resource::<Session>()
                .game
                .observe(starter)
                .submission(Action::StartGame);
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .submit(sub)
                .unwrap();
        }
        app.update();

        // Game 2 opening state: RUNS reset to 0-0, ribbon cleared, Game 1 record & SERIES WINS intact!
        let g2_view = app.world().resource::<Session>().game.observe(viewer);
        let g2_field = g2_view.field.as_ref().expect("Game 2 has a live field");
        assert_eq!(g2_view.standing.unwrap().game, 2);
        assert_eq!(g2_view.standing.unwrap().wins, [1, 0]);
        assert_eq!(g2_view.results.len(), 1);
        assert_eq!(g2_view.results[0].runs, [16, 14]);
        assert_eq!(g2_view.results[0].winner, Seat::SanFrancisco);
        assert_eq!(
            app.world().resource::<Playback>().visible_scores(g2_field),
            [0, 0]
        );
        assert!(app.world().resource::<Playback>().score_cue().is_none());
        assert_eq!(header_scores(&mut app), ["SF  0", "NY  0"]);
        let texts = all_ui_texts(&mut app);
        assert!(
            texts
                .iter()
                .any(|t| t == "SF 1   NY 0" || t == "SF  1     NY  0"),
            "Game 2 header must preserve Game 1's SERIES WINS (1-0): {texts:?}"
        );
        assert_supported_ui_glyphs(app.world_mut());

        // Play into Game 2's first scoring play: Game 1's seen_resolutions must NOT suppress it!
        let g2_scored = play_until_game_two_first_scoring_play(&mut app, viewer);
        assert!(
            app.world().resource::<Playback>().moving(),
            "seat {:?}: Game 2's first scoring play must animate (Game 1 seen_resolutions must not leak)",
            viewer
        );
        // Before runner reaches home, header stays 0-0 and ribbon stays hidden.
        assert_eq!(header_scores(&mut app), ["SF  0", "NY  0"]);
        assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Hidden);

        // Step to arrival and settlement: header and ribbon agree on the new Game 2 score!
        step_until_visible_score(&mut app, viewer, g2_scored);
        assert_eq!(
            header_scores(&mut app),
            [
                format!("SF  {}", g2_scored[0]),
                format!("NY  {}", g2_scored[1]),
            ]
        );
        let (vis, r_sf, r_tally, r_ny) = ribbon_snapshot(&mut app);
        assert_eq!(vis, Visibility::Visible);
        assert_eq!(r_sf, g2_scored[0].to_string());
        assert_eq!(r_ny, g2_scored[1].to_string());
        let expected_club = if g2_scored[0] > 0 { "SF" } else { "NY" };
        assert!(
            r_tally.starts_with(expected_club),
            "Game 2 ribbon tally ({r_tally}) must credit {expected_club}"
        );

        // Reopen at Game 2's first scoring play: lands directly on committed Game 2 score with
        // ribbon hidden and Game 1 result intact.
        settle_uninterrupted(&mut app);
        let reopened = Game::open_game_one(&path, Some(61)).unwrap();
        let mut reopen_app = setup_settlement_app(reopened, viewer);
        assert_eq!(
            header_scores(&mut reopen_app),
            [
                format!("SF  {}", g2_scored[0]),
                format!("NY  {}", g2_scored[1]),
            ]
        );
        assert_eq!(ribbon_snapshot(&mut reopen_app).0, Visibility::Hidden);
        assert_eq!(
            reopen_app
                .world()
                .resource::<Session>()
                .game
                .observe(viewer),
            app.world().resource::<Session>().game.observe(viewer)
        );
    }

    // Also verify a multi-revision refresh jump directly from Game 1 (with visible decaying
    // ribbon at 16-14) across Buy Round + StartGame into Game 2 (0-0)!
    let (jump_path, jump_game) =
        open_checkpoint_copy(dir.path(), "g1-to-g2-refresh-jump.json", &checkpoint_bytes);
    let mut app = setup_settlement_app(jump_game, Seat::NewYork);
    seal_deciding_extra_pair(&mut app);
    settle_uninterrupted(&mut app);
    assert_eq!(ribbon_snapshot(&mut app).0, Visibility::Visible);

    {
        let mut external = Game::open_game_one(&jump_path, Some(61)).unwrap();
        let open_sub = external
            .observe(Seat::SanFrancisco)
            .submission(Action::OpenBuyRound);
        external.submit(open_sub).unwrap();
        let chooser = external.observe(Seat::SanFrancisco).order_chooser.unwrap();
        let order_sub = external.observe(chooser).submission(Action::ChooseOrder {
            first: Seat::SanFrancisco,
        });
        external.submit(order_sub).unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let pass_sub = external.observe(seat).submission(Action::Pass);
            external.submit(pass_sub).unwrap();
        }
        let starter = external.observe(Seat::SanFrancisco).acting_manager.unwrap();
        let start_sub = external.observe(starter).submission(Action::StartGame);
        external.submit(start_sub).unwrap();
    }

    step_app(&mut app, 0.26);
    assert!(!app.world().resource::<Playback>().moving());
    assert!(app.world().resource::<Playback>().score_cue().is_none());
    assert_eq!(header_scores(&mut app), ["SF  0", "NY  0"]);
    let g2_view = app
        .world()
        .resource::<Session>()
        .game
        .observe(Seat::NewYork);
    assert_eq!(g2_view.standing.unwrap().game, 2);
    assert_eq!(g2_view.standing.unwrap().wins, [1, 0]);
    assert_eq!(g2_view.results[0].runs, [16, 14]);
}
