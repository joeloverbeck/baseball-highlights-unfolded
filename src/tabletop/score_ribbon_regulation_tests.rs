//! Headless desktop playback tests for Ticket #293:
//! regulation scoring vs. no-run plays, shuffle-deferred playback,
//! inside-the-park home runs with late throws home & glove-pocket holds,
//! live summary anti-spoiler vs. Glove forecasts, and compact/wide/close-camera
//! layout clearance and pointer/keyboard access.
use super::{
    Session,
    card_focus::{self, Interaction, Region},
    controls::{self, Control, Input, Interface},
    field,
    harbor::{Park, ParkScene},
    hit_route::{self, RouteContext},
    pins::{self, PinScenes, Pins},
    play_motion::{self, AnimatedProp, Playback},
    score_ribbon::{self, HeaderRuns, RibbonFrame, RibbonRoot, RibbonText},
    shuffle,
    stage::{self, StageCamera},
    test_support,
};
use baseball_highlights_unfolded::{
    Action, Card, CardId, Decision, Diamond, Game, GloveReview, Hit, HitBox, OnDeckDestination,
    PlayResolution, ResolutionKind, ResponseSource, Runner, RunnerAdvance, RunnerSpeed, Seat,
    Threat,
};
use bevy::{
    a11y::{AccessibilityNode, ActionRequest},
    camera::CameraProjection,
    input::{keyboard::Key, mouse::AccumulatedMouseScroll},
    picking::{hover::HoverMap, prelude::Pickable},
    prelude::*,
    window::PrimaryWindow,
};
use std::{path::Path, time::Duration};
use unfolded_tabletop::camera::Orbit;

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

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

fn submit_play(game: &mut Game, seat: Seat, serial: u8, source: Option<ResponseSource>) {
    let view = game.observe(seat);
    let card = held_card(game, seat, serial);
    let action = match source {
        None => Action::PlayCard { card },
        Some(source) => Action::PinchHit { card, source },
    };
    game.submit(view.submission(action)).unwrap();
}

fn all_card_ids() -> impl Iterator<Item = CardId> {
    (1_u8..=120).map(|serial| {
        let prefix = if serial <= 60 { "ST" } else { "FA" };
        format!("{prefix}-{serial:03}").parse().unwrap()
    })
}

/// Headless desktop app running the combined tabletop schedule:
/// `(controls::refresh, shuffle::advance, play_motion::advance, controls::draw, stage::draw,
///   play_motion::draw, play_motion::animate, play_motion::status, score_ribbon::sync, card_focus::interact)`.
fn setup_desktop_app(game: Game, seat: Seat, size: Vec2) -> App {
    let playback = Playback::new(&game, seat);
    let shuffle_pb = shuffle::Playback::new(&game, seat);
    let (mut app, _) = test_support::tabletop(game, seat, all_card_ids());
    app.insert_resource(playback)
        .insert_resource(shuffle_pb)
        .insert_resource(Pins::Ready(PinScenes::dummy()))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<HoverMap>()
        .insert_resource(stage::field_orbit())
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
                field::hand::present,
                field::glove::present,
                pins::present_ticket,
            )
                .chain(),
        );
    app.world_mut()
        .query_filtered::<&mut Window, With<PrimaryWindow>>()
        .single_mut(app.world_mut())
        .unwrap()
        .resolution
        .set(size.x, size.y);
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

fn ribbon_state(app: &mut App) -> (Visibility, String, String, String, Color, Color) {
    let vis = *app
        .world_mut()
        .query_filtered::<&Visibility, With<RibbonRoot>>()
        .single(app.world())
        .expect("RibbonRoot must exist on field layout");
    let mut sf = String::new();
    let mut ny = String::new();
    let mut tally = String::new();
    let mut sf_color = Color::NONE;
    let mut ny_color = Color::NONE;
    for (slot, text, color) in app
        .world_mut()
        .query::<(&RibbonText, &Text, &TextColor)>()
        .iter(app.world())
    {
        match slot {
            RibbonText::SfRuns => {
                sf = text.0.clone();
                sf_color = color.0;
            }
            RibbonText::NyRuns => {
                ny = text.0.clone();
                ny_color = color.0;
            }
            RibbonText::Tally => tally = text.0.clone(),
            _ => {}
        }
    }
    (vis, sf, tally, ny, sf_color, ny_color)
}

fn all_ui_texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect()
}

fn node_rect(node: &Node) -> Option<Rect> {
    let (Val::Px(left), Val::Px(top), Val::Px(width), Val::Px(height)) =
        (node.left, node.top, node.width, node.height)
    else {
        return None;
    };
    Some(Rect::from_corners(
        Vec2::new(left, top),
        Vec2::new(left + width, top + height),
    ))
}

fn rects_disjoint(a: Rect, b: Rect) -> bool {
    a.max.x <= b.min.x + 0.01
        || b.max.x <= a.min.x + 0.01
        || a.max.y <= b.min.y + 0.01
        || b.max.y <= a.min.y + 0.01
}

/// Play seed-61 Game 1 regulation + 1st deciding extra-inning pair to reach a real
/// `GameOneEnd::Decided` state (SF wins Game 1).
fn finish_seed_61_game_one(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let visitor = game.observe(SF);
    game.submit(visitor.submission(Action::SetOnDeck {
        card: held_card(&game, SF, 11),
    }))
    .unwrap();
    game.submit(game.observe(NY).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            submit_play(&mut game, seat, serial, None);
            let view = game.observe(seat);
            match &view.decision {
                Some(Decision::Glove { targets }) => {
                    game.submit(view.submission(Action::CancelHit {
                        target: targets[0].target,
                    }))
                    .unwrap();
                }
                Some(Decision::RemoveRunners { .. }) => {
                    game.submit(view.submission(Action::RemoveRunners { bases: [false; 3] }))
                        .unwrap();
                }
                _ => {}
            }
        }
    }
    game.submit(game.observe(SF).submission(Action::DeclineVisitorSave))
        .unwrap();
    for (sf, ny) in [(15, 59), (9, 57), (13, 51)] {
        if game.observe(SF).extra_commitments.is_none() {
            break;
        }
        submit_play(&mut game, SF, sf, None);
        submit_play(&mut game, NY, ny, None);
        while let Some(actor) = game.observe(SF).acting_manager {
            let view = game.observe(actor);
            match &view.decision {
                Some(Decision::Glove { targets }) => {
                    game.submit(view.submission(Action::CancelHit {
                        target: targets[0].target,
                    }))
                    .unwrap();
                }
                Some(Decision::RemoveRunners { .. }) => {
                    game.submit(view.submission(Action::RemoveRunners { bases: [false; 3] }))
                        .unwrap();
                }
                _ => break,
            }
        }
    }
    assert!(matches!(
        game.observe(SF).game_one_end,
        Some(baseball_highlights_unfolded::GameOneEnd::Decided { .. })
    ));
    game
}

