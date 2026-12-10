use baseball_highlights_unfolded::{
    Action, Card, Decision, Event, ExtraRecycleSource, Game, GameOneEnd, GameResult, Observation,
    PinchHitSource, Player, Refusal, ResponseSource, ResponseSources, RunnerRemoval, Seat,
    Standing,
};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

fn saved_position(path: &Path) -> Value {
    let (_, payload) = unfolded_record_replacement::save::unseal(&fs::read(path).unwrap()).unwrap();
    payload["position"].clone()
}

fn cards(zone: &Value) -> Vec<Card> {
    serde_json::from_value(zone.clone()).unwrap()
}

fn assert_complete_inventory(position: &Value) {
    let mut instances = BTreeSet::new();
    for index in 0..2 {
        let club = &position["clubs"][index];
        let mut active = 0usize;
        for zone in ["lineup", "dugout", "in_play", "hand"] {
            let group = cards(&club[zone]);
            active += group.len();
            for card in group {
                assert!(
                    instances.insert(card.instance),
                    "duplicate physical instance {} in club {index} {zone}",
                    card.instance
                );
            }
        }
        if !club["on_deck"].is_null() {
            let card: Card = serde_json::from_value(club["on_deck"].clone()).unwrap();
            active += 1;
            assert!(
                instances.insert(card.instance),
                "duplicate physical instance {} in club {index} on_deck",
                card.instance
            );
        }
        let minors = cards(&club["minor_leagues"]);
        for card in &minors {
            assert!(
                instances.insert(card.instance),
                "duplicate physical instance {} in club {index} minor_leagues",
                card.instance
            );
        }
        assert_eq!(active, 15, "club {index} must conserve 15 active players");
        assert_eq!(
            active + minors.len(),
            16,
            "club {index} must conserve 15 active + 1 demoted starter"
        );
    }
    for zone in ["row", "free_agent_deck"] {
        for card in cards(&position[zone]) {
            assert!(
                instances.insert(card.instance),
                "duplicate physical instance {} in {zone}",
                card.instance
            );
        }
    }
    assert_eq!(
        instances.len(),
        90,
        "all 90 physical series card instances (30 starters + 60 Free Agents) must be conserved across every zone"
    );
}

fn held_card(view: &Observation, seat: Seat, serial: u8) -> Card {
    view.rosters[usize::from(seat == NY)]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap_or_else(|| panic!("seat {seat:?} did not hold serial {serial}"))
}

fn hand_serials(view: &Observation, seat: Seat) -> Vec<u8> {
    view.rosters[usize::from(seat == NY)]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .map(|card| card.identity.serial())
        .collect()
}

fn scores(view: &Observation) -> [u16; 2] {
    view.field.as_ref().unwrap().diamonds.map(|d| d.score)
}

/// The series continues after Game 2: any On Deck placement, then the winner opens the
/// next Buy Round.
fn assert_series_continues(view: &Observation, winner: Seat) {
    assert!(!view.series_over);
    if view.rosters.iter().any(|roster| roster.on_deck_count > 0) {
        assert!(matches!(
            view.decision,
            None | Some(Decision::PlaceOnDeck { .. })
        ));
    } else {
        assert_eq!(view.acting_manager, Some(winner));
        assert_eq!(
            view.decision,
            (view.seat == winner).then_some(Decision::OpenBuyRound)
        );
    }
}

fn submit(game: &mut Game, seat: Seat, action: Action) {
    game.submit(game.observe(seat).submission(action)).unwrap();
}

fn play_card(game: &mut Game, seat: Seat, serial: u8) {
    let view = game.observe(seat);
    let card = held_card(&view, seat, serial);
    game.submit(view.submission(Action::PlayCard { card }))
        .unwrap();
}

fn extra_play(game: &mut Game, seat: Seat, serial: u8, source: Option<PinchHitSource>) {
    let view = game.observe(seat);
    let card = held_card(&view, seat, serial);
    let action = match source {
        None => Action::PlayCard { card },
        Some(source) => Action::PinchHit { card, source },
    };
    game.submit(view.submission(action)).unwrap();
}

fn active_roster_revenue_cap(position: &Value, club_index: usize) -> u8 {
    let club = &position["clubs"][club_index];
    let mut total = 0u8;
    for zone in ["lineup", "dugout", "in_play", "hand"] {
        for card in cards(&club[zone]) {
            total += Player::describe(card).unwrap().revenue;
        }
    }
    if !club["on_deck"].is_null() {
        let card: Card = serde_json::from_value(club["on_deck"].clone()).unwrap();
        total += Player::describe(card).unwrap().revenue;
    }
    total
}

