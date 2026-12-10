use baseball_highlights_unfolded::{
    Action, Decision, Game, GloveReview, Hit, PlayResolution, ResolutionKind, RunnerAdvance,
    RunnerRemoval, RunnerSpeed, Seat,
};
use std::path::Path;

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

fn start_game_one(path: &Path, seed: u64) -> Game {
    let mut game = Game::open_game_one(path, Some(seed)).unwrap();
    for seat in [SF, NY] {
        game.submit(game.observe(seat).submission(Action::KeepSix))
            .unwrap();
    }
    game
}

fn play_serial(game: &mut Game, seat: Seat, serial: u8) -> baseball_highlights_unfolded::Card {
    let view = game.observe(seat);
    let Some(Decision::PlayCard { hand, .. }) = &view.decision else {
        panic!("Expected {seat:?} to play a card, got {:?}", view.decision);
    };
    let card = hand
        .iter()
        .find(|player| player.card.identity.serial() == serial)
        .unwrap_or_else(|| panic!("Card {serial} not in {seat:?}'s hand: {hand:?}"))
        .card;
    game.submit(view.submission(Action::PlayCard { card }))
        .unwrap();
    card
}

#[test]
fn maris_glove_records_multiple_scorers_and_distinct_batter_base_vs_speed_bonus() {
    for box_number in [1_u8, 2] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("maris.json");
        let mut game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let before = game.observe(SF);
        let second_runner = before.field.as_ref().unwrap().diamonds[1].bases[1].unwrap();
        assert!(before.field.as_ref().unwrap().resolutions.is_empty());

        let Some(Decision::Glove { targets }) = &before.decision else {
            panic!("Expected SF Glove decision");
        };
        let target = targets[usize::from(box_number - 1)].target;
        game.submit(before.submission(Action::CancelHit { target }))
            .unwrap();

        let sf = game.observe(SF);
        let ny = game.observe(NY);
        assert_eq!(
            sf.field, ny.field,
            "Both seats must observe the identical public resolution sequence"
        );
        let reopened = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        assert_eq!(reopened.observe(SF).field, sf.field);

        let field = sf.field.as_ref().unwrap();
        assert_eq!(field.resolutions.len(), 1);
        let step: &PlayResolution = &field.resolutions[0];
        assert_eq!(step.occurrence, 1);
        assert_eq!(step.seat, NY);
        assert_eq!(step.diamonds, field.diamonds);

        let ResolutionKind::Hit { threat } = step.kind else {
            panic!("Expected resolved hit, got {:?}", step.kind);
        };
        if box_number == 1 {
            // Cancelled Single -> HomeRun survives: multiple scorers (2B runner + batter).
            assert_eq!(threat.hit, Hit::HomeRun);
            assert_eq!(threat.target.number, 2);
            assert_eq!(step.runs, 2);
            assert_eq!(
                step.advances,
                vec![
                    RunnerAdvance {
                        runner: second_runner,
                        from_base: Some(2),
                        to_base: None,
                    },
                    RunnerAdvance {
                        runner: threat.batter,
                        from_base: None,
                        to_base: None,
                    },
                ]
            );
        } else {
            // Cancelled HomeRun -> Single survives: existing Average runner on 2B gets +1 bonus
            // to score, while Average batter Mickey Maris takes only awarded 1B.
            assert_eq!(threat.hit, Hit::Single);
            assert_eq!(threat.target.number, 1);
            assert_eq!(step.runs, 1);
            assert_eq!(threat.batter.speed, RunnerSpeed::Average);
            assert_eq!(
                step.advances,
                vec![
                    RunnerAdvance {
                        runner: second_runner,
                        from_base: Some(2),
                        to_base: None,
                    },
                    RunnerAdvance {
                        runner: threat.batter,
                        from_base: None,
                        to_base: Some(1),
                    },
                ]
            );
        }
    }
}