#[test]
fn inside_the_park_hr_late_throw_and_pocket_hold_show_run_early_but_hold_final_outcome_without_overlap()
 {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inside-park-decided.json");
    let game = finish_seed_61_game_one(&path);
    let view = game.observe(SF);
    let committed_scores = view.field.as_ref().unwrap().diamonds.map(|d| d.score);
    let winner = view.current_result().unwrap().winner;
    let pre_scores = [
        committed_scores[0].saturating_sub(u16::from(winner == SF)),
        committed_scores[1].saturating_sub(u16::from(winner == NY)),
    ];

    // Build a real Inside-the-park HR resolution whose batter scores before a late throw home
    // and receiving catcher glove-pocket hold (`route.end_time = home_catch_t + 0.18`).
    let batter = Runner {
        card: Card {
            identity: "FA-082".parse().unwrap(),
            instance: 1,
        },
        speed: RunnerSpeed::Fast,
    };
    let mut before = [Diamond::default(); 2];
    before[0].score = pre_scores[0];
    before[1].score = pre_scores[1];
    let mut after = before;
    after[seat_index(winner)].score += 1;

    let inside_res = (1_u32..=3000)
        .find_map(|occurrence| {
            let res = PlayResolution {
                occurrence,
                seat: winner,
                kind: ResolutionKind::Hit {
                    threat: Threat {
                        target: HitBox {
                            card: batter.card,
                            number: 1,
                        },
                        hit: Hit::HomeRun,
                        batter,
                    },
                },
                advances: vec![RunnerAdvance {
                    runner: batter,
                    from_base: None,
                    to_base: None,
                }],
                removed: [None; 3],
                runs: 1,
                diamonds: after,
            };
            let route = hit_route::plan_route(RouteContext {
                game_number: 1,
                resolution: &res,
                before_diamonds: &before,
            })?;
            (route.family == "Inside the park").then_some(res)
        })
        .expect("Inside-the-park HR family must exist");

    let beats = play_motion::plan_beats(1, before, &[inside_res]);
    let route = beats[0]
        .route
        .clone()
        .expect("inside-the-park HR has route");
    let batter_finish = beats[0].runners[0].finish_time;
    let home_catch_t = route.legs.last().unwrap().end_time();
    let route_end = route.end_time;
    assert!(
        home_catch_t > batter_finish + 0.15,
        "Late throw home ({home_catch_t:.3}s) must arrive after batter finishes ({batter_finish:.3}s)"
    );
    assert!(
        route_end > home_catch_t + 0.15,
        "Receiving glove pocket hold ({route_end:.3}s) must extend past catch ({home_catch_t:.3}s)"
    );

    let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));
    let prior_events = view.events.len().saturating_sub(1);
    app.world_mut()
        .resource_mut::<Playback>()
        .start_for_test(beats, prior_events);
    step_app(&mut app, 0.01);

    // 1. Before batter crosses home: pre-play score, ribbon hidden, final Scorebook held,
    //    AND recent plays box must NOT overlap the opening::nav buttons (`Buy Row`, `My On Deck`, ...)!
    step_app(&mut app, batter_finish - 0.03);
    assert_eq!(
        header_scores(&mut app),
        [
            format!("SF  {}", pre_scores[0]),
            format!("NY  {}", pre_scores[1])
        ]
    );
    assert_eq!(ribbon_state(&mut app).0, Visibility::Hidden);
    {
        let texts = all_ui_texts(&mut app);
        assert!(texts.iter().any(|t| t == "SF  0     NY  0"));
        assert!(!texts.iter().any(|t| t.contains("wins game one")));
        assert!(!texts.iter().any(|t| t == "Game one final"));
    }
    // Check that the rendered `Last play` / `Recent plays` box clears all `opening::nav` buttons!
    {
        let mut nav_rects = Vec::new();
        for (control, node) in app
            .world_mut()
            .query::<(&Control, &Node)>()
            .iter(app.world())
        {
            if matches!(
                control.input,
                Input::Inspect(
                    controls::Selection::BuyRow
                        | controls::Selection::OnDeck
                        | controls::Selection::Dugout(_)
                )
            ) && let Some(rect) = node_rect(node)
            {
                nav_rects.push((control.label().to_owned(), rect));
            }
        }
        assert!(
            !nav_rects.is_empty(),
            "Decided game-in-progress should render opening::nav inspection buttons"
        );
        // Find the `Last play` / `Recent plays` container node via its heading text child.
        let recent_parent = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| {
                (text.0 == "Last play" || text.0 == "Recent plays").then_some(parent.parent())
            })
            .expect("Held game-ending play renders Last play / Recent plays box");
        let recent_rect = node_rect(app.world().get::<Node>(recent_parent).unwrap())
            .expect("Recent plays box has absolute pixel rect");
        for (label, nav_rect) in &nav_rects {
            assert!(
                rects_disjoint(*nav_rect, recent_rect),
                "Recent plays box ({recent_rect:?}) overlaps nav button '{label}' ({nav_rect:?})"
            );
        }
    }

    // 2. Immediately after batter crosses home, WHILE late throw home is STILL in flight:
    //    run is visible in both ribbon and RUNS header, ribbon clears stadium/relay lane,
    //    ball is visible in flight, and final outcome stays held!
    let mid_throw_t = (batter_finish + home_catch_t) * 0.5;
    step_app(&mut app, mid_throw_t - (batter_finish - 0.02));
    assert_eq!(
        header_scores(&mut app),
        [
            format!("SF  {}", committed_scores[0]),
            format!("NY  {}", committed_scores[1])
        ]
    );
    let (vis, r_sf, r_tally, r_ny, _, _) = ribbon_state(&mut app);
    assert_eq!(vis, Visibility::Visible);
    assert_eq!(r_sf, committed_scores[0].to_string());
    assert_eq!(r_ny, committed_scores[1].to_string());
    assert_eq!(r_tally, format!("{} +1", winner.abbreviation()));
    {
        let cue = app
            .world()
            .resource::<Playback>()
            .score_cue()
            .expect("Score cue must remain visible during late throw");
        assert!((cue.opacity - 1.0).abs() < 1e-4);
        let layout = *app
            .world_mut()
            .query::<&field::Layout>()
            .single(app.world())
            .unwrap();
        let stadium = layout.stadium();
        let ribbon = layout.score_ribbon().unwrap();
        assert!(
            ribbon.min.y >= stadium.max.y + 3.0,
            "Ribbon ({ribbon:?}) must stay completely below stadium ({stadium:?}) leaving relay lane & glove unobstructed"
        );
        let ball_vis = app
            .world_mut()
            .query::<(&AnimatedProp, &Visibility)>()
            .iter(app.world())
            .find_map(|(prop, vis)| (*prop == AnimatedProp::Ball).then_some(*vis));
        assert_eq!(
            ball_vis,
            Some(Visibility::Visible),
            "Late throw ball must be visible in flight"
        );
        assert!(app.world().resource::<Playback>().holds_outcome());
    }
    {
        let texts = all_ui_texts(&mut app);
        assert!(texts.iter().any(|t| t == "SF  0     NY  0"));
        assert!(!texts.iter().any(|t| t.contains("wins game one")));
        assert!(!texts.iter().any(|t| t == "Game one final"));
    }

    // 3. INSIDE receiving catcher's glove-pocket hold `[home_catch_t, route_end)`:
    //    ball is hidden inside the glove pocket, run is ALREADY visible in ribbon & header,
    //    yet final Scorebook, winner wording, and SERIES WINS tick STILL wait!
    let pocket_t = home_catch_t + 0.08;
    step_app(&mut app, pocket_t - mid_throw_t);
    {
        let ball_vis = app
            .world_mut()
            .query::<(&AnimatedProp, &Visibility)>()
            .iter(app.world())
            .find_map(|(prop, vis)| (*prop == AnimatedProp::Ball).then_some(*vis));
        assert_eq!(
            ball_vis,
            Some(Visibility::Hidden),
            "Ball must be occluded inside receiving catcher's glove pocket"
        );
        assert!(
            app.world().resource::<Playback>().moving(),
            "Playback must still be active during glove-pocket hold"
        );
        assert!(
            app.world().resource::<Playback>().holds_outcome(),
            "Final outcome must wait through the receiving glove-pocket hold"
        );
        let cue = app
            .world()
            .resource::<Playback>()
            .score_cue()
            .expect("Score cue must stay at full opacity through glove-pocket hold");
        assert!((cue.opacity - 1.0).abs() < 1e-4);
    }
    assert_eq!(
        header_scores(&mut app),
        [
            format!("SF  {}", committed_scores[0]),
            format!("NY  {}", committed_scores[1])
        ]
    );
    {
        let texts = all_ui_texts(&mut app);
        assert!(
            texts.iter().any(|t| t == "SF  0     NY  0"),
            "SERIES WINS must stay 0-0 during receiving glove-pocket hold"
        );
        assert!(!texts.iter().any(|t| t.contains("wins game one")));
        assert!(!texts.iter().any(|t| t == "Game one final"));
    }

    // 4. After `route_end` finishes: playback settles, and final Scorebook, winner wording,
    //    and SERIES WINS tick appear together!
    step_app(&mut app, route_end - pocket_t + 0.05);
    assert!(!app.world().resource::<Playback>().moving());
    assert!(!app.world().resource::<Playback>().holds_outcome());
    {
        let texts = all_ui_texts(&mut app);
        let expected_wins = if winner == SF {
            "SF  1     NY  0"
        } else {
            "SF  0     NY  1"
        };
        assert!(
            texts.iter().any(|t| t == expected_wins),
            "SERIES WINS must tick after glove-pocket hold settles: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("wins game one.")),
            "Winner wording must appear after glove-pocket hold settles"
        );
        assert!(
            texts.iter().any(|t| t == "Game one final"),
            "Game one final heading must appear after glove-pocket hold settles"
        );
    }
}