/// Seed 61 through Game 1 extra innings (SF 16-14 NY), earned Buy Round
/// (SF signs FA-068 Babe Bench, NY signs FA-096 Wiffle), short-Lineup Game 2 deal
/// (home = SF, Visitor = NY), and 6 Game 2 regulation pairs + NY's On Deck Visitor Save
/// to reach a genuine 4-4 tie carrying real runners on both diamonds.
fn seed_61_game_two_regulation_tie(path: &Path) -> Game {
    use PinchHitSource::{Lineup, OnDeck};

    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let visitor = game.observe(SF);
    let reserved = held_card(&visitor, SF, 11);
    submit(&mut game, SF, Action::SetOnDeck { card: reserved });
    submit(&mut game, NY, Action::KeepSix);
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            play_card(&mut game, seat, serial);
            let view = game.observe(seat);
            match &view.decision {
                Some(Decision::Glove { targets }) => submit(
                    &mut game,
                    seat,
                    Action::CancelHit {
                        target: targets[0].target,
                    },
                ),
                Some(Decision::RemoveRunners { .. }) => {
                    submit(&mut game, seat, Action::RemoveRunners { bases: [false; 3] });
                }
                _ => {}
            }
        }
    }
    submit(&mut game, SF, Action::DeclineVisitorSave);

    let play_pair = |game: &mut Game, (sf, sf_ph), (ny, ny_ph)| {
        extra_play(game, SF, sf, sf_ph);
        extra_play(game, NY, ny, ny_ph);
    };
    play_pair(&mut game, (15, None), (59, Some(Lineup)));
    submit(
        &mut game,
        NY,
        Action::RemoveRunners {
            bases: [false, true, false],
        },
    );
    for (sf, ny) in [(9, 57), (13, 51), (8, 55)] {
        play_pair(&mut game, (sf, None), (ny, None));
    }
    play_pair(&mut game, (14, Some(Lineup)), (49, None));
    play_pair(&mut game, (1, None), (58, Some(Lineup)));
    play_pair(&mut game, (6, Some(OnDeck)), (59, None));
    play_pair(&mut game, (12, None), (58, None));
    play_pair(&mut game, (14, None), (60, None));
    for (sf, ny) in [(13, 49), (9, 57), (8, 46), (1, 60), (15, 58)] {
        play_pair(&mut game, (sf, None), (ny, None));
    }

    submit(&mut game, SF, Action::OpenBuyRound);
    submit(&mut game, SF, Action::ChooseOrder { first: SF });
    for (seat, expected_signing) in [(SF, 68), (NY, 96)] {
        let offer = game.observe(seat).offers[5].as_ref().unwrap().player.card;
        assert_eq!(offer.identity.serial(), expected_signing);
        submit(
            &mut game,
            seat,
            Action::Sign {
                slot: 6,
                card: offer,
            },
        );
        let Some(Decision::Demote { eligible }) = game.observe(seat).decision else {
            panic!("signing must require a demotion");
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
    submit(&mut game, NY, Action::StartGame);

    let sf_od = held_card(&game.observe(SF), SF, 3);
    submit(&mut game, SF, Action::SetOnDeck { card: sf_od });
    let ny_od = held_card(&game.observe(NY), NY, 50);
    submit(&mut game, NY, Action::SetOnDeck { card: ny_od });

    // 6 regulation pairs featuring both acquired Free Agents (FA-068 Babe Bench and FA-096 Wiffle).
    for (ny, sf) in [(59, 68), (51, 11), (96, 6), (60, 7), (53, 13), (55, 4)] {
        play_card(&mut game, NY, ny);
        play_card(&mut game, SF, sf);
    }
    // NY's On Deck Visitor Save (ST-050 Glove) cancels SF's walk-off single -> 4-4 tie.
    submit(
        &mut game,
        NY,
        Action::PlayVisitorSave {
            source: ResponseSource::OnDeck,
        },
    );
    game
}

#[test]
fn seed_61_game_two_regulation_tie_seals_commitments_reveals_home_first_and_continues_after_tie() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-61-g2-extras.json");
    let mut game = seed_61_game_two_regulation_tie(&path);

    let sf_before = game.observe(SF);
    let ny_before = game.observe(NY);

    // 1. Both seat observations before either manager commits.
    for view in [&sf_before, &ny_before] {
        assert_eq!(scores(view), [4, 4]);
        assert_eq!(
            view.standing,
            Some(Standing {
                game: 2,
                home: SF,
                wins: [1, 0],
            })
        );
        assert_eq!(view.extra_commitments, Some([false, false]));
        assert_eq!(view.acting_manager, None);
        assert_eq!(view.game_one_end, None);
        assert_eq!(view.final_runs, None);
        assert_eq!(view.current_result(), None);
        assert_eq!(
            view.prior_results(),
            &[GameResult {
                game: 1,
                home: NY,
                winner: SF,
                runs: [16, 14],
            }]
        );
        assert_eq!(view.order_chooser, None);
        assert_eq!(view.revenue.each_ref().map(|r| r.total), [0, 0]);
        assert!(view.field.as_ref().unwrap().extra_pair.is_none());
        assert_eq!(view.rosters.each_ref().map(|club| club.hand_count), [3, 3]);
        assert_eq!(
            view.rosters.each_ref().map(|club| club.in_play.len()),
            [6, 6]
        );
        // Actual regulation runners are carried into extra innings on both diamonds.
        let field = view.field.as_ref().unwrap();
        assert_eq!(
            field.diamonds[0]
                .bases
                .map(|r| r.map(|runner| runner.card.identity.serial())),
            [Some(13), None, Some(7)]
        );
        assert_eq!(
            field.diamonds[1]
                .bases
                .map(|r| r.map(|runner| runner.card.identity.serial())),
            [Some(55), Some(55), None]
        );
    }
    // Private 3-card hands and On Deck visibility stay seat-private.
    assert_eq!(hand_serials(&sf_before, SF), [5, 14, 9]);
    assert_eq!(hand_serials(&ny_before, NY), [47, 57, 46]);
    assert!(sf_before.rosters[1].hand.is_none() && sf_before.rosters[1].on_deck.is_none());
    assert!(ny_before.rosters[0].hand.is_none() && ny_before.rosters[0].on_deck.is_none());
    assert_eq!(
        sf_before.rosters[0].on_deck.map(|c| c.identity.serial()),
        Some(3)
    );
    assert_eq!(ny_before.rosters[1].on_deck, None);
    // Legal Pinch Hit sources reflect each club's actual On Deck and Lineup/Dugout supply.
    assert!(matches!(
        sf_before.decision,
        Some(Decision::PlayCard {
            pinch_hit: Some(ResponseSources {
                on_deck: true,
                lineup: true,
            }),
            ..
        })
    ));
    assert!(matches!(
        ny_before.decision,
        Some(Decision::PlayCard {
            pinch_hit: Some(ResponseSources {
                on_deck: false,
                lineup: true,
            }),
            ..
        })
    ));

    // 2. Seal NY's commitment first; check both seat observations, secrecy, refusals, and reopen.
    let ny_first = held_card(&ny_before, NY, 57);
    let sf_first = held_card(&sf_before, SF, 5);
    submit(&mut game, NY, Action::PlayCard { card: ny_first });
    let sealed_bytes = fs::read(&path).unwrap();

    let sf_waiting = game.observe(SF);
    let ny_waiting = game.observe(NY);
    let mut expected_sf = sf_before.clone();
    expected_sf.revision += 1;
    expected_sf.extra_commitments = Some([false, true]);
    expected_sf.acting_manager = Some(SF);
    assert_eq!(sf_waiting, expected_sf);

    assert_eq!(ny_waiting.extra_commitments, Some([false, true]));
    assert_eq!(ny_waiting.acting_manager, Some(SF));
    assert_eq!(ny_waiting.decision, None);
    assert_eq!(hand_serials(&ny_waiting, NY), [47, 57, 46]);
    assert_eq!(ny_waiting.events.len(), ny_before.events.len());
    assert!(ny_waiting.field.as_ref().unwrap().extra_pair.is_none());

    // Wrong seat and stale revision are refused without altering save bytes.
    assert_eq!(
        game.submit(ny_waiting.submission(Action::PlayCard {
            card: held_card(&ny_waiting, NY, 46),
        })),
        Err(Refusal::WrongSeat)
    );
    assert_eq!(
        game.submit(sf_before.submission(Action::PlayCard { card: sf_first })),
        Err(Refusal::StaleDecision)
    );
    assert_eq!(fs::read(&path).unwrap(), sealed_bytes);

    // Reopen while NY's commitment is sealed matches both seats identically.
    let mut game = Game::open_game_one(&path, None).unwrap();
    assert_eq!(game.observe(SF), sf_waiting);
    assert_eq!(game.observe(NY), ny_waiting);

    // 3. SF commits -> joint reveal! Home (SF ST-005 Glove) resolves FIRST, canceling NY ST-057's 1B.
    // Tied 4-4 continues cleanly to the next extra-inning pair with carried runners intact.
    let events_before_reveal = sf_waiting.events.len();
    submit(&mut game, SF, Action::PlayCard { card: sf_first });
    let after_p1 = game.observe(SF);
    assert_eq!(scores(&after_p1), [4, 4]);
    assert_eq!(after_p1.extra_commitments, Some([false, false]));
    assert!(after_p1.field.as_ref().unwrap().extra_pair.is_none());
    assert_eq!(after_p1.standing.unwrap().wins, [1, 0]);
    assert_eq!(hand_serials(&after_p1, SF), [14, 9]);
    assert_eq!(hand_serials(&game.observe(NY), NY), [47, 46]);
    assert_eq!(
        after_p1.field.as_ref().unwrap().diamonds,
        sf_before.field.as_ref().unwrap().diamonds
    );
    assert!(matches!(
        &after_p1.events[events_before_reveal..],
        [
            Event::ExtraPairRevealed { cards },
            Event::ThreatsPlaced {
                seat: SF,
                count: 0,
                ..
            },
            Event::ThreatsPlaced {
                seat: NY,
                count: 1,
                ..
            },
            Event::GloveCancelled {
                seat: SF,
                threat,
                chosen: false,
            }
        ] if *cards == [sf_first, ny_first] && threat.target.card == ny_first
    ));
    assert_complete_inventory(&saved_position(&path));
}