#[test]
fn multi_box_wiffle_preserves_box_one_batter_advancing_again_on_box_three() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wiffle.json");
    let mut game = Game::open_glove_review(&path, GloveReview::Rulebook).unwrap();
    let before = game.observe(SF);
    let Some(Decision::Glove { targets }) = &before.decision else {
        panic!("Expected SF Glove decision on Wiffle");
    };
    game.submit(before.submission(Action::CancelHit {
        target: targets[1].target,
    }))
    .unwrap();

    let sf = game.observe(SF);
    let ny = game.observe(NY);
    assert_eq!(sf.field, ny.field);

    let field = sf.field.as_ref().unwrap();
    assert_eq!(field.resolutions.len(), 2);

    let box1 = &field.resolutions[0];
    let box3 = &field.resolutions[1];
    assert_eq!(box1.occurrence, 1);
    assert_eq!(box3.occurrence, 2);
    assert_eq!(box1.seat, NY);
    assert_eq!(box3.seat, NY);

    let ResolutionKind::Hit { threat: t1 } = box1.kind else {
        panic!("Expected box 1 hit");
    };
    let ResolutionKind::Hit { threat: t3 } = box3.kind else {
        panic!("Expected box 3 hit");
    };
    assert_eq!(t1.target.number, 1);
    assert_eq!(t3.target.number, 3);
    assert_eq!(t1.batter, t3.batter);
    let wiffle = t1.batter;

    // Box 1 places Wiffle on 1B.
    assert_eq!(
        box1.advances,
        vec![RunnerAdvance {
            runner: wiffle,
            from_base: None,
            to_base: Some(1),
        }]
    );
    assert_eq!(box1.diamonds[1].bases, [Some(wiffle), None, None]);

    // Box 3 advances the earlier box-1 runner from 1B -> 2B, then places the box-3 batter on 1B.
    assert_eq!(
        box3.advances,
        vec![
            RunnerAdvance {
                runner: wiffle,
                from_base: Some(1),
                to_base: Some(2),
            },
            RunnerAdvance {
                runner: wiffle,
                from_base: None,
                to_base: Some(1),
            },
        ]
    );
    assert_eq!(box3.diamonds[1].bases, [Some(wiffle), Some(wiffle), None]);
    assert_eq!(box3.diamonds, field.diamonds);
}