#[test]
fn regulation_scorer_updates_ribbon_and_header_together_while_cancelled_threat_and_non_scoring_advance_stay_silent()
 {
    let lit = Color::srgb_u8(0xFF, 0xD4, 0x7C);
    let idle = Color::srgb_u8(0xFD, 0xF0, 0xDC);

    // 1. Regulation multi-run scorer (GloveReview::Maris: cancel Single -> 2-run HR by NY)
    //    verified from BOTH viewing seats: SF stays left, NY right, exact frame sync on each run!
    for viewer in [SF, NY] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("maris-hr.json");
        let game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let pre_scores = game
            .observe(viewer)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score);
        let mut app = setup_desktop_app(game, viewer, Vec2::new(1080., 720.));

        assert_eq!(
            header_scores(&mut app),
            [
                format!("SF  {}", pre_scores[0]),
                format!("NY  {}", pre_scores[1])
            ]
        );
        assert_eq!(ribbon_state(&mut app).0, Visibility::Hidden);

        // Cancel Maris's Single so his HomeRun survives and scores 2B runner + Maris.
        let single_target = app
            .world()
            .resource::<Session>()
            .game
            .observe(SF)
            .field
            .as_ref()
            .unwrap()
            .threatened
            .iter()
            .find(|t| t.hit == Hit::Single)
            .unwrap()
            .target;
        let sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(SF)
            .submission(Action::CancelHit {
                target: single_target,
            });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();

        let (arrivals, total_duration) = {
            let pb = app.world().resource::<Playback>();
            assert!(pb.moving());
            (pb.scoring_arrivals(), pb.total_duration())
        };
        assert_eq!(arrivals.len(), 2, "Maris HR must have 2 scoring arrivals");
        assert!(arrivals[0].1 < arrivals[1].1);

        let mut clock = 0.0_f32;
        for (idx, (seat, arrival_t)) in arrivals.iter().enumerate() {
            assert_eq!(*seat, NY);
            let before_t = (arrival_t - 0.02).max(clock + 0.001);
            step_app(&mut app, before_t - clock);
            clock = before_t;

            let expected_before_ny = pre_scores[1] + idx as u16;
            assert_eq!(
                header_scores(&mut app),
                [
                    format!("SF  {}", pre_scores[0]),
                    format!("NY  {expected_before_ny}")
                ]
            );
            let (vis, r_sf, _, r_ny, _, _) = ribbon_state(&mut app);
            if idx == 0 {
                assert_eq!(vis, Visibility::Hidden);
            } else {
                assert_eq!(vis, Visibility::Visible);
                assert_eq!(r_sf, pre_scores[0].to_string());
                assert_eq!(r_ny, expected_before_ny.to_string());
            }

            // Exact first rendered frame at/after arrival: ribbon and RUNS header agree!
            let at_t = arrival_t + 0.005;
            step_app(&mut app, at_t - clock);
            clock = at_t;

            let expected_after_ny = pre_scores[1] + idx as u16 + 1;
            assert_eq!(
                header_scores(&mut app),
                [
                    format!("SF  {}", pre_scores[0]),
                    format!("NY  {expected_after_ny}")
                ]
            );
            let (vis, r_sf, r_tally, r_ny, sf_c, ny_c) = ribbon_state(&mut app);
            assert_eq!(vis, Visibility::Visible);
            assert_eq!(r_sf, pre_scores[0].to_string());
            assert_eq!(r_ny, expected_after_ny.to_string());
            assert_eq!(r_tally, format!("NY +{}", idx + 1));
            assert_eq!(sf_c, idle);
            assert_eq!(ny_c, lit);
            test_support::assert_supported_ui_glyphs(app.world_mut());
        }

        if clock < total_duration + 0.05 {
            step_app(&mut app, (total_duration + 0.05 - clock).max(0.01));
        }
        assert!(!app.world().resource::<Playback>().moving());
        assert_eq!(
            header_scores(&mut app),
            [
                format!("SF  {}", pre_scores[0]),
                format!("NY  {}", pre_scores[1] + 2)
            ]
        );
    }

    // 2. Cancelled threat: both `GloveReview::Lone` (auto-cancelled lone hit) AND a live
    //    regulation Glove cancellation of a lone threatened hit produce neither a run nor a cue!
    {
        let dir = tempfile::tempdir().unwrap();
        let lone_path = dir.path().join("lone-cancel.json");
        let lone_game = Game::open_glove_review(&lone_path, GloveReview::Lone).unwrap();
        let mut lone_app = setup_desktop_app(lone_game, SF, Vec2::new(1080., 720.));
        assert_eq!(ribbon_state(&mut lone_app).0, Visibility::Hidden);
        assert!(
            lone_app
                .world()
                .resource::<Playback>()
                .score_cue()
                .is_none()
        );

        // Live regulation threat cancellation (seed 61 opening: SF plays a card with threatened
        // hits, NY responds with a Pitcher/Glove card that cancels the threat so 0 runs score).
        let path = dir.path().join("reg-cancel.json");
        let mut game = Game::open_game_one(&path, Some(61)).unwrap();
        game.submit(game.observe(SF).submission(Action::SetOnDeck {
            card: held_card(&game, SF, 11),
        }))
        .unwrap();
        game.submit(game.observe(NY).submission(Action::KeepSix))
            .unwrap();
        let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));
        // Pick an SF opening card that threatens hits (e.g., 1+ threatened hits).
        let sf_threat_card = match app.world().resource::<Session>().game.observe(SF).decision {
            Some(Decision::PlayCard { hand, .. }) => {
                hand.iter()
                    .find(|p| !p.threatened_hits.is_empty())
                    .expect("SF opening hand has a threatening batter")
                    .card
            }
            other => panic!("Expected SF PlayCard, got {other:?}"),
        };
        let sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(SF)
            .submission(Action::PlayCard {
                card: sf_threat_card,
            });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();
        let ny_hand = app.world().resource::<Session>().game.observe(NY).rosters[1]
            .hand
            .clone()
            .unwrap();
        let base_bytes = std::fs::read(&path).unwrap();
        let cancel_card = ny_hand
            .iter()
            .copied()
            .find(|card| {
                let probe_path = dir.path().join("probe-cancel.json");
                std::fs::write(&probe_path, &base_bytes).unwrap();
                let mut probe = Game::open_game_one(&probe_path, Some(61)).unwrap();
                let before_ev = probe.observe(SF).events.len();
                let sub = probe
                    .observe(NY)
                    .submission(Action::PlayCard { card: *card });
                if probe.submit(sub).is_err() {
                    return false;
                }
                let after = probe.observe(SF);
                let cancelled = after.events[before_ev..].iter().any(|e| {
                    matches!(
                        e,
                        baseball_highlights_unfolded::Event::GloveCancelled { .. }
                            | baseball_highlights_unfolded::Event::FastballCancelled { .. }
                            | baseball_highlights_unfolded::Event::CurveCancelled { .. }
                            | baseball_highlights_unfolded::Event::SpitBallCancelled { .. }
                            | baseball_highlights_unfolded::Event::KnuckleballApplied {
                                cancelled: 1..,
                                ..
                            }
                    )
                });
                let score_zero = after.field.as_ref().unwrap().diamonds.map(|d| d.score) == [0, 0];
                cancelled && score_zero
            })
            .expect("Seed 61 NY opening hand must have a card that cancels SF's threat");

        let sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(NY)
            .submission(Action::PlayCard { card: cancel_card });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();

        for _ in 0..8 {
            step_app(&mut app, 0.25);
            assert_eq!(header_scores(&mut app), ["SF  0", "NY  0"]);
            assert_eq!(ribbon_state(&mut app).0, Visibility::Hidden);
            assert!(app.world().resource::<Playback>().score_cue().is_none());
        }
    }

    // 3. Advance that stops short of home (real regulation hit advancing runners with 0 runs):
    //    runners visibly animate (`Playback::moving()`), yet header stays at pre-play score
    //    and ribbon stays completely hidden throughout!
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("short-advance.json");
        let mut game = Game::open_game_one(&path, Some(61)).unwrap();
        game.submit(game.observe(SF).submission(Action::KeepSix))
            .unwrap();
        game.submit(game.observe(NY).submission(Action::KeepSix))
            .unwrap();
        // Pick an SF opening batter with threatened hits so NY's non-cancelling play resolves
        // a non-scoring advance (runs == 0, !advances.is_empty()).
        let sf_threat_card = match game.observe(SF).decision {
            Some(Decision::PlayCard { hand, .. }) => {
                hand.iter()
                    .find(|p| !p.threatened_hits.is_empty())
                    .expect("SF opening hand has a threatening batter")
                    .card
            }
            other => panic!("Expected SF PlayCard, got {other:?}"),
        };
        game.submit(game.observe(SF).submission(Action::PlayCard {
            card: sf_threat_card,
        }))
        .unwrap();
        let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));
        let pre_scores = app
            .world()
            .resource::<Session>()
            .game
            .observe(SF)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score);

        let ny_hand = app.world().resource::<Session>().game.observe(NY).rosters[1]
            .hand
            .clone()
            .unwrap();
        let base_bytes = std::fs::read(&path).unwrap();
        let chosen = ny_hand
            .iter()
            .copied()
            .find(|card| {
                let probe_path = dir.path().join("probe-short.json");
                std::fs::write(&probe_path, &base_bytes).unwrap();
                let mut probe = Game::open_game_one(&probe_path, Some(61)).unwrap();
                let before_res = probe.observe(SF).field.as_ref().unwrap().resolutions.len();
                let sub = probe
                    .observe(NY)
                    .submission(Action::PlayCard { card: *card });
                if probe.submit(sub).is_err() {
                    return false;
                }
                let f = probe.observe(SF).field.unwrap();
                let new_res = &f.resolutions[before_res..];
                new_res
                    .iter()
                    .any(|r| r.runs == 0 && !r.advances.is_empty())
                    && new_res.iter().all(|r| r.runs == 0)
            })
            .expect("Seed 61 opening should have a non-scoring advancing response");

        let sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(NY)
            .submission(Action::PlayCard { card: chosen });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();

        assert!(
            app.world().resource::<Playback>().moving(),
            "Non-scoring advance must still animate runners"
        );
        let duration = app.world().resource::<Playback>().total_duration();
        assert!(duration > 0.5);
        let steps = 10;
        let dt = (duration + 0.4) / steps as f32;
        for _ in 0..steps {
            step_app(&mut app, dt);
            assert_eq!(
                header_scores(&mut app),
                [
                    format!("SF  {}", pre_scores[0]),
                    format!("NY  {}", pre_scores[1])
                ]
            );
            assert_eq!(
                ribbon_state(&mut app).0,
                Visibility::Hidden,
                "Non-scoring advance must never show a scoring cue"
            );
            assert!(app.world().resource::<Playback>().score_cue().is_none());
        }
        assert!(!app.world().resource::<Playback>().moving());
    }
}