#[test]
fn seed_61_game_two_long_tie_replenishes_per_club_recovers_and_caps_game_two_revenue() {
    use ExtraRecycleSource::{Dugout, PlayedExtraCards};
    use PinchHitSource::{Lineup, OnDeck};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-61-long-tie.json");
    let recovered_path = dir.path().join("seed-61-recovered.json");
    let mut game = seed_61_game_two_regulation_tie(&path);

    let play_pair = |game: &mut Game, (sf, sf_ph), (ny, ny_ph)| {
        extra_play(game, SF, sf, sf_ph);
        extra_play(game, NY, ny, ny_ph);
    };

    // Pair 1: SF ST-005 (Glove) vs NY ST-047 (Pick Off -> removes SF's ST-007 on 3rd) -> 4-4.
    play_pair(&mut game, (5, None), (47, None));
    assert_eq!(game.observe(NY).acting_manager, Some(NY));
    assert!(matches!(
        game.observe(NY).decision,
        Some(Decision::RemoveRunners {
            effect: RunnerRemoval::PickOff { count: 1 },
            eligible: [true, false, true],
        })
    ));
    submit(
        &mut game,
        NY,
        Action::RemoveRunners {
            bases: [false, false, true],
        },
    );
    assert_eq!(scores(&game.observe(SF)), [4, 4]);

    // Pair 2: SF ST-009 (1B/1B) vs NY ST-046 (Glove 1B) -> NY interactive Glove cancels box 1 -> 4-4.
    play_pair(&mut game, (9, None), (46, None));
    let ny_glove = game.observe(NY);
    let Some(Decision::Glove { targets }) = &ny_glove.decision else {
        panic!("NY ST-046 must pause on a 2-target Glove choice against SF ST-009");
    };
    assert_eq!(targets.len(), 2);
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(NY),
        ny_glove
    );
    submit(
        &mut game,
        NY,
        Action::CancelHit {
            target: targets[0].target,
        },
    );
    assert_eq!(scores(&game.observe(SF)), [4, 4]);

    // Pair 3: SF Pinch Hits ST-014 from Lineup (draws ST-010 1B/1B) vs NY ST-057 (Fastball 1B).
    // Both sides settle BEFORE comparing runs: SF scores 1 (5-4), then NY scores 1 (5-5 tie!).
    let before_p3_events = game.observe(SF).events.len();
    play_pair(&mut game, (14, Some(Lineup)), (57, None));
    let after_p3 = game.observe(SF);
    assert_eq!(scores(&after_p3), [5, 5]);
    assert_eq!(after_p3.extra_commitments, Some([false, false]));
    let p3_runs: Vec<_> = after_p3.events[before_p3_events..]
        .iter()
        .filter_map(|event| match *event {
            Event::HitResolved { seat, runs, .. } if runs > 0 => Some((seat, runs)),
            _ => None,
        })
        .collect();
    assert_eq!(
        p3_runs,
        vec![(SF, 1), (NY, 1)],
        "both sides must settle before run comparison"
    );

    // Pair 4: SF PH ST-012 from Lineup (ST-008 2B) vs NY ST-052 (2B) -> 7-7.
    play_pair(&mut game, (12, Some(Lineup)), (52, None));
    assert_eq!(scores(&game.observe(SF)), [7, 7]);

    // Pair 5: SF PH ST-002 from On Deck (ST-003 1B) vs NY ST-054 (1B/1B) -> 9-9.
    play_pair(&mut game, (2, Some(OnDeck)), (54, None));
    assert_eq!(scores(&game.observe(SF)), [9, 9]);

    // Pair 6: SF ST-001 (Glove 1B) vs NY ST-049 (1B) -> 9-9.
    // Both empty extra hands replenish per club:
    // - SF has Lineup=0, Dugout=3 -> full 3-card Dugout recycle (drawn=0).
    // - NY has Lineup=2, Dugout=1 (its Visitor Save ST-050!) -> draws 2 from Lineup, then mid-draw Dugout recycle (drawn=2).
    play_pair(&mut game, (1, None), (49, None));
    let after_p6_sf = game.observe(SF);
    let after_p6_ny = game.observe(NY);
    assert_eq!(scores(&after_p6_sf), [9, 9]);
    assert!(after_p6_sf.events.ends_with(&[
        Event::ExtraLineupRecycled {
            seat: SF,
            from: Dugout,
            count: 3,
            drawn: 0,
        },
        Event::ExtraLineupRecycled {
            seat: NY,
            from: Dugout,
            count: 1,
            drawn: 2,
        },
    ]));
    assert_eq!(hand_serials(&after_p6_sf, SF), [14, 2, 12]);
    assert_eq!(hand_serials(&after_p6_ny, NY), [56, 48, 50]);
    assert_complete_inventory(&saved_position(&path));

    // Pair 7: Home (SF ST-002 Pick Off) AND Visitor (NY ST-056 Double Play) both have interactive choices!
    // Seal SF first, then recover the previous committed decision into a fresh save and verify
    // the resumed legal sequence matches uninterrupted play through the second final Scorebook.
    extra_play(&mut game, SF, 2, None);
    let p7_sealed_sf = game.observe(SF);
    let p7_sealed_ny = game.observe(NY);
    assert_eq!(p7_sealed_sf.extra_commitments, Some([true, false]));
    assert_eq!(p7_sealed_ny.acting_manager, Some(NY));

    // Reopen while SF's commitment is sealed.
    let reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.observe(SF), p7_sealed_sf);
    assert_eq!(reopened.observe(NY), p7_sealed_ny);

    // Recover the previous committed decision (just before SF sealed ST-002) into a fresh save.
    let mut recovered = Game::recover_game_one(&path, &recovered_path).unwrap();
    assert_eq!(recovered.observe(SF), after_p6_sf);
    assert_eq!(recovered.observe(NY), after_p6_ny);
    extra_play(&mut recovered, SF, 2, None);
    assert_eq!(recovered.observe(SF), p7_sealed_sf);
    assert_eq!(recovered.observe(NY), p7_sealed_ny);

    // Continue BOTH uninterrupted and recovered sessions identically through PlayedExtraCards recycle and finish.
    for session in [&mut game, &mut recovered] {
        extra_play(session, NY, 56, None);

        // Home (SF) resolves Pick Off FIRST; Visitor (NY) is waiting with no decision yet.
        let sf_pick = session.observe(SF);
        let ny_wait = session.observe(NY);
        assert_eq!(sf_pick.acting_manager, Some(SF));
        assert!(matches!(
            sf_pick.decision,
            Some(Decision::RemoveRunners {
                effect: RunnerRemoval::PickOff { count: 1 },
                eligible: [true, true, false],
            })
        ));
        assert_eq!(ny_wait.decision, None);
        submit(
            session,
            SF,
            Action::RemoveRunners {
                bases: [false, true, false],
            },
        );

        // Visitor (NY) resolves Double Play SECOND.
        let ny_dp = session.observe(NY);
        assert_eq!(ny_dp.acting_manager, Some(NY));
        assert!(matches!(
            ny_dp.decision,
            Some(Decision::RemoveRunners {
                effect: RunnerRemoval::DoublePlay,
                eligible: [true, true, false],
            })
        ));
        assert_eq!(session.observe(SF).decision, None);
        submit(
            session,
            NY,
            Action::RemoveRunners {
                bases: [true, true, false],
            },
        );
        assert_eq!(scores(&session.observe(SF)), [9, 9]);

        // Pair 8: SF ST-012 (Fastball) cancels NY ST-048 (Natural 1B) -> 9-9.
        play_pair(session, (12, None), (48, None));
        assert_eq!(scores(&session.observe(SF)), [9, 9]);

        // Pair 9: SF ST-014 (HR) cancelled by NY ST-050 (Glove) -> 9-9.
        // Both clubs now have all 15 active players In Play (6 regulation + 9 extra),
        // so both recycle their 9 PlayedExtraCards while preserving the 6 regulation cards In Play!
        play_pair(session, (14, None), (50, None));
        let after_p9 = session.observe(SF);
        assert_eq!(scores(&after_p9), [9, 9]);
        assert!(after_p9.events.ends_with(&[
            Event::ExtraLineupRecycled {
                seat: SF,
                from: PlayedExtraCards,
                count: 9,
                drawn: 0,
            },
            Event::ExtraLineupRecycled {
                seat: NY,
                from: PlayedExtraCards,
                count: 9,
                drawn: 0,
            },
        ]));
        assert_eq!(
            after_p9.rosters.each_ref().map(|club| club.in_play.len()),
            [6, 6],
            "the 6 Game 2 regulation cards must remain In Play after PlayedExtraCards recycle"
        );
        assert_eq!(after_p9.rosters.each_ref().map(|club| club.lineup), [6, 6]);
        assert_eq!(hand_serials(&after_p9, SF), [14, 12, 2]);
        assert_eq!(hand_serials(&session.observe(NY), NY), [57, 50, 48]);

        // Pair 10: Both clubs replay a recycled extra-inning card a SECOND time in Game 2!
        // SF ST-014 hits a solo HR (10-9); NY ST-048 hits a 1B (0 runs) -> SF wins Game 2 10-9!
        play_pair(session, (14, None), (48, None));
    }

    // Resumed save and observations agree byte-for-byte with uninterrupted play.
    assert_eq!(fs::read(&path).unwrap(), fs::read(&recovered_path).unwrap());
    let stored = saved_position(&path);
    assert_complete_inventory(&stored);

    let sf_final = game.observe(SF);
    let ny_final = game.observe(NY);
    assert_eq!(sf_final, recovered.observe(SF));
    assert_eq!(ny_final, recovered.observe(NY));

    let sf_cap = active_roster_revenue_cap(&stored, 0);
    let ny_cap = active_roster_revenue_cap(&stored, 1);

    let game_one = GameResult {
        game: 1,
        home: NY,
        winner: SF,
        runs: [16, 14],
    };
    let game_two = GameResult {
        game: 2,
        home: SF,
        winner: SF,
        runs: [10, 9],
    };
    for view in [&sf_final, &ny_final] {
        assert_eq!(view.game_one_end, Some(GameOneEnd::Decided { winner: SF }));
        assert_eq!(view.final_runs, Some([10, 9]));
        assert_eq!(view.results, vec![game_one, game_two]);
        assert_eq!(view.current_result(), Some(game_two));
        assert_eq!(view.prior_results(), &[game_one]);
        assert_eq!(
            view.standing,
            Some(Standing {
                game: 2,
                home: SF,
                wins: [2, 0],
            })
        );
        assert_series_continues(view, SF);
        assert_eq!(view.extra_commitments, None);
        assert_eq!(view.next_game, None);
        assert_eq!(view.first_buyer, None);
        assert_eq!(scores(view), [10, 9]);

        // Every physical Game 2 contributor is counted ONCE even after ST-014 and ST-048 played twice,
        // reaching the exact 15-card active roster revenue cap and isolated from Game 1's demoted starters!
        assert_eq!(view.revenue[0].contributions.len(), 15);
        assert_eq!(view.revenue[1].contributions.len(), 15);
        assert_eq!(view.revenue[0].total, sf_cap);
        assert_eq!(view.revenue[1].total, ny_cap);
        // Independent check: SF roster = starters 1..14 ($17) + FA-068 Babe Bench ($1) = $18;
        // NY roster = starters 46..57, 59..60 ($17) + FA-096 Wiffle ($0) = $17.
        assert_eq!(view.revenue.each_ref().map(|r| r.total), [18, 17]);
        assert_eq!(view.order_chooser, Some(NY));

        for (club_index, revenue) in view.revenue.iter().enumerate() {
            let unique_instances: BTreeSet<_> = revenue
                .contributions
                .iter()
                .map(|entry| entry.card.instance)
                .collect();
            assert_eq!(
                unique_instances.len(),
                revenue.contributions.len(),
                "club {club_index} must count each physical Game 2 contributor once"
            );
            // Game 1's demoted starters (ST-015 and ST-058) must not leak into Game 2 revenue.
            assert!(
                !revenue
                    .contributions
                    .iter()
                    .any(|entry| matches!(entry.card.identity.serial(), 15 | 58)),
                "Game 1 demoted starters must not appear in Game 2 revenue"
            );
        }
        assert!(
            view.revenue[0]
                .contributions
                .iter()
                .any(|entry| entry.card.identity.serial() == 68 && entry.amount == 1),
            "acquired FA-068 Babe Bench must contribute $1 once"
        );
        assert!(
            view.revenue[1]
                .contributions
                .iter()
                .any(|entry| entry.card.identity.serial() == 96 && entry.amount == 0),
            "acquired FA-096 Wiffle must appear once with $0 revenue"
        );
        let finished: Vec<_> = view
            .events
            .iter()
            .filter_map(|event| match *event {
                Event::GameFinished { winner, runs } => Some((winner, runs)),
                _ => None,
            })
            .collect();
        assert_eq!(finished, vec![(SF, [16, 14]), (SF, [10, 9])]);
    }

    // Game 2's loser cannot open the next Buy Round, and the refusal leaves the save alone.
    let final_bytes = fs::read(&path).unwrap();
    assert!(
        game.submit(game.observe(NY).submission(Action::OpenBuyRound))
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), final_bytes);
}