#[test]
fn immediate_hit_pick_off_removal_and_forced_walk_record_rules_consistent_advances() {
    // 1. Clutch immediate Double + surviving Triple in order (seed 3: SF 8, NY 60, SF 11).
    let dir = tempfile::tempdir().unwrap();
    let clutch_path = dir.path().join("clutch.json");
    let mut game = start_game_one(&clutch_path, 3);
    let sf_double = play_serial(&mut game, SF, 8);
    let ny_triple = play_serial(&mut game, NY, 60);
    let before_clutch = game.observe(SF).field.unwrap().resolutions.len();
    let sf_clutch = play_serial(&mut game, SF, 11);
    let after_clutch = game.observe(NY);
    let clutch_steps = &after_clutch.field.as_ref().unwrap().resolutions[before_clutch..];
    assert_eq!(clutch_steps.len(), 2);
    // Step 0: SF Clutch Immediate Double scores SF runner from 2B and puts SF batter on 2B.
    assert_eq!(clutch_steps[0].seat, SF);
    assert_eq!(
        clutch_steps[0].kind,
        ResolutionKind::ImmediateHit {
            card: sf_clutch,
            hit: Hit::Double,
            clutch: true,
        }
    );
    assert_eq!(clutch_steps[0].runs, 1);
    assert_eq!(clutch_steps[0].advances.len(), 2);
    assert_eq!(clutch_steps[0].advances[0].runner.card, sf_double);
    assert_eq!(clutch_steps[0].advances[0].from_base, Some(2));
    assert_eq!(clutch_steps[0].advances[0].to_base, None);
    assert_eq!(clutch_steps[0].advances[1].runner.card, sf_clutch);
    assert_eq!(clutch_steps[0].advances[1].from_base, None);
    assert_eq!(clutch_steps[0].advances[1].to_base, Some(2));
    // Step 1: NY surviving Triple puts NY batter on 3B.
    assert_eq!(clutch_steps[1].seat, NY);
    assert!(matches!(
        clutch_steps[1].kind,
        ResolutionKind::Hit { threat } if threat.target.card == ny_triple && threat.hit == Hit::Triple
    ));
    assert_eq!(clutch_steps[1].advances.len(), 1);
    assert_eq!(clutch_steps[1].advances[0].from_base, None);
    assert_eq!(clutch_steps[1].advances[0].to_base, Some(3));
    assert!(clutch_steps[1].occurrence > clutch_steps[0].occurrence);

    // 2. Pick Off removal followed by surviving hit (seed 11: SF 15, NY 52, SF 14, NY 47).
    let pickoff_path = dir.path().join("pickoff.json");
    let mut game = start_game_one(&pickoff_path, 11);
    play_serial(&mut game, SF, 15);
    play_serial(&mut game, NY, 52);
    play_serial(&mut game, SF, 14);
    play_serial(&mut game, NY, 47);
    let pending = game.observe(NY);
    assert!(matches!(
        pending.decision,
        Some(Decision::RemoveRunners {
            effect: RunnerRemoval::PickOff { count: 1 },
            ..
        })
    ));
    let before_removal = pending.field.as_ref().unwrap().resolutions.len();
    let removed_runner = pending.field.as_ref().unwrap().diamonds[0].bases[0].unwrap();
    game.submit(pending.submission(Action::RemoveRunners {
        bases: [true, false, false],
    }))
    .unwrap();
    let after_removal = game.observe(SF);
    let removal_steps = &after_removal.field.as_ref().unwrap().resolutions[before_removal..];
    assert!(removal_steps.len() >= 2);
    assert_eq!(removal_steps[0].seat, SF);
    assert_eq!(
        removal_steps[0].kind,
        ResolutionKind::RunnersRemoved {
            by: NY,
            effect: RunnerRemoval::PickOff { count: 1 },
        }
    );
    assert_eq!(removal_steps[0].removed, [Some(removed_runner), None, None]);
    assert!(removal_steps[0].advances.is_empty());
    assert!(removal_steps[0].diamonds[0].bases[0].is_none());
    // Surviving SF hit resolves AFTER removal so removed 1B runner never advances.
    assert!(
        removal_steps[1]
            .advances
            .iter()
            .all(|a| a.from_base != Some(1)),
        "Removed 1B runner must not appear in subsequent hit advances: {:?}",
        removal_steps[1].advances
    );

    // 3. Forced Walk (ST-006 Walk changes NY's 1B/1B to two Walks while unforced 3B stays put).
    let mut found_walk = false;
    for seed in 1..200_u64 {
        let p = dir.path().join(format!("walk-{seed}.json"));
        let mut g = start_game_one(&p, seed);
        let sf_hand = g.observe(SF).rosters[0].hand.clone().unwrap();
        let ny_hand = g.observe(NY).rosters[1].hand.clone().unwrap();
        let has = |hand: &[baseball_highlights_unfolded::Card], serial| {
            hand.iter().any(|c| c.identity.serial() == serial)
        };
        // NY 60 (Triple -> 3B), SF 4 (Single, resolves NY 60 -> NY on 3B), NY 54 (1B/1B), SF 6 (Walk).
        if has(&sf_hand, 8)
            && has(&sf_hand, 4)
            && has(&sf_hand, 6)
            && has(&ny_hand, 60)
            && has(&ny_hand, 54)
        {
            play_serial(&mut g, SF, 8); // SF threatens Double
            play_serial(&mut g, NY, 60); // Resolves SF Double; NY threatens Triple
            play_serial(&mut g, SF, 4); // Resolves NY Triple -> NY runner on 3B!
            assert!(g.observe(NY).field.unwrap().diamonds[1].bases[2].is_some());
            assert!(g.observe(NY).field.unwrap().diamonds[1].bases[0].is_none());
            assert!(g.observe(NY).field.unwrap().diamonds[1].bases[1].is_none());

            play_serial(&mut g, NY, 54); // Resolves SF Single; NY threatens 1B, 1B
            let before_walk = g.observe(SF).field.unwrap().resolutions.len();
            play_serial(&mut g, SF, 6); // SF Walk turns both NY singles into Walks!
            let after_walk = g.observe(NY);
            let walk_steps = &after_walk.field.as_ref().unwrap().resolutions[before_walk..];
            assert_eq!(walk_steps.len(), 2, "Both boxes become Walks");

            // Box 1: 3B occupied, 1B/2B empty -> ONLY batter walks to 1B; 3B stays put!
            assert!(matches!(
                walk_steps[0].kind,
                ResolutionKind::Hit { threat } if threat.hit == Hit::Walk
            ));
            assert_eq!(walk_steps[0].runs, 0);
            assert_eq!(walk_steps[0].advances.len(), 1);
            assert_eq!(walk_steps[0].advances[0].from_base, None);
            assert_eq!(walk_steps[0].advances[0].to_base, Some(1));

            // Box 2: 1B & 3B occupied, 2B empty -> batter -> 1B, 1B -> 2B; 3B STILL unforced!
            assert!(matches!(
                walk_steps[1].kind,
                ResolutionKind::Hit { threat } if threat.hit == Hit::Walk
            ));
            assert_eq!(walk_steps[1].runs, 0);
            assert_eq!(walk_steps[1].advances.len(), 2);
            assert!(
                walk_steps[1]
                    .advances
                    .iter()
                    .all(|a| a.from_base != Some(3) && a.to_base.is_some()),
                "Unforced 3B runner must not advance or score on walk: {:?}",
                walk_steps[1].advances
            );
            assert!(
                after_walk.field.as_ref().unwrap().diamonds[1]
                    .bases
                    .iter()
                    .all(Option::is_some),
                "Bases loaded after two walks with 3B already occupied"
            );
            found_walk = true;
            break;
        }
    }
    assert!(
        found_walk,
        "Must exercise real Walk scenario with unforced 3B"
    );
}