/// Reach Game 2 regulation in seed 61 where both clubs have empty Lineups (0 cards) and
/// 9-card Dugouts after `StartGame` + `KeepSix`, so any `PinchHit { source: Lineup }`
/// triggers a real Lineup recycle shuffle (`shuffle::Playback::pending_draw().is_some()`).
fn seed_61_game_two_empty_lineups(path: &Path) -> Game {
    let mut game = finish_seed_61_game_one(path);
    game.submit(game.observe(SF).submission(Action::PlaceOnDeck {
        destination: OnDeckDestination::Lineup,
    }))
    .unwrap();
    let opener = game.observe(SF).acting_manager.unwrap();
    game.submit(game.observe(opener).submission(Action::OpenBuyRound))
        .unwrap();
    let chooser = game.observe(SF).order_chooser.unwrap();
    game.submit(
        game.observe(chooser)
            .submission(Action::ChooseOrder { first: SF }),
    )
    .unwrap();
    for seat in [SF, NY] {
        game.submit(game.observe(seat).submission(Action::Pass))
            .unwrap();
    }
    game.submit(game.observe(NY).submission(Action::StartGame))
        .unwrap();
    for seat in [SF, NY] {
        game.submit(game.observe(seat).submission(Action::KeepSix))
            .unwrap();
    }
    assert_eq!(game.observe(SF).rosters[0].lineup, 0);
    assert_eq!(game.observe(NY).rosters[1].lineup, 0);
    game
}

#[test]
fn shuffle_deferred_scoring_play_keeps_pre_play_score_through_shuffle_and_approach_until_home_plate()
 {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shuffle-deferred-score.json");
    let mut game = seed_61_game_two_empty_lineups(&path);

    // Advance Game 2 regulation with normal `PlayCard` plays until the acting club has a legal
    // `PinchHit { source: Lineup }` (which recycles its 9-card Dugout) that resolves >= 1 run!
    let mut deferred_action: Option<(Seat, Action)> = None;
    for _ in 0..12 {
        let Some(actor) = game.observe(SF).acting_manager else {
            break;
        };
        let view = game.observe(actor);
        match &view.decision {
            Some(Decision::PlayCard { hand, .. }) => {
                // Probe whether a legal PinchHit from Lineup triggers both recycle AND >= 1 run.
                let base_bytes = std::fs::read(&path).unwrap();
                let before_scores = view.field.as_ref().unwrap().diamonds.map(|d| d.score);
                for &player in hand {
                    let action = Action::PinchHit {
                        card: player.card,
                        source: ResponseSource::Lineup,
                    };
                    let probe_path = dir.path().join("probe.json");
                    std::fs::write(&probe_path, &base_bytes).unwrap();
                    let mut probe = Game::open_game_one(&probe_path, Some(61)).unwrap();
                    let pview = probe.observe(actor);
                    if probe.submit(pview.submission(action)).is_ok() {
                        let after = probe.observe(actor);
                        let after_scores = after.field.as_ref().unwrap().diamonds.map(|d| d.score);
                        let recycled = after.events.iter().rev().take(6).any(|e| {
                            matches!(
                                e,
                                baseball_highlights_unfolded::Event::PinchHit {
                                    source: ResponseSource::Lineup,
                                    recycled,
                                    ..
                                } if *recycled > 0
                            )
                        });
                        if recycled && after_scores != before_scores {
                            deferred_action = Some((actor, action));
                            break;
                        }
                    }
                }
                if deferred_action.is_some() {
                    break;
                }
                // Otherwise play a non-PH card (keeping PH cards in hand so PinchHit from Lineup
                // remains available once runners/threats are on base!).
                let card = hand
                    .iter()
                    .find(|p| !p.pinch_hitter)
                    .unwrap_or(&hand[0])
                    .card;
                game.submit(view.submission(Action::PlayCard { card }))
                    .unwrap();
            }
            Some(Decision::Glove { targets }) => {
                game.submit(view.submission(Action::CancelHit {
                    target: targets[0].target,
                }))
                .unwrap();
            }
            Some(Decision::RemoveRunners { .. }) => {
                game.submit(view.submission(Action::RemoveRunners { bases: [false; 3] }))
                    .unwrap();
            }
            _ => break,
        }
    }

    let (actor, pinch_action) = deferred_action
        .expect("Game 2 empty-lineup regulation must reach a scoring PinchHit-from-Lineup");
    let pre_scores = game
        .observe(actor)
        .field
        .as_ref()
        .unwrap()
        .diamonds
        .map(|d| d.score);
    let mut app = setup_desktop_app(game, actor, Vec2::new(1080., 720.));

    // Submit the scoring PinchHit-from-Lineup!
    let sub = app
        .world()
        .resource::<Session>()
        .game
        .observe(actor)
        .submission(pinch_action);
    app.world_mut()
        .resource_mut::<Session>()
        .game
        .submit(sub)
        .unwrap();
    let post_scores = app
        .world()
        .resource::<Session>()
        .game
        .observe(actor)
        .field
        .as_ref()
        .unwrap()
        .diamonds
        .map(|d| d.score);
    assert_ne!(post_scores, pre_scores);

    // Frame 1: shuffle holds pending_draw AND play_motion defers its scoring sequence!
    app.update();
    assert!(
        app.world()
            .resource::<shuffle::Playback>()
            .pending_draw()
            .is_some(),
        "Lineup recycle must hold pending_draw"
    );
    assert!(
        app.world().resource::<Playback>().has_deferred(),
        "play_motion must defer playback while shuffle holds pending_draw"
    );
    assert!(!app.world().resource::<Playback>().moving());
    assert!(app.world().resource::<Playback>().holds_outcome());
    assert_eq!(
        header_scores(&mut app),
        [
            format!("SF  {}", pre_scores[0]),
            format!("NY  {}", pre_scores[1])
        ]
    );
    assert_eq!(ribbon_state(&mut app).0, Visibility::Hidden);

    // Advance frame-by-frame through the ENTIRE shuffle until pending_draw clears.
    // Score and ribbon must remain at pre-play on EVERY shuffle frame AND on the exact
    // handoff frame when play_motion activates deferred!
    let mut shuffle_frames = 0_usize;
    while app
        .world()
        .resource::<shuffle::Playback>()
        .pending_draw()
        .is_some()
    {
        step_app(&mut app, 0.05);
        shuffle_frames += 1;
        assert!(shuffle_frames < 400, "Shuffle should settle cleanly");
        assert_eq!(
            header_scores(&mut app),
            [
                format!("SF  {}", pre_scores[0]),
                format!("NY  {}", pre_scores[1])
            ],
            "Score must stay at pre-play on shuffle frame #{shuffle_frames}"
        );
        assert_eq!(
            ribbon_state(&mut app).0,
            Visibility::Hidden,
            "Ribbon must stay hidden during shuffle frame #{shuffle_frames}"
        );
        assert!(app.world().resource::<Playback>().score_cue().is_none());
    }
    assert!(shuffle_frames > 5, "Shuffle must take multiple frames");

    // On the exact handoff frame, shuffle ended and play_motion started deferred —
    // runners are now running, yet display STILL shows pre-play score!
    assert!(
        app.world().resource::<Playback>().moving(),
        "Deferred play_motion must activate as soon as shuffle clears"
    );
    assert!(!app.world().resource::<Playback>().has_deferred());
    assert_eq!(
        header_scores(&mut app),
        [
            format!("SF  {}", pre_scores[0]),
            format!("NY  {}", pre_scores[1])
        ]
    );
    assert_eq!(ribbon_state(&mut app).0, Visibility::Hidden);

    let (arrivals, total_duration) = {
        let pb = app.world().resource::<Playback>();
        (pb.scoring_arrivals(), pb.total_duration())
    };
    assert!(!arrivals.is_empty());

    // Remember: play_motion already advanced by 0.05s on the handoff frame.
    let mut clock = 0.05_f32;
    let mut running = pre_scores;
    for (idx, (seat, arrival_t)) in arrivals.iter().enumerate() {
        let before_t = (arrival_t - 0.02).max(clock + 0.001);
        step_app(&mut app, before_t - clock);
        clock = before_t;
        assert_eq!(
            header_scores(&mut app),
            [format!("SF  {}", running[0]), format!("NY  {}", running[1])],
            "Frame before deferred arrival #{idx} must keep prior score"
        );
        if idx == 0 {
            assert_eq!(ribbon_state(&mut app).0, Visibility::Hidden);
        }

        let at_t = arrival_t + 0.005;
        step_app(&mut app, at_t - clock);
        clock = at_t;
        running[seat_index(*seat)] += 1;
        assert_eq!(
            header_scores(&mut app),
            [format!("SF  {}", running[0]), format!("NY  {}", running[1])],
            "First frame at deferred arrival #{idx} must credit run"
        );
        let (vis, r_sf, _, r_ny, _, _) = ribbon_state(&mut app);
        assert_eq!(vis, Visibility::Visible);
        assert_eq!(r_sf, running[0].to_string());
        assert_eq!(r_ny, running[1].to_string());
    }

    if clock < total_duration + 0.05 {
        step_app(&mut app, (total_duration + 0.05 - clock).max(0.01));
    }
    assert!(!app.world().resource::<Playback>().moving());
    assert_eq!(running, post_scores);
    assert_eq!(
        header_scores(&mut app),
        [
            format!("SF  {}", post_scores[0]),
            format!("NY  {}", post_scores[1])
        ]
    );
}