#[test]
fn seed_53_game_two_extra_innings_with_ny_home_resolves_home_first_and_records_one_one_split() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-53-g2-extras.json");
    let mut game = Game::open_game_one(&path, Some(53)).unwrap();

    // Game 1: SF wins 4-3 (home = SF).
    submit(&mut game, SF, Action::KeepSix);
    submit(&mut game, NY, Action::KeepSix);
    for (ny, sf) in [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)] {
        for (seat, serial) in [(NY, ny), (SF, sf)] {
            play_card(&mut game, seat, serial);
            let view = game.observe(seat);
            if let Some(Decision::Glove { targets }) = &view.decision {
                submit(
                    &mut game,
                    seat,
                    Action::CancelHit {
                        target: targets[0].target,
                    },
                );
            }
        }
    }
    submit(&mut game, NY, Action::DeclineVisitorSave);
    submit(&mut game, SF, Action::OpenBuyRound);
    submit(&mut game, SF, Action::ChooseOrder { first: NY });

    // Earned Buy Round: NY signs FA-067 Mickey Maris (slot 3), SF signs FA-064 Brooks Nettles (slot 2).
    for (seat, slot, serial) in [(NY, 3u8, 67u8), (SF, 2u8, 64u8)] {
        let card = game.observe(seat).offers[usize::from(slot - 1)]
            .as_ref()
            .unwrap()
            .player
            .card;
        assert_eq!(card.identity.serial(), serial);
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
    submit(&mut game, SF, Action::StartGame);

    // Game 2 (home = NY, Visitor = SF): both keep six, play acquired FA-067 & FA-064 to a genuine 6-6 tie.
    submit(&mut game, SF, Action::KeepSix);
    submit(&mut game, NY, Action::KeepSix);
    for (sf, ny) in [(2, 51), (13, 46), (9, 56), (10, 54), (15, 67), (64, 60)] {
        play_card(&mut game, SF, sf);
        play_card(&mut game, NY, ny);
        if let Some(Decision::Glove { targets }) = game.observe(NY).decision {
            submit(
                &mut game,
                NY,
                Action::CancelHit {
                    target: targets[0].target,
                },
            );
        }
    }
    submit(&mut game, SF, Action::DeclineVisitorSave);

    // Tied 6-6 with home = NY, carrying runners on both diamonds.
    let sf_tie = game.observe(SF);
    let ny_tie = game.observe(NY);
    assert_eq!(scores(&sf_tie), [6, 6]);
    assert_eq!(
        sf_tie.standing,
        Some(Standing {
            game: 2,
            home: NY,
            wins: [1, 0],
        })
    );
    assert_eq!(sf_tie.extra_commitments, Some([false, false]));
    assert!(
        sf_tie.field.as_ref().unwrap().diamonds[0].bases[0].is_some()
            && sf_tie.field.as_ref().unwrap().diamonds[1].bases[2].is_some()
    );

    // Pair 1 (Home = NY, Visitor = SF): NY ST-047 (Pick Off) vs SF ST-011 (Clutch 2B, 1B).
    // SF carries runners on 1st and 2nd. Because Home resolves FIRST, NY removes SF's runner
    // on 2nd BEFORE SF's Clutch 2B checks 2nd/3rd, preventing Clutch 2B from firing!
    let sf_clutch = held_card(&sf_tie, SF, 11);
    let ny_pick = held_card(&ny_tie, NY, 47);
    let p1_events_start = sf_tie.events.len();
    submit(&mut game, SF, Action::PlayCard { card: sf_clutch });
    assert_eq!(game.observe(NY).extra_commitments, Some([true, false]));
    submit(&mut game, NY, Action::PlayCard { card: ny_pick });

    assert_eq!(game.observe(NY).acting_manager, Some(NY));
    assert!(matches!(
        game.observe(NY).decision,
        Some(Decision::RemoveRunners {
            effect: RunnerRemoval::PickOff { count: 1 },
            eligible: [true, true, false],
        })
    ));
    submit(
        &mut game,
        NY,
        Action::RemoveRunners {
            bases: [false, true, false],
        },
    );
    let after_p1 = game.observe(SF);
    assert_eq!(scores(&after_p1), [6, 6]);
    assert!(
        !after_p1.events[p1_events_start..]
            .iter()
            .any(|event| matches!(event, Event::ImmediateHit { .. })),
        "Home's Pick Off must resolve before Visitor's Clutch 2B and prevent an ImmediateHit"
    );

    // Pair 2: SF ST-006 (Walk) vs NY ST-057 (Fastball 1B) -> Walk puts 57 on 1st, 60 stays on 3rd -> 6-6.
    extra_play(&mut game, SF, 6, None);
    extra_play(&mut game, NY, 57, None);
    assert_eq!(scores(&game.observe(SF)), [6, 6]);

    // Pair 3: SF ST-008 (2B) vs NY ST-048 (1B) -> both score 1 (7-7 tie!), both recycle Dugout mid-draw (1 + 5).
    extra_play(&mut game, SF, 8, None);
    extra_play(&mut game, NY, 48, None);
    let after_p3_sf = game.observe(SF);
    assert_eq!(scores(&after_p3_sf), [7, 7]);
    assert!(after_p3_sf.events.ends_with(&[
        Event::ExtraLineupRecycled {
            seat: SF,
            from: ExtraRecycleSource::Dugout,
            count: 5,
            drawn: 1,
        },
        Event::ExtraLineupRecycled {
            seat: NY,
            from: ExtraRecycleSource::Dugout,
            count: 5,
            drawn: 1,
        },
    ]));

    // Pair 4: SF ST-012 (Fastball, 0 hits) vs NY ST-053 (Robot 2B) -> NY scores 1 -> NY wins 8-7 (1-1 split!).
    extra_play(&mut game, SF, 12, None);
    extra_play(&mut game, NY, 53, None);

    let final_sf = game.observe(SF);
    let final_ny = game.observe(NY);
    let game_one = GameResult {
        game: 1,
        home: SF,
        winner: SF,
        runs: [4, 3],
    };
    let game_two = GameResult {
        game: 2,
        home: NY,
        winner: NY,
        runs: [7, 8],
    };
    for view in [&final_sf, &final_ny] {
        assert_eq!(view.game_one_end, Some(GameOneEnd::Decided { winner: NY }));
        assert_eq!(view.final_runs, Some([7, 8]));
        assert_eq!(view.results, vec![game_one, game_two]);
        assert_eq!(view.current_result(), Some(game_two));
        assert_eq!(view.prior_results(), &[game_one]);
        assert_eq!(
            view.standing,
            Some(Standing {
                game: 2,
                home: NY,
                wins: [1, 1],
            })
        );
        assert_series_continues(view, NY);
        assert_eq!(view.extra_commitments, None);
        assert_eq!(scores(view), [7, 8]);
        assert_eq!(view.revenue[0].contributions.len(), 10);
        assert_eq!(view.revenue[1].contributions.len(), 10);
        // Independent revenue check:
        // SF Game 2 plays: 2($2)+13($2)+9($1)+10($1)+15($2)+64($1)+11($0)+6($1)+8($1)+12($2) = $13
        // NY Game 2 plays: 51($1)+46($0)+56($1)+54($1)+67($0)+60($2)+47($2)+57($1)+48($2)+53($1) = $11
        assert_eq!(view.revenue.each_ref().map(|r| r.total), [13, 11]);
        assert_eq!(view.order_chooser, Some(NY));
        let finished: Vec<_> = view
            .events
            .iter()
            .filter_map(|event| match *event {
                Event::GameFinished { winner, runs } => Some((winner, runs)),
                _ => None,
            })
            .collect();
        assert_eq!(finished, vec![(SF, [4, 3]), (NY, [7, 8])]);
    }
    assert_complete_inventory(&saved_position(&path));
}