#[test]
fn fast_existing_runner_takes_speed_bonus_while_fast_batter_takes_only_awarded_base() {
    // Sign FA-063 Ichiro Matsui (Fast, 1B / 1B) in the Buy Round, enter Game 2, and resolve
    // both boxes: box 1 places Fast batter Ichiro on 1B (NOT 2B); box 2 advances existing Fast
    // runner Ichiro from 1B -> 3B (+1 speed bonus) while placing box 2 Fast batter Ichiro on 1B.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fast-batter.json");
    let mut game = Game::open(&path).unwrap();
    // SF chooses SF to buy first (SF has $6, FA-063 Ichiro costs $6).
    let order = game.observe(SF);
    game.submit(order.submission(Action::ChooseOrder { first: SF }))
        .unwrap();
    let shop = game.observe(SF);
    let ichiro = shop
        .offers
        .iter()
        .flatten()
        .find(|offer| offer.player.card.identity.serial() == 63)
        .expect("FA-063 Ichiro Matsui is in the opening Buy Row");
    assert_eq!(ichiro.player.speed, "Fast");
    game.submit(shop.submission(Action::Sign {
        slot: ichiro.slot,
        card: ichiro.player.card,
    }))
    .unwrap();
    let demote = game.observe(SF);
    let Some(Decision::Demote { eligible }) = &demote.decision else {
        panic!("Expected SF demotion");
    };
    game.submit(demote.submission(Action::Demote { card: eligible[0] }))
        .unwrap();
    let sf_pass = game.observe(SF);
    game.submit(sf_pass.submission(Action::Pass)).unwrap();
    let ny_pass = game.observe(NY);
    game.submit(ny_pass.submission(Action::Pass)).unwrap();
    let starter = game.observe(SF).acting_manager.unwrap();
    let start = game.observe(starter);
    game.submit(start.submission(Action::StartGame)).unwrap();

    // Game 2: SF (Visitor) drew Ichiro from top of Lineup into its opening 6-card hand!
    let sf_open = game.observe(SF);
    let Some(Decision::PlayCard { hand, .. }) = &sf_open.decision else {
        panic!("Expected SF opening hand in Game 2");
    };
    let ichiro_card = hand
        .iter()
        .find(|p| p.card.identity.serial() == 63)
        .expect("Signed Ichiro is on top of Lineup and dealt into Game 2 opening hand")
        .card;
    game.submit(sf_open.submission(Action::PlayCard { card: ichiro_card }))
        .unwrap();

    // NY responds with a non-Glove, non-Fastball, non-Walk card so both of Ichiro's 1B boxes resolve.
    let ny_open = game.observe(NY);
    let Some(Decision::PlayCard { hand: ny_hand, .. }) = &ny_open.decision else {
        panic!("Expected NY hand in Game 2");
    };
    let ny_reply = ny_hand
        .iter()
        .find(|p| p.immediate_action.is_empty())
        .expect("NY holds at least one vanilla starter without defensive immediate action")
        .card;
    let before = ny_open.field.as_ref().unwrap().resolutions.len();
    game.submit(ny_open.submission(Action::PlayCard { card: ny_reply }))
        .unwrap();

    let after = game.observe(SF);
    let steps = &after.field.as_ref().unwrap().resolutions[before..];
    assert_eq!(steps.len(), 2, "Both of Ichiro's Single boxes resolve");

    // Box 1: Fast batter Ichiro takes ONLY awarded 1B (no speed bonus as batter).
    assert_eq!(steps[0].seat, SF);
    assert_eq!(
        steps[0].advances,
        vec![RunnerAdvance {
            runner: baseball_highlights_unfolded::Runner {
                card: ichiro_card,
                speed: RunnerSpeed::Fast,
            },
            from_base: None,
            to_base: Some(1),
        }]
    );

    // Box 2: Existing Fast runner on 1B gets +1 speed bonus (1B -> 3B), while Fast batter takes 1B!
    assert_eq!(steps[1].seat, SF);
    assert_eq!(
        steps[1].advances,
        vec![
            RunnerAdvance {
                runner: baseball_highlights_unfolded::Runner {
                    card: ichiro_card,
                    speed: RunnerSpeed::Fast,
                },
                from_base: Some(1),
                to_base: Some(3),
            },
            RunnerAdvance {
                runner: baseball_highlights_unfolded::Runner {
                    card: ichiro_card,
                    speed: RunnerSpeed::Fast,
                },
                from_base: None,
                to_base: Some(1),
            },
        ]
    );
    assert_eq!(
        after.field.as_ref().unwrap().diamonds[0]
            .bases
            .map(|r| r.map(|r| r.card)),
        [Some(ichiro_card), None, Some(ichiro_card)]
    );
}