/// Real seed-61 regulation position where NY's ST-054 threatens two singles with runners on base
/// and SF plays ST-005 (Glove), yielding occupied threat shelves + `Decision::Glove` with 2 forecasts.
fn seed_61_pending_regulation_glove(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let sf_reserve = held_card(&game, SF, 11);
    game.submit(
        game.observe(SF)
            .submission(Action::SetOnDeck { card: sf_reserve }),
    )
    .unwrap();
    let ny_reserve = held_card(&game, NY, 50);
    game.submit(
        game.observe(NY)
            .submission(Action::SetOnDeck { card: ny_reserve }),
    )
    .unwrap();
    for (sf, ny) in [(3, 52), (2, 47), (10, 54)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            submit_play(&mut game, seat, serial, None);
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
    submit_play(&mut game, SF, 5, None);
    assert!(matches!(
        game.observe(SF).decision,
        Some(Decision::Glove { ref targets }) if targets.len() == 2
    ));
    game
}

/// Reach the seed-61 extra-inning position right before a tied scoring extra pair
/// (so committing the pair transitions immediately to `Phase::ExtraInning` / `layout.extra`
/// while `play_motion` is still animating the scoring runners).
fn seed_61_before_tied_scoring_extra_pair(path: &Path) -> (Game, Card, Card) {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let sf_reserve = held_card(&game, SF, 11);
    game.submit(
        game.observe(SF)
            .submission(Action::SetOnDeck { card: sf_reserve }),
    )
    .unwrap();
    game.submit(game.observe(NY).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            submit_play(&mut game, seat, serial, None);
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
    game.submit(game.observe(SF).submission(Action::DeclineVisitorSave))
        .unwrap();
    // Play through the 2-2 -> 7-7 -> 10-10 extra pairs until right before pair [12, 58]
    // (or whichever pair scores runs and stays tied in `extra_commitments.is_some()`).
    submit_play(&mut game, SF, 15, None);
    submit_play(&mut game, NY, 59, Some(ResponseSource::Lineup));
    game.submit(game.observe(NY).submission(Action::RemoveRunners {
        bases: [false, true, false],
    }))
    .unwrap();
    for (sf, ny) in [(9, 57), (13, 51), (8, 55), (14, 49)] {
        submit_play(
            &mut game,
            SF,
            sf,
            (sf == 14).then_some(ResponseSource::Lineup),
        );
        submit_play(&mut game, NY, ny, None);
    }
    submit_play(&mut game, SF, 1, None);
    submit_play(&mut game, NY, 58, Some(ResponseSource::Lineup));
    submit_play(&mut game, SF, 6, Some(ResponseSource::OnDeck));
    submit_play(&mut game, NY, 59, None);
    // Now at 10-10. Pair [12, 58] or [14, 60] scores and ties; find the first one that scores & ties!
    for (sf_s, ny_s) in [(12, 58), (14, 60), (13, 49), (9, 57), (8, 46), (1, 60)] {
        let before_bytes = std::fs::read(path).unwrap();
        let before_scores = game
            .observe(SF)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score);
        let sf_card = held_card(&game, SF, sf_s);
        let ny_card = held_card(&game, NY, ny_s);
        let probe_path = path.with_file_name("tied-probe.json");
        std::fs::write(&probe_path, &before_bytes).unwrap();
        let mut probe = Game::open_game_one(&probe_path, Some(61)).unwrap();
        probe
            .submit(
                probe
                    .observe(SF)
                    .submission(Action::PlayCard { card: sf_card }),
            )
            .unwrap();
        probe
            .submit(
                probe
                    .observe(NY)
                    .submission(Action::PlayCard { card: ny_card }),
            )
            .unwrap();
        let after = probe.observe(SF);
        let after_scores = after.field.as_ref().unwrap().diamonds.map(|d| d.score);
        if after.extra_commitments.is_some() && after_scores != before_scores {
            return (game, sf_card, ny_card);
        }
        game.submit(
            game.observe(SF)
                .submission(Action::PlayCard { card: sf_card }),
        )
        .unwrap();
        game.submit(
            game.observe(NY)
                .submission(Action::PlayCard { card: ny_card }),
        )
        .unwrap();
    }
    panic!("Expected a tied scoring extra-inning pair in seed 61");
}

#[test]
fn live_summaries_withhold_outstanding_runs_while_glove_forecasts_preserve_projected_outcomes() {
    // 1. Live play summary in regulation must NOT anticipate outstanding runs on a 2-run hit
    //    (before run 1 AND between run 1 and run 2!), appearing only once both runs cross.
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("maris-summary.json");
        let game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));

        // Before submitting Glove, confirm the Glove forecast tickets show their explicit
        // "Projected" accessible labels AND projected scores alongside occupied threat shelves.
        let targets = match app.world().resource::<Session>().game.observe(SF).decision {
            Some(Decision::Glove { targets }) => targets,
            other => panic!("Expected Glove decision, got {other:?}"),
        };
        assert_eq!(targets.len(), 2);
        let a11y_labels: Vec<String> = app
            .world_mut()
            .query::<&AccessibilityNode>()
            .iter(app.world())
            .filter_map(|node| node.label().map(ToOwned::to_owned))
            .collect();
        for preview in &targets {
            let expected_projected = format!(
                "Projected  NY {}  /  SF {}",
                preview.diamonds[1].score, preview.diamonds[0].score
            );
            assert!(
                a11y_labels.iter().any(|l| l.contains(&expected_projected)),
                "Glove forecast must preserve explicit projected score '{expected_projected}': {a11y_labels:?}"
            );
        }

        // Cancel Maris's Single so his 2-run HR plays out.
        let single_target = targets
            .iter()
            .find(|p| p.cancelled == Hit::Single)
            .unwrap()
            .target;
        let sub = app
            .world()
            .resource::<Session>()
            .game
            .observe(SF)
            .submission(Action::CancelHit {
                target: single_target,
            });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(sub)
            .unwrap();
        app.update();

        let arrivals = app.world().resource::<Playback>().scoring_arrivals();
        assert_eq!(arrivals.len(), 2);

        // Before run 1 crosses: live summary must NOT announce "scoring 2 runs" or "2 runs".
        step_app(&mut app, arrivals[0].1 - 0.02);
        let before_first = all_ui_texts(&mut app).join(" ");
        assert!(
            !before_first.contains("scoring 2 runs"),
            "Live summary spoiled 2-run HR before first runner crossed: {before_first}"
        );

        // Between run 1 and run 2: header/ribbon show +1, live summary STILL must NOT spoil run 2!
        let between_t = (arrivals[0].1 + arrivals[1].1) * 0.5;
        step_app(&mut app, between_t - (arrivals[0].1 - 0.02));
        assert_eq!(ribbon_state(&mut app).2, "NY +1");
        let between = all_ui_texts(&mut app).join(" ");
        assert!(
            !between.contains("scoring 2 runs"),
            "Live summary spoiled 2nd run while 2nd runner still running: {between}"
        );

        // After run 2 crosses: live summary now reports the 2-run HR cleanly!
        step_app(&mut app, arrivals[1].1 - between_t + 0.02);
        assert_eq!(ribbon_state(&mut app).2, "NY +2");
        let after_second = all_ui_texts(&mut app).join(" ");
        assert!(
            after_second.contains("scoring 2 runs"),
            "Live summary should report 2-run HR once both runners crossed: {after_second}"
        );
    }

    // 2. Tied extra-inning pair (`layout.extra == true`, `draw_previous_pair`):
    //    `previous_result` stays withheld while `outcome_held` is true, and appears after settlement,
    //    while compact `extra::Desk` ribbon & header track each arrival!
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tied-extra-summary.json");
        let (game, sf_card, ny_card) = seed_61_before_tied_scoring_extra_pair(&path);
        let pre_scores = game
            .observe(SF)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score);
        let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));

        for (seat, card) in [(SF, sf_card), (NY, ny_card)] {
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

        // Because the pair tied, view immediately entered `extra_commitments.is_some()` (compact
        // extra-inning layout) while `play_motion` is still animating!
        assert!(
            app.world()
                .resource::<Session>()
                .game
                .observe(SF)
                .extra_commitments
                .is_some(),
            "Tied extra pair must render compact extra-inning layout during playback"
        );
        let (arrivals, total_duration) = {
            let pb = app.world().resource::<Playback>();
            assert!(pb.moving());
            assert!(pb.holds_outcome());
            (pb.scoring_arrivals(), pb.total_duration())
        };
        assert!(!arrivals.is_empty());

        // Mid-play before first arrival: pre-play score, ribbon hidden, and `previous_result`
        // (e.g. "1 run" / "2 runs") must be withheld while `outcome_held`!
        step_app(&mut app, arrivals[0].1 - 0.02);
        assert_eq!(
            header_scores(&mut app),
            [
                format!("SF  {}", pre_scores[0]),
                format!("NY  {}", pre_scores[1])
            ]
        );
        assert_eq!(ribbon_state(&mut app).0, Visibility::Hidden);
        let mid_texts = all_ui_texts(&mut app);
        assert!(
            !mid_texts
                .iter()
                .any(|t| t.contains("1 run") || t.contains("2 runs") || t.contains("3 runs")),
            "Compact extra-inning previous_result must stay withheld while outcome_held: {mid_texts:?}"
        );

        // After first arrival: compact extra::Desk ribbon and header agree!
        step_app(&mut app, 0.03);
        let mut expected_first = pre_scores;
        expected_first[seat_index(arrivals[0].0)] += 1;
        assert_eq!(
            header_scores(&mut app),
            [
                format!("SF  {}", expected_first[0]),
                format!("NY  {}", expected_first[1])
            ]
        );
        let (vis, r_sf, _, r_ny, _, _) = ribbon_state(&mut app);
        assert_eq!(vis, Visibility::Visible);
        assert_eq!(r_sf, expected_first[0].to_string());
        assert_eq!(r_ny, expected_first[1].to_string());

        // Settle the tied pair: `previous_result` now appears!
        step_app(&mut app, total_duration - arrivals[0].1 + 0.1);
        assert!(!app.world().resource::<Playback>().holds_outcome());
        let settled_texts = all_ui_texts(&mut app);
        assert!(
            settled_texts.iter().any(|t| t.contains("run")
                && (t.contains("Single")
                    || t.contains("Double")
                    || t.contains("Triple")
                    || t.contains("Home run")
                    || t.contains("hits"))),
            "Compact extra-inning previous_result should appear after settlement: {settled_texts:?}"
        );
    }

    // 3. Real regulation Glove decision with occupied threat shelves (`seed_61_pending_regulation_glove`),
    //    even while an active scoring playback is running (`outcome_held == true`, ribbon visible!):
    //    Glove forecasts STILL display their explicit "Projected" outcomes cleanly!
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reg-glove-forecast.json");
        let game = seed_61_pending_regulation_glove(&path);
        let view = game.observe(SF);
        let field = view.field.as_ref().unwrap();
        assert!(
            !field.threatened.is_empty(),
            "Occupied threat shelves required for Glove forecast test"
        );
        let targets = match &view.decision {
            Some(Decision::Glove { targets }) => targets.clone(),
            other => panic!("Expected Glove decision, got {other:?}"),
        };
        let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));

        // Also run an active scoring beat concurrently so `outcome_held` is true AND ribbon is visible.
        let batter = Runner {
            card: Card {
                identity: "ST-005".parse().unwrap(),
                instance: 1,
            },
            speed: RunnerSpeed::Fast,
        };
        let mut before = field.diamonds;
        let mut after = before;
        after[0].score += 1;
        before[0].bases[2] = Some(batter);
        let res = PlayResolution {
            occurrence: 1,
            seat: SF,
            kind: ResolutionKind::StolenBase { card: batter.card },
            advances: vec![RunnerAdvance {
                runner: batter,
                from_base: Some(3),
                to_base: None,
            }],
            removed: [None; 3],
            runs: 1,
            diamonds: after,
        };
        let beats = play_motion::plan_beats(1, before, &[res]);
        let finish_t = beats[0].runners[0].finish_time;
        app.world_mut()
            .resource_mut::<Playback>()
            .start_for_test(beats, view.events.len());
        step_app(&mut app, finish_t - 0.1);

        // Even while `outcome_held` is true, Glove forecasts MUST still show their Projected outcomes!
        let a11y_labels: Vec<String> = app
            .world_mut()
            .query::<&AccessibilityNode>()
            .iter(app.world())
            .filter_map(|node| node.label().map(ToOwned::to_owned))
            .collect();
        let ui_texts = all_ui_texts(&mut app);
        for preview in &targets {
            let expected_a11y = format!(
                "Projected  NY {}  /  SF {}",
                preview.diamonds[1].score, preview.diamonds[0].score
            );
            let expected_row = format!(
                "NY {}  SF {}",
                preview.diamonds[1].score, preview.diamonds[0].score
            );
            assert!(
                a11y_labels.iter().any(|l| l.contains(&expected_a11y)),
                "Glove accessible forecast '{expected_a11y}' must stay intact during playback"
            );
            assert!(
                ui_texts.iter().any(|t| t == &expected_row),
                "Glove ticket projected score '{expected_row}' must stay intact during playback"
            );
        }
    }
}

