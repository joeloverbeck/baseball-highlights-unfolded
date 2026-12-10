use super::*;
use crate::tabletop::{
    card_focus::{self, Interaction, Source},
    controls::{self, Control, Input},
    test_support,
};
use baseball_highlights_unfolded::{
    Action, Decision, OnDeckDestination, Seat::NewYork as NY, Seat::SanFrancisco as SF,
};
use bevy::input::keyboard::Key;
use std::{fs, path::Path};

fn held(view: &Observation, serial: u8) -> Card {
    view.rosters
        .iter()
        .find_map(|club| club.hand.as_ref())
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap()
}

fn play(game: &mut Game, seat: Seat, serial: u8, source: Option<ResponseSource>) {
    let view = game.observe(seat);
    let card = held(&view, serial);
    let action = match source {
        None => Action::PlayCard { card },
        Some(source) => Action::PinchHit { card, source },
    };
    game.submit(view.submission(action)).unwrap();
}

fn before_extra_refill(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let visitor = game.observe(SF);
    game.submit(visitor.submission(Action::SetOnDeck {
        card: held(&visitor, 11),
    }))
    .unwrap();
    game.submit(game.observe(NY).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            play(&mut game, seat, serial, None);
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
    play(&mut game, SF, 15, None);
    play(&mut game, NY, 59, Some(ResponseSource::Lineup));
    game.submit(game.observe(NY).submission(Action::RemoveRunners {
        bases: [false, true, false],
    }))
    .unwrap();
    for (sf, ny) in [(9, 57), (13, 51), (8, 55), (14, 49)] {
        play(
            &mut game,
            SF,
            sf,
            (sf == 14).then_some(ResponseSource::Lineup),
        );
        play(&mut game, NY, ny, None);
    }
    play(&mut game, SF, 1, None);
    game
}

#[test]
fn both_seats_can_select_the_new_private_hand_during_recycle() {
    let dir = tempfile::tempdir().unwrap();
    for (seat, serial) in [(SF, 6), (NY, 59)] {
        let path = dir.path().join(format!("{}.json", seat.abbreviation()));
        let mut game = before_extra_refill(&path);
        let playback = Playback::new(&game, seat);
        play(&mut game, NY, 58, Some(ResponseSource::Lineup));
        let view = game.observe(seat);
        let card = held(&view, serial);
        let bytes = fs::read(&path).unwrap();
        // The real board needs handles for the private hand and last public pair.
        let faces = view
            .rosters
            .iter()
            .filter_map(|club| club.hand.as_ref())
            .flatten()
            .copied()
            .chain(
                view.events
                    .iter()
                    .rev()
                    .find_map(|event| match event {
                        Event::ExtraPairRevealed { cards } => Some(*cards),
                        _ => None,
                    })
                    .unwrap(),
            )
            .map(|card| card.identity)
            .collect::<Vec<_>>();
        let (mut app, window) = test_support::tabletop(game, seat, faces);
        app.insert_resource(playback)
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<ActionRequest>()
            .add_systems(
                Update,
                (advance, controls::draw, card_focus::interact).chain(),
            );
        app.update();
        assert_eq!(app.world().resource::<Playback>().title(), Some(EXTRA_DRAW));
        let world = app.world_mut();
        let region = world
            .query::<&Control>()
            .iter(world)
            .find_map(|control| match control.input {
                Input::SelectOpeningCard(region)
                    if matches!(region.target.source, Source::Hand(_, held) if held == card) => Some(region),
                _ => None,
            })
            .expect("the recycled hand offers a selectable face during motion");
        world.resource_mut::<Interaction>().focus_accessible(region);
        test_support::press(&mut app, window, KeyCode::Enter, Key::Enter);
        app.update();
        assert_eq!(
            app.world().resource::<Interface>().opening_card,
            Some(region.target)
        );
        app.update();
        assert!(app.world().resource::<Playback>().title().is_none());
        let world = app.world_mut();
        assert!(world.query::<&Control>().iter(world).any(|control| {
            matches!(&control.input, Input::Submit(choice) if choice.action == Action::PlayCard { card })
        }));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn joint_reveal_recycles_blind_pinch_hit_before_refilling_the_hand() {
    let dir = tempfile::tempdir().unwrap();
    let game = Game::open_game_one(dir.path().join("playback.json"), Some(61)).unwrap();
    let sf = game.observe(SF);
    let ny = game.observe(NY);
    let pinch_hit = Event::PinchHit {
        seat: SF,
        source: ResponseSource::Lineup,
        outgoing: sf.rosters[0].hand.as_ref().unwrap()[0],
        recycled: 2,
    };
    assert!(extra_draws(&sf, &[pinch_hit]).is_none());

    // Exercise the presentation boundary for a revision containing both draws.
    let events = [
        pinch_hit,
        Event::ExtraPairRevealed {
            cards: [
                sf.rosters[0].hand.as_ref().unwrap()[1],
                ny.rosters[1].hand.as_ref().unwrap()[0],
            ],
        },
        Event::ExtraLineupRecycled {
            seat: SF,
            from: ExtraRecycleSource::PlayedExtraCards,
            count: 6,
            drawn: 1,
        },
    ];
    for view in [&sf, &ny] {
        let sequence = extra_draws(view, &events).expect("the joint reveal starts the shuffle");
        let labels = sequence
            .beats
            .phases()
            .map(|(beat, _)| beat.label.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            [
                "SF Dugout to Lineup / 2",
                "SF Lineup 2",
                "SF Lineup 1 / Draw one",
                "SF Lineup 0 / Draw one",
                "SF played extras to Lineup / 6",
                "SF Lineup 6",
                "SF Lineup 5 / Draw one",
                "SF Lineup 4 / Draw one",
            ]
        );
    }
}

#[test]
fn packet_faces_follow_their_scaled_and_rolled_bodies() {
    let split = |beat: &mut Beat| beat.shuffle(13, DRAW);
    let carry = |beat: &mut Beat| {
        beat.carry(1, DRAW, LINEUP);
        beat.carry(2, DISCARD, LINEUP);
    };
    let cases: [(_, fn(&mut Beat), _, _); 3] = [
        (1.3 + SETTLE, split, 0.4, false),
        (COLLECT, carry, COLLECT / 2., true),
        (1.3 + SETTLE, split, 1.3, false),
    ];
    for (seconds, add_packets, elapsed, rolled) in cases {
        let dir = tempfile::tempdir().unwrap();
        let game = Game::open_game_one(dir.path().join("packets.json"), Some(0)).unwrap();
        let (mut app, _) = test_support::tabletop(game, SF, []);
        let mut beat = Beat::new(seconds, String::new());
        add_packets(&mut beat);
        let count = beat.stacks.len();
        app.insert_resource(Playback {
            revision: 0,
            events: 0,
            field: None,
            sequence: Some(Sequence::new("Packets", vec![beat])),
        })
        .add_plugins(bevy::transform::TransformPlugin)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<StandardMaterial>>()
        .add_systems(Startup, setup)
        .add_systems(Update, (draw, animate).chain());
        app.update();
        app.world_mut()
            .resource_mut::<Playback>()
            .sequence
            .as_mut()
            .unwrap()
            .beats
            .advance(elapsed);
        app.update();

        let world = app.world_mut();
        let mut packets = world.query::<(&Stack, &Transform, &Children)>();
        let prints = world.resource::<Prints3d>();
        assert_eq!(packets.iter(world).count(), count);
        for (stack, parent, children) in packets.iter(world) {
            assert_eq!(parent.scale, Vec3::splat(9.));
            if rolled {
                assert!((parent.rotation * Vec3::Y).x.abs() > 0.2);
            }
            // Golden local heights from the original Baseball packet adapter.
            let (body_y, back_y) = match stack.count {
                1 => (0.011, 0.023),
                2 => (0.022, 0.045),
                _ => panic!("unexpected packet size {}", stack.count),
            };
            assert_eq!(children.len(), 2);
            for (material, y) in [(&prints.paper, body_y), (&prints.back, back_y)] {
                let child = children
                    .iter()
                    .find(|&child| {
                        world
                            .get::<MeshMaterial3d<StandardMaterial>>(child)
                            .is_some_and(|mesh| &mesh.0 == material)
                    })
                    .expect("the packet has both paper and printed back");
                let local = world.get::<Transform>(child).unwrap();
                assert!(local.translation.abs_diff_eq(Vec3::Y * y, 1e-6));
                assert_eq!(local.rotation, Quat::IDENTITY);
                assert_eq!(local.scale, Vec3::ONE);
                let global = world.get::<GlobalTransform>(child).unwrap();
                let expected = parent.translation + parent.rotation * Vec3::Y * (9. * y);
                assert!(global.translation().abs_diff_eq(expected, 1e-5));
            }
        }
    }
}

fn finish_seed_61_earned_buy_round(path: &Path) -> Game {
    let mut game = before_extra_refill(path);
    play(&mut game, NY, 58, Some(ResponseSource::Lineup));
    play(&mut game, SF, 6, Some(ResponseSource::OnDeck));
    play(&mut game, NY, 59, None);
    for (sf, ny) in [
        (12, 58),
        (14, 60),
        (13, 49),
        (9, 57),
        (8, 46),
        (1, 60),
        (15, 58),
    ] {
        play(&mut game, SF, sf, None);
        play(&mut game, NY, ny, None);
    }
    game.submit(game.observe(SF).submission(Action::OpenBuyRound))
        .unwrap();
    game.submit(
        game.observe(SF)
            .submission(Action::ChooseOrder { first: SF }),
    )
    .unwrap();
    for seat in [SF, NY] {
        let shopping = game.observe(seat);
        let offer = shopping.offers[4].as_ref().unwrap();
        game.submit(shopping.submission(Action::Sign {
            slot: 5,
            card: offer.player.card,
        }))
        .unwrap();
        let pending = game.observe(seat);
        let Some(Decision::Demote { eligible }) = &pending.decision else {
            panic!("signing owes one demotion");
        };
        game.submit(pending.submission(Action::Demote {
            card: *eligible.last().unwrap(),
        }))
        .unwrap();
        game.submit(game.observe(seat).submission(Action::Pass))
            .unwrap();
    }
    game
}

fn finish_seed_53_earned_buy_round(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(53)).unwrap();
    for seat in [SF, NY] {
        game.submit(game.observe(seat).submission(Action::KeepSix))
            .unwrap();
    }
    for (ny, sf) in [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)] {
        for (seat, serial) in [(NY, ny), (SF, sf)] {
            play(&mut game, seat, serial, None);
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
    game.submit(
        game.observe(SF)
            .submission(Action::ChooseOrder { first: NY }),
    )
    .unwrap();
    for _ in 0..2 {
        let shopping = game.observe(NY);
        let offer = shopping.offers[4].as_ref().unwrap();
        game.submit(shopping.submission(Action::Sign {
            slot: 5,
            card: offer.player.card,
        }))
        .unwrap();
        let pending = game.observe(NY);
        let Some(Decision::Demote { eligible }) = &pending.decision else {
            panic!("signing owes one demotion");
        };
        game.submit(pending.submission(Action::Demote {
            card: *eligible.last().unwrap(),
        }))
        .unwrap();
    }
    game.submit(game.observe(NY).submission(Action::Pass))
        .unwrap();
    game.submit(game.observe(SF).submission(Action::Pass))
        .unwrap();
    game
}

fn finish_seed_61_six_card_lineups(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let visitor = game.observe(SF);
    game.submit(visitor.submission(Action::SetOnDeck {
        card: held(&visitor, 11),
    }))
    .unwrap();
    game.submit(game.observe(NY).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            play(&mut game, seat, serial, None);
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
        play(&mut game, SF, sf, None);
        play(&mut game, NY, ny, None);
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
    game
}

fn seat_faces(view: &Observation) -> Vec<baseball_highlights_unfolded::CardId> {
    view.rosters
        .iter()
        .filter_map(|club| club.hand.as_ref())
        .flatten()
        .map(|card| card.identity)
        .chain(
            view.offers
                .iter()
                .flatten()
                .map(|offer| offer.player.card.identity),
        )
        .collect()
}

fn board_texts(world: &mut World) -> Vec<String> {
    world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect()
}

#[test]
fn game_two_start_plays_face_down_recycle_only_when_draw_requires_one_and_skips_to_settled_desk() {
    let dir = tempfile::tempdir().unwrap();

    // Seed 61 requires a face-down Dugout recycle for both short Lineups.
    let path_61 = dir.path().join("seed-61.json");
    let mut game = finish_seed_61_earned_buy_round(&path_61);
    let playback = Playback::new(&game, NY);
    game.submit(game.observe(NY).submission(Action::StartGame))
        .unwrap();
    let bytes = fs::read(&path_61).unwrap();
    let view = game.observe(NY);
    let (mut app, _) = test_support::tabletop(game, NY, seat_faces(&view));
    app.insert_resource(playback)
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<ActionRequest>()
        .add_systems(Update, (advance, controls::draw, status).chain());
    app.update();

    assert!(crate::tabletop::field::opening::on_opening_screen(&view));
    assert_eq!(
        app.world().resource::<Playback>().title(),
        Some("Lineup recycle")
    );
    let labels: Vec<_> = app
        .world()
        .resource::<Playback>()
        .sequence
        .as_ref()
        .unwrap()
        .beats
        .phases()
        .map(|(beat, _)| beat.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "SF Lineup 0 / Draw one",
            "SF Dugout to Lineup / 14",
            "SF Lineup 14",
            "SF Lineup 13 / Draw one",
            "SF Lineup 12 / Draw one",
            "SF Lineup 11 / Draw one",
            "SF Lineup 10 / Draw one",
            "SF Lineup 9 / Draw one",
            "NY Lineup 3 / Draw one",
            "NY Lineup 2 / Draw one",
            "NY Lineup 1 / Draw one",
            "NY Lineup 0 / Draw one",
            "NY Dugout to Lineup / 11",
            "NY Lineup 11",
            "NY Lineup 10 / Draw one",
            "NY Lineup 9 / Draw one",
        ]
    );
    let texts = board_texts(app.world_mut());
    assert!(texts.iter().any(|text| text == "EXPERT / GAME 2"));
    assert!(texts.iter().any(|text| text == "Lineup recycle"));
    assert!(texts.iter().any(|text| text == "Skip / Space"));

    // Pressing Space skips the recycle and settles the Game 2 opening desk without changing the save.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Space);
    app.update();
    assert!(app.world().resource::<Playback>().title().is_none());
    let texts = board_texts(app.world_mut());
    assert!(texts.iter().any(|text| text == "EXPERT / GAME 2"));
    assert!(!texts.iter().any(|text| text == "Lineup recycle"));
    assert_eq!(fs::read(&path_61).unwrap(), bytes);

    // Seed 53 supplies both 6-card deals from existing Lineups -> no face-down recycle.
    let path_53 = dir.path().join("seed-53.json");
    let mut game = finish_seed_53_earned_buy_round(&path_53);
    let playback = Playback::new(&game, SF);
    game.submit(game.observe(SF).submission(Action::StartGame))
        .unwrap();
    let view = game.observe(SF);
    let (mut app, _) = test_support::tabletop(game, SF, seat_faces(&view));
    app.insert_resource(playback)
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<ActionRequest>()
        .add_systems(Update, (advance, controls::draw, status).chain());
    app.update();

    assert!(crate::tabletop::field::opening::on_opening_screen(&view));
    assert!(app.world().resource::<Playback>().title().is_none());
    let texts = board_texts(app.world_mut());
    assert!(texts.iter().any(|text| text == "EXPERT / GAME 2"));
    assert!(!texts.iter().any(|text| text == "Lineup recycle"));
}

#[test]
fn on_deck_replacement_plays_recycle_only_when_sixth_card_emptied_the_lineup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("six-card-lineup.json");
    let mut game = finish_seed_61_six_card_lineups(&path);
    let playback = Playback::new(&game, NY);

    // StartGame consumes all 6 cards from both 6-card Lineups without shuffling.
    game.submit(game.observe(NY).submission(Action::StartGame))
        .unwrap();
    let view = game.observe(NY);
    let (mut app, _) = test_support::tabletop(game, NY, seat_faces(&view));
    app.insert_resource(playback)
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<ActionRequest>()
        .add_systems(Update, (advance, controls::draw, status).chain());
    app.update();
    assert!(app.world().resource::<Playback>().title().is_none());

    // SF keeps six -> still no shuffle.
    {
        let mut session = app.world_mut().resource_mut::<Session>();
        let sf = session.game.observe(SF);
        session.game.submit(sf.submission(Action::KeepSix)).unwrap();
    }
    app.update();
    assert!(app.world().resource::<Playback>().title().is_none());

    // NY sets a card On Deck -> triggers the first shuffle of NY's 9-card Dugout.
    {
        let mut session = app.world_mut().resource_mut::<Session>();
        let ny = session.game.observe(NY);
        let reserved = ny.rosters[1].hand.as_ref().unwrap()[0];
        session
            .game
            .submit(ny.submission(Action::SetOnDeck { card: reserved }))
            .unwrap();
    }
    let after = app.world().resource::<Session>().game.observe(NY);
    let new_face = after.rosters[1].hand.as_ref().unwrap()[0].identity;
    let dummy_handle = app.world().resource::<Prints>().back.clone();
    app.world_mut()
        .resource_mut::<Prints>()
        .faces
        .entry(new_face)
        .or_insert(dummy_handle);
    app.update();

    assert_eq!(
        app.world().resource::<Playback>().title(),
        Some("Lineup recycle")
    );
    let labels: Vec<_> = app
        .world()
        .resource::<Playback>()
        .sequence
        .as_ref()
        .unwrap()
        .beats
        .phases()
        .map(|(beat, _)| beat.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "NY Dugout to Lineup / 9",
            "NY Lineup 9",
            "NY Lineup 8 / Draw one",
        ]
    );
    // Space skips cleanly to the settled board.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Space);
    app.update();
    assert!(app.world().resource::<Playback>().title().is_none());
}

#[test]
fn game_two_extra_inning_refill_plays_extra_draw_recycle_and_skips_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-53-g2-extra-shuffle.json");
    let mut game = Game::open_game_one(&path, Some(53)).unwrap();
    for seat in [SF, NY] {
        game.submit(game.observe(seat).submission(Action::KeepSix))
            .unwrap();
    }
    for (ny, sf) in [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)] {
        for (seat, serial) in [(NY, ny), (SF, sf)] {
            play(&mut game, seat, serial, None);
            if let Some(Decision::Glove { targets }) = game.observe(seat).decision {
                game.submit(game.observe(seat).submission(Action::CancelHit {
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
    game.submit(
        game.observe(SF)
            .submission(Action::ChooseOrder { first: NY }),
    )
    .unwrap();
    for (seat, slot) in [(NY, 3u8), (SF, 2u8)] {
        let card = game.observe(seat).offers[usize::from(slot - 1)]
            .as_ref()
            .unwrap()
            .player
            .card;
        game.submit(game.observe(seat).submission(Action::Sign { slot, card }))
            .unwrap();
        let Some(Decision::Demote { eligible }) = game.observe(seat).decision else {
            panic!("demotion pending");
        };
        game.submit(game.observe(seat).submission(Action::Demote {
            card: *eligible.last().unwrap(),
        }))
        .unwrap();
        game.submit(game.observe(seat).submission(Action::Pass))
            .unwrap();
    }
    game.submit(game.observe(SF).submission(Action::StartGame))
        .unwrap();
    for seat in [SF, NY] {
        game.submit(game.observe(seat).submission(Action::KeepSix))
            .unwrap();
    }
    for (sf, ny) in [(2, 51), (13, 46), (9, 56), (10, 54), (15, 67), (64, 60)] {
        play(&mut game, SF, sf, None);
        play(&mut game, NY, ny, None);
        if let Some(Decision::Glove { targets }) = game.observe(NY).decision {
            game.submit(game.observe(NY).submission(Action::CancelHit {
                target: targets[0].target,
            }))
            .unwrap();
        }
    }
    game.submit(game.observe(SF).submission(Action::DeclineVisitorSave))
        .unwrap();
    play(&mut game, SF, 11, None);
    play(&mut game, NY, 47, None);
    game.submit(game.observe(NY).submission(Action::RemoveRunners {
        bases: [false, true, false],
    }))
    .unwrap();
    play(&mut game, SF, 6, None);
    play(&mut game, NY, 57, None);
    play(&mut game, SF, 8, None);

    // Take Playback snapshot right before NY commits Pair 3 (which ends 7-7 and recycles both Dugouts).
    let playback = Playback::new(&game, NY);
    play(&mut game, NY, 48, None);
    let bytes = fs::read(&path).unwrap();
    let view = game.observe(NY);
    let mut faces = seat_faces(&view);
    faces.extend(
        view.rosters
            .iter()
            .flat_map(|club| club.in_play.iter().map(|player| player.card.identity)),
    );
    let (mut app, _) = test_support::tabletop(game, NY, faces);
    app.insert_resource(playback)
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<ActionRequest>()
        .add_systems(Update, (advance, controls::draw, status).chain());
    app.update();

    assert_eq!(app.world().resource::<Playback>().title(), Some(EXTRA_DRAW));
    let labels: Vec<_> = app
        .world()
        .resource::<Playback>()
        .sequence
        .as_ref()
        .unwrap()
        .beats
        .phases()
        .map(|(beat, _)| beat.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "SF Lineup 0 / Draw one",
            "SF Dugout to Lineup / 5",
            "SF Lineup 5",
            "SF Lineup 4 / Draw one",
            "SF Lineup 3 / Draw one",
            "NY Lineup 0 / Draw one",
            "NY Dugout to Lineup / 5",
            "NY Lineup 5",
            "NY Lineup 4 / Draw one",
            "NY Lineup 3 / Draw one",
        ]
    );
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Space);
    app.update();
    assert!(app.world().resource::<Playback>().title().is_none());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}