fn assert_all_ribbon_descendants_pickable_ignore(world: &mut World) {
    let root = world
        .query_filtered::<Entity, With<RibbonRoot>>()
        .single(world)
        .expect("RibbonRoot must exist");
    let mut stack = vec![root];
    let mut visited = 0_usize;
    while let Some(entity) = stack.pop() {
        visited += 1;
        assert_eq!(
            world.get::<Pickable>(entity),
            Some(&Pickable::IGNORE),
            "Ribbon entity {entity:?} must carry Pickable::IGNORE so it never blocks pointer access"
        );
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.iter());
        }
    }
    // Root + Frame + 5 slot containers + 5 RibbonText children = 12 entities.
    assert!(
        visited >= 12,
        "Expected full ribbon hierarchy, got {visited}"
    );
}

#[test]
fn layout_clearance_close_camera_and_pointer_keyboard_access_across_compact_and_wide_sizes() {
    let desktop_sizes = [
        ("compact-1080x720", Vec2::new(1080., 720.), true),
        ("wide-3756x2074", Vec2::new(3756., 2074.), true),
        ("wide-3840x2160", Vec2::new(3840., 2160.), true),
        ("press-box-compact-side", Vec2::new(800., 720.), false),
        ("press-box-compact-strip", Vec2::new(1080., 682.), false),
        ("press-box-wide-side", Vec2::new(3316., 2074.), false),
        ("press-box-wide-strip", Vec2::new(3756., 2020.), false),
    ];

    // 1. Match layout with occupied threat shelves + Glove decision cards across all sizes.
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout-glove.json");
        let game = seed_61_pending_regulation_glove(&path);
        let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));

        for (label, size, require_3px_board_gap) in desktop_sizes {
            app.world_mut()
                .query_filtered::<&mut Window, With<PrimaryWindow>>()
                .single_mut(app.world_mut())
                .unwrap()
                .resolution
                .set(size.x, size.y);
            app.update();

            let stage = Rect::from_corners(Vec2::ZERO, size);
            let layout = *app
                .world_mut()
                .query::<&field::Layout>()
                .single(app.world())
                .unwrap();
            let stadium = layout.stadium();
            let ribbon = layout.score_ribbon().expect("match layout has ribbon");
            let joint_reveal = layout.rect(39., 784., 260., 30.);
            let faces_panel = layout.rect(39., 820., 1034., 254.);
            let right_panel = layout.rect(1109., 130., 789., 910.);

            assert!(
                ribbon.min.x >= stage.min.x - 0.01
                    && ribbon.min.y >= stage.min.y - 0.01
                    && ribbon.max.x <= stage.max.x + 0.01
                    && ribbon.max.y <= stage.max.y + 0.01,
                "{label}: ribbon ({ribbon:?}) must fit inside stage ({stage:?})"
            );
            assert!(
                ribbon.min.y > stadium.max.y,
                "{label}: ribbon ({ribbon:?}) must sit below stadium ({stadium:?})"
            );
            if require_3px_board_gap {
                assert!(
                    ribbon.min.y >= stadium.max.y + 3.0,
                    "{label}: ribbon must leave >= 3px BOARD gap below stadium ({} vs {})",
                    ribbon.min.y,
                    stadium.max.y
                );
            }
            assert!(
                rects_disjoint(ribbon, stadium),
                "{label}: ribbon overlaps stadium"
            );
            assert!(
                rects_disjoint(ribbon, joint_reveal),
                "{label}: ribbon overlaps Joint reveal label"
            );
            assert!(
                rects_disjoint(ribbon, faces_panel),
                "{label}: ribbon overlaps draw_faces panel"
            );
            assert!(
                rects_disjoint(ribbon, right_panel),
                "{label}: ribbon overlaps right decision/control panel"
            );

            // Check EVERY rendered Control button (Glove tickets, Use Glove, face inspect buttons)
            // is completely disjoint from RibbonRoot!
            for (control, node) in app
                .world_mut()
                .query::<(&Control, &Node)>()
                .iter(app.world())
            {
                if let Some(ctrl_rect) = node_rect(node) {
                    assert!(
                        rects_disjoint(ribbon, ctrl_rect),
                        "{label}: ribbon ({ribbon:?}) overlaps control '{}' ({ctrl_rect:?})",
                        control.label()
                    );
                }
            }
            assert_all_ribbon_descendants_pickable_ignore(app.world_mut());
            // Verify frame image node exists inside ribbon hierarchy.
            assert_eq!(
                app.world_mut()
                    .query_filtered::<Entity, With<RibbonFrame>>()
                    .iter(app.world())
                    .count(),
                1
            );
        }
    }

    // 2. Compact extra-inning layout (`extra::Desk`) across compact, wide, and Press Box docked sizes.
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout-extra.json");
        let (game, _, _) = seed_61_before_tied_scoring_extra_pair(&path);
        let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));

        for (label, size, _) in desktop_sizes {
            app.world_mut()
                .query_filtered::<&mut Window, With<PrimaryWindow>>()
                .single_mut(app.world_mut())
                .unwrap()
                .resolution
                .set(size.x, size.y);
            app.update();

            let stage = Rect::from_corners(Vec2::ZERO, size);
            let layout = *app
                .world_mut()
                .query::<&field::Layout>()
                .single(app.world())
                .unwrap();
            assert!(
                app.world()
                    .resource::<Session>()
                    .game
                    .observe(SF)
                    .extra_commitments
                    .is_some(),
                "{label}: expected compact extra-inning layout"
            );
            let stadium = layout.stadium();
            let ribbon = layout.score_ribbon().expect("extra layout has ribbon");
            let prev_parent = app
                .world_mut()
                .query::<(&Text, &ChildOf)>()
                .iter(app.world())
                .find_map(|(t, parent)| (t.0 == "Previous pair").then_some(parent.parent()))
                .expect("Compact extra-inning layout must render Previous pair label");
            let prev_label_rect = node_rect(app.world().get::<Node>(prev_parent).unwrap())
                .expect("Previous pair label has pixel rect");

            assert!(
                ribbon.min.x >= stage.min.x - 0.01
                    && ribbon.min.y >= stage.min.y - 0.01
                    && ribbon.max.x <= stage.max.x + 0.01
                    && ribbon.max.y <= stage.max.y + 0.01,
                "{label} (extra): ribbon ({ribbon:?}) outside stage ({stage:?})"
            );
            assert!(
                ribbon.min.y > stadium.max.y,
                "{label} (extra): ribbon ({ribbon:?}) must sit below stadium ({stadium:?})"
            );
            assert!(
                rects_disjoint(ribbon, prev_label_rect),
                "{label} (extra): ribbon ({ribbon:?}) overlaps Previous pair ({prev_label_rect:?})"
            );
            for (control, node) in app
                .world_mut()
                .query::<(&Control, &Node)>()
                .iter(app.world())
            {
                if let Some(ctrl_rect) = node_rect(node) {
                    assert!(
                        rects_disjoint(ribbon, ctrl_rect),
                        "{label} (extra): ribbon ({ribbon:?}) overlaps control '{}' ({ctrl_rect:?})",
                        control.label()
                    );
                }
            }
            assert_all_ribbon_descendants_pickable_ignore(app.world_mut());
        }
    }

    // 3. Close camera pose (`stage::viewport` + `Orbit`) at 1080×720 and 3756×2074:
    //    occupied 3D threat shelves and home plate project strictly inside `layout.stadium()`,
    //    strictly above `layout.score_ribbon()`, and `Orbit` zoom/orbit works while ribbon is active!
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("close-camera.json");
        let game = seed_61_pending_regulation_glove(&path);
        let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));
        app.insert_resource(Park::Ready(ParkScene(Handle::default())))
            .init_resource::<AccumulatedMouseScroll>()
            .add_systems(Update, stage::viewport.after(controls::draw));
        app.world_mut().spawn((
            StageCamera,
            Camera3d::default(),
            Projection::Perspective(PerspectiveProjection {
                fov: 38_f32.to_radians(),
                ..default()
            }),
            Camera {
                is_active: false,
                ..default()
            },
            Transform::default(),
        ));
        app.update();

        // Zoom all the way into the closest camera pose via wheel steps inside `layout.stadium()`.
        let stadium_center = app
            .world_mut()
            .query::<&field::Layout>()
            .single(app.world())
            .unwrap()
            .stadium()
            .center();
        app.world_mut()
            .query_filtered::<&mut Window, With<PrimaryWindow>>()
            .single_mut(app.world_mut())
            .unwrap()
            .set_cursor_position(Some(stadium_center));
        let start_distance = app.world().resource::<Orbit>().pose().distance;
        for _ in 0..12 {
            app.world_mut()
                .resource_mut::<AccumulatedMouseScroll>()
                .delta = Vec2::new(0., 2.);
            step_app(&mut app, 0.05);
        }
        app.world_mut()
            .resource_mut::<AccumulatedMouseScroll>()
            .delta = Vec2::ZERO;
        let close_distance = app.world().resource::<Orbit>().pose().distance;
        assert!(
            close_distance < start_distance - 10.0,
            "Camera wheel zoom must reach a close pose ({start_distance:.1} -> {close_distance:.1})"
        );

        for (label, size) in [
            ("close-1080x720", Vec2::new(1080., 720.)),
            ("close-3756x2074", Vec2::new(3756., 2074.)),
        ] {
            app.world_mut()
                .query_filtered::<&mut Window, With<PrimaryWindow>>()
                .single_mut(app.world_mut())
                .unwrap()
                .resolution
                .set(size.x, size.y);
            step_app(&mut app, 0.016);

            let layout = *app
                .world_mut()
                .query::<&field::Layout>()
                .single(app.world())
                .unwrap();
            let stadium = layout.stadium();
            let ribbon = layout.score_ribbon().unwrap();
            let (camera, cam_tf, projection) = app
                .world_mut()
                .query_filtered::<(&Camera, &Transform, &Projection), With<StageCamera>>()
                .single(app.world())
                .unwrap();
            assert!(camera.is_active);
            let vp = camera.viewport.as_ref().expect("StageCamera has viewport");
            let vp_rect = Rect::from_corners(
                vp.physical_position.as_vec2(),
                (vp.physical_position + vp.physical_size).as_vec2(),
            );
            assert!(
                (vp_rect.min - stadium.min).length() <= 1.5
                    && (vp_rect.max - stadium.max).length() <= 1.5,
                "{label}: StageCamera viewport ({vp_rect:?}) must match stadium ({stadium:?})"
            );
            assert!(
                ribbon.min.y >= vp_rect.max.y + 2.5,
                "{label}: Ribbon ({ribbon:?}) must stay strictly below close-camera viewport ({vp_rect:?})"
            );

            // Project both occupied 3D threat shelves and home plate through the close camera
            // and verify they land strictly inside `stadium` (above `ribbon`)!
            let Projection::Perspective(persp) = projection else {
                panic!("Expected perspective field projection");
            };
            let mut persp = persp.clone();
            persp.aspect_ratio = stadium.width() / stadium.height();
            let proj = persp.get_clip_from_view();
            let view_mat = cam_tf.to_matrix().inverse();
            for (pt_name, world_pt) in [
                ("home-plate", Vec3::new(0.0, 0.0, 0.0)),
                ("sf-threat-shelf", Vec3::new(-52.3, 0.45, 17.5)),
                ("ny-threat-shelf", Vec3::new(9.0, 0.45, 17.5)),
            ] {
                let clip = proj * view_mat * world_pt.extend(1.0);
                assert!(clip.w > 0.0, "{label}: {pt_name} behind camera");
                let ndc = clip.truncate() / clip.w;
                let screen_x = stadium.min.x + (ndc.x * 0.5 + 0.5) * stadium.width();
                let screen_y = stadium.min.y + (0.5 - ndc.y * 0.5) * stadium.height();
                assert!(
                    screen_x >= stadium.min.x
                        && screen_x <= stadium.max.x
                        && screen_y >= stadium.min.y
                        && screen_y <= stadium.max.y,
                    "{label}: close-camera {pt_name} ({screen_x:.1}, {screen_y:.1}) outside stadium ({stadium:?})"
                );
                assert!(
                    screen_y < ribbon.min.y,
                    "{label}: close-camera {pt_name} (y={screen_y:.1}) must stay above ribbon (y={:.1})",
                    ribbon.min.y
                );
            }
        }
    }

    // 4. Pointer & keyboard access preserved during active scoring playback with ribbon rendered:
    //    - In match layout: Tab focus reaches hand card faces and Enter opens card disclosure while
    //      playback is moving and ribbon is visible!
    //    - In a live Glove decision during active scoring playback: focusing a Glove forecast ticket
    //      with Enter selects it, and pressing Enter on `Use Glove` commits the legal `CancelHit`
    //      cleanly during active playback (settling the prior play and advancing revision)!
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("access-in-motion.json");
        let game = seed_61_pending_regulation_glove(&path);
        let mut app = setup_desktop_app(game, SF, Vec2::new(1080., 720.));
        let window_entity = app
            .world_mut()
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(app.world())
            .unwrap();

        // Start a scoring playback beat with a trailing relay/hold so `RibbonRoot` is Visible
        // AND `Playback::moving()` is STILL true while SF has a real legal `Decision::Glove`!
        let view = app.world().resource::<Session>().game.observe(SF);
        let field = view.field.as_ref().unwrap();
        let batter = Runner {
            card: Card {
                identity: "FA-082".parse().unwrap(),
                instance: 1,
            },
            speed: RunnerSpeed::Fast,
        };
        let mut before = [Diamond::default(); 2];
        before[0].score = field.diamonds[0].score;
        before[1].score = field.diamonds[1].score;
        let mut after = before;
        after[0].score += 1;
        let inside_res = (1_u32..=3000)
            .find_map(|occurrence| {
                let res = PlayResolution {
                    occurrence,
                    seat: SF,
                    kind: ResolutionKind::Hit {
                        threat: Threat {
                            target: HitBox {
                                card: batter.card,
                                number: 1,
                            },
                            hit: Hit::HomeRun,
                            batter,
                        },
                    },
                    advances: vec![RunnerAdvance {
                        runner: batter,
                        from_base: None,
                        to_base: None,
                    }],
                    removed: [None; 3],
                    runs: 1,
                    diamonds: after,
                };
                let route = hit_route::plan_route(RouteContext {
                    game_number: 1,
                    resolution: &res,
                    before_diamonds: &before,
                })?;
                (route.family == "Inside the park").then_some(res)
            })
            .unwrap();
        let beats = play_motion::plan_beats(1, before, &[inside_res]);
        let finish_t = beats[0].runners[0].finish_time;
        app.world_mut()
            .resource_mut::<Playback>()
            .start_for_test(beats, view.events.len());
        // Step just past batter crossing: RibbonRoot is Visible AND late throw is still moving!
        step_app(&mut app, finish_t + 0.05);
        assert!(
            app.world().resource::<Playback>().moving(),
            "Play must still be in active motion while testing pointer/keyboard access"
        );
        assert_eq!(
            ribbon_state(&mut app).0,
            Visibility::Visible,
            "Score ribbon must be visible while verifying pointer & keyboard access"
        );
        assert_all_ribbon_descendants_pickable_ignore(app.world_mut());

        // Keyboard Tab navigation moves focus to a legal control during active playback!
        test_support::press(&mut app, window_entity, KeyCode::Tab, Key::Tab);
        app.update();
        assert!(
            app.world().resource::<Interaction>().focus().is_some(),
            "Tab keyboard navigation must work during active playback with ribbon visible"
        );

        // Select the first Glove forecast ticket via keyboard Enter during active playback!
        let glove_ticket_region = app
            .world_mut()
            .query::<(&Control, &Region)>()
            .iter(app.world())
            .find_map(|(control, region)| match control.input {
                Input::Inspect(controls::Selection::Glove(_)) => Some(*region),
                _ => None,
            })
            .expect("Glove forecast ticket must remain accessible during active playback");
        app.world_mut()
            .resource_mut::<Interaction>()
            .focus_accessible(glove_ticket_region);
        test_support::press(&mut app, window_entity, KeyCode::Enter, Key::Enter);
        app.update();
        app.update();
        assert!(
            app.world().resource::<Interface>().glove_target.is_some(),
            "Selecting a Glove ticket via Enter must work during active playback"
        );

        // Commit `Use Glove` via keyboard Enter while playback is STILL active!
        let use_glove_region = app
            .world_mut()
            .query::<(&Control, &Region)>()
            .iter(app.world())
            .find_map(|(control, region)| match &control.input {
                Input::Submit(sub) if matches!(sub.action, Action::CancelHit { .. }) => {
                    Some(*region)
                }
                _ => None,
            })
            .expect("Use Glove confirmation button must remain accessible during active playback");
        let rev_before = app.world().resource::<Session>().game.revision();
        app.world_mut()
            .resource_mut::<Interaction>()
            .focus_accessible(use_glove_region);
        test_support::press(&mut app, window_entity, KeyCode::Enter, Key::Enter);
        app.update();
        let rev_after = app.world().resource::<Session>().game.revision();
        assert_eq!(
            rev_after,
            rev_before + 1,
            "Legal CancelHit must commit cleanly via Enter during active playback"
        );
        assert!(app.world().resource::<Interface>().error.is_none());
    }
}
