use baseball_highlights_unfolded::{
    Action, Card, Decision, Event, Game, GameOneEnd, GameResult, Observation, OnDeckDestination,
    PinchHitSource, Refusal, ResponseSource, ResponseSources, Seat, Standing,
};
use std::{fs, path::Path};

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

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

fn submit(game: &mut Game, seat: Seat, action: Action) {
    game.submit(game.observe(seat).submission(action)).unwrap();
}

fn play_card(game: &mut Game, seat: Seat, serial: u8) {
    let view = game.observe(seat);
    let card = held_card(&view, seat, serial);
    game.submit(view.submission(Action::PlayCard { card }))
        .unwrap();
}

fn pinch_hit(game: &mut Game, seat: Seat, serial: u8, source: PinchHitSource) {
    let view = game.observe(seat);
    let card = held_card(&view, seat, serial);
    game.submit(view.submission(Action::PinchHit { card, source }))
        .unwrap();
}

/// Seed 53 through Game 1 (SF 4-3 NY), Buy Round (NY signs FA-114 then FA-065 Frankie Foxx),
/// and `Action::StartGame` into Game 2 opening setup.
fn seed_53_game_two_opening(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(53)).unwrap();
    submit(&mut game, SF, Action::KeepSix);
    submit(&mut game, NY, Action::KeepSix);
    for (ny, sf) in [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)] {
        for (seat, serial) in [(NY, ny), (SF, sf)] {
            play_card(&mut game, seat, serial);
            let view = game.observe(seat);
            match &view.decision {
                Some(Decision::Glove { targets }) => {
                    submit(
                        &mut game,
                        seat,
                        Action::CancelHit {
                            target: targets[0].target,
                        },
                    );
                }
                Some(Decision::RemoveRunners { .. }) => {
                    submit(&mut game, seat, Action::RemoveRunners { bases: [false; 3] });
                }
                _ => {}
            }
        }
    }
    submit(&mut game, NY, Action::DeclineVisitorSave);
    let game_one = GameResult {
        game: 1,
        home: SF,
        winner: SF,
        runs: [4, 3],
    };
    for seat in [SF, NY] {
        let g1_final = game.observe(seat);
        assert_eq!(g1_final.final_runs, Some([4, 3]));
        assert_eq!(g1_final.results, vec![game_one]);
        assert_eq!(g1_final.current_result(), Some(game_one));
        assert!(g1_final.prior_results().is_empty());
    }
    submit(&mut game, SF, Action::OpenBuyRound);
    let buy_order = game.observe(SF);
    assert_eq!(buy_order.final_runs, Some([4, 3]));
    assert_eq!(buy_order.results, vec![game_one]);
    assert_eq!(buy_order.current_result(), Some(game_one));
    assert!(buy_order.prior_results().is_empty());
    submit(&mut game, SF, Action::ChooseOrder { first: NY });
    for (purchase, demote) in [(114, 55), (65, 58)] {
        let shopping = game.observe(NY);
        let offer = shopping.offers[4].as_ref().unwrap();
        assert_eq!(offer.player.card.identity.serial(), purchase);
        submit(
            &mut game,
            NY,
            Action::Sign {
                slot: 5,
                card: offer.player.card,
            },
        );
        let pending = game.observe(NY);
        let Some(Decision::Demote { eligible }) = &pending.decision else {
            panic!("signing owes a demotion");
        };
        let card = *eligible.last().unwrap();
        assert_eq!(card.identity.serial(), demote);
        submit(&mut game, NY, Action::Demote { card });
    }
    submit(&mut game, NY, Action::Pass);
    submit(&mut game, SF, Action::Pass);
    submit(&mut game, SF, Action::StartGame);
    game
}

#[test]
fn seed_53_game_two_regulation_plays_acquired_foxx_and_records_one_one_split() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-53-split.json");
    let mut game = seed_53_game_two_opening(&path);

    // SF keeps six; NY reserves FA-114 On Deck so NY holds FA-065 Frankie Foxx + ST-056 Double Play.
    submit(&mut game, SF, Action::KeepSix);
    let ny_open = game.observe(NY);
    let mini_motor = held_card(&ny_open, NY, 114);
    let foxx = held_card(&ny_open, NY, 65);
    submit(&mut game, NY, Action::SetOnDeck { card: mini_motor });

    // During Game 2 play, Game 1's score and revenue do not leak into Game 2 accounting.
    let game_one = GameResult {
        game: 1,
        home: SF,
        winner: SF,
        runs: [4, 3],
    };
    let sf_start = game.observe(SF);
    assert_eq!(sf_start.final_runs, None);
    assert_eq!(sf_start.current_result(), None);
    assert_eq!(sf_start.results, vec![game_one]);
    assert_eq!(sf_start.prior_results(), &[game_one]);
    assert_eq!(
        sf_start.field.as_ref().unwrap().diamonds.map(|d| d.score),
        [0, 0]
    );
    assert_eq!(sf_start.order_chooser, None);
    assert_eq!(sf_start.first_buyer, None);
    assert_eq!(sf_start.revenue.each_ref().map(|r| r.total), [0, 0]);
    assert_eq!(
        sf_start.standing,
        Some(Standing {
            game: 2,
            home: NY,
            wins: [1, 0],
        })
    );

    // Play 1-2: SF plays ST-015 (1B/1B); NY answers with acquired FA-065 Frankie Foxx (Glove).
    play_card(&mut game, SF, 15);
    play_card(&mut game, NY, 65);
    let ny_glove = game.observe(NY);
    let Some(Decision::Glove { targets }) = &ny_glove.decision else {
        panic!("Frankie Foxx must offer a Glove choice against ST-015's two singles");
    };
    assert_eq!(targets.len(), 2);

    // Reopen mid-Game-2 at an outstanding Glove decision; stale/wrong-seat submissions keep bytes intact.
    let glove_bytes = fs::read(&path).unwrap();
    let reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.observe(NY), ny_glove);
    assert_eq!(
        game.submit(game.observe(SF).submission(Action::CancelHit {
            target: targets[0].target,
        })),
        Err(Refusal::WrongSeat)
    );
    assert_eq!(fs::read(&path).unwrap(), glove_bytes);

    let glove_submission = ny_glove.submission(Action::CancelHit {
        target: targets[0].target,
    });
    game.submit(glove_submission.clone()).unwrap();
    let after_glove_bytes = fs::read(&path).unwrap();
    assert_eq!(game.submit(glove_submission), Err(Refusal::StaleDecision));
    assert_eq!(fs::read(&path).unwrap(), after_glove_bytes);

    // Play 3-4: SF plays ST-010 (1B/1B); NY plays ST-046 (Glove), canceling box 1.
    play_card(&mut game, SF, 10);
    play_card(&mut game, NY, 46);
    let ny_glove_2 = game.observe(NY);
    let Some(Decision::Glove { targets }) = &ny_glove_2.decision else {
        panic!("ST-046 must offer a Glove choice against ST-010's two singles");
    };
    submit(
        &mut game,
        NY,
        Action::CancelHit {
            target: targets[0].target,
        },
    );

    // Play 5-6: SF plays ST-002 (Pick Off -> removes Foxx on 2nd); NY plays ST-056 (Double Play -> removes both).
    play_card(&mut game, SF, 2);
    let sf_pick = game.observe(SF);
    assert!(matches!(
        sf_pick.decision,
        Some(Decision::RemoveRunners { .. })
    ));
    submit(
        &mut game,
        SF,
        Action::RemoveRunners {
            bases: [false, true, false],
        },
    );
    play_card(&mut game, NY, 56);
    let ny_dp = game.observe(NY);
    assert!(matches!(
        ny_dp.decision,
        Some(Decision::RemoveRunners { .. })
    ));
    submit(
        &mut game,
        NY,
        Action::RemoveRunners {
            bases: [true, true, false],
        },
    );

    // Play 7-8: SF ST-008 (2B); NY ST-054 (1B/1B).
    play_card(&mut game, SF, 8);
    play_card(&mut game, NY, 54);

    // Play 9-10: SF ST-009 (1B/1B); NY Pinch Hits ST-051 from Lineup -> draws ST-057 (Fastball, 1B, $1).
    play_card(&mut game, SF, 9);
    pinch_hit(&mut game, NY, 51, PinchHitSource::Lineup);

    // Play 11-12: SF ST-013 (Glove cancels NY ST-057's lone 1B); NY ST-060 (3B).
    play_card(&mut game, SF, 13);
    play_card(&mut game, NY, 60);

    // Visitor Save is now pending for SF (Visitor) before NY's 3B settles.
    let sf_save = game.observe(SF);
    let ny_save = game.observe(NY);
    assert_eq!(sf_save.game_one_end, Some(GameOneEnd::VisitorSave));
    assert_eq!(ny_save.game_one_end, Some(GameOneEnd::VisitorSave));
    assert_eq!(sf_save.acting_manager, Some(SF));
    assert_eq!(
        sf_save.decision,
        Some(Decision::VisitorSave {
            sources: baseball_highlights_unfolded::ResponseSources {
                on_deck: false,
                lineup: true,
            },
        })
    );
    assert_eq!(ny_save.decision, None);
    assert_eq!(sf_save.final_runs, None);
    assert_eq!(sf_save.current_result(), None);
    assert_eq!(sf_save.prior_results(), &[game_one]);

    // Branch A1: SF declines Visitor Save -> NY's 3B scores 2 runs -> NY wins Game 2 4-1 (1-1 split).
    submit(&mut game, SF, Action::DeclineVisitorSave);
    let sf_final = game.observe(SF);
    let ny_final = game.observe(NY);

    let game_two_split = GameResult {
        game: 2,
        home: NY,
        winner: NY,
        runs: [1, 4],
    };
    for view in [&sf_final, &ny_final] {
        assert_eq!(view.game_one_end, Some(GameOneEnd::Decided { winner: NY }));
        assert_eq!(view.final_runs, Some([1, 4]));
        assert_eq!(view.results, vec![game_one, game_two_split]);
        assert_eq!(view.current_result(), Some(game_two_split));
        assert_eq!(view.prior_results(), &[game_one]);
        assert_eq!(
            view.standing,
            Some(Standing {
                game: 2,
                home: NY,
                wins: [1, 1],
            })
        );
        assert!(!view.series_over, "the series continues after Game 2");
        assert_eq!(view.next_game, None);
        assert_eq!(view.first_buyer, None);
        assert_eq!(view.order_chooser, Some(NY));
        assert_eq!(
            view.field.as_ref().unwrap().diamonds.map(|d| d.score),
            [1, 4]
        );
        // Game 2 revenue is strictly scoped to Game 2's 6 In Play players per club.
        assert_eq!(view.revenue[0].total, 9);
        assert_eq!(view.revenue[0].contributions.len(), 6);
        assert_eq!(view.revenue[1].total, 7);
        assert_eq!(view.revenue[1].contributions.len(), 6);
        assert!(
            view.revenue[1]
                .contributions
                .iter()
                .any(|entry| entry.card == foxx && entry.amount == 2),
            "Frankie Foxx must contribute $2 to Game 2 revenue"
        );
        assert_eq!(view.rosters.each_ref().map(|club| club.active), [15, 15]);
        assert_eq!(
            view.rosters.each_ref().map(|club| club.in_play.len()),
            [6, 6]
        );
        // Both mini-game results are recorded in the series event log.
        let finished: Vec<_> = view
            .events
            .iter()
            .filter_map(|event| match *event {
                Event::GameFinished { winner, runs } => Some((winner, runs)),
                _ => None,
            })
            .collect();
        assert_eq!(finished, vec![(SF, [4, 3]), (NY, [1, 4])]);
    }
    // NY's unused On Deck (FA-114) is retained in committed state for eventual post-game cleanup.
    assert_eq!(ny_final.rosters[1].on_deck, Some(mini_motor));
    assert_eq!(sf_final.rosters[1].on_deck, None);

    // The series continues: NY places its On Deck card before anyone opens the Buy Round.
    // Other actions are refused without altering save bytes.
    assert_eq!(
        ny_final.decision,
        Some(Decision::PlaceOnDeck { card: mini_motor })
    );
    assert_eq!(sf_final.decision, None);
    let final_bytes = fs::read(&path).unwrap();
    for (seat, action) in [
        (SF, Action::OpenBuyRound),
        (NY, Action::OpenBuyRound),
        (NY, Action::DeclineVisitorSave),
        (
            SF,
            Action::PlaceOnDeck {
                destination: OnDeckDestination::Dugout,
            },
        ),
    ] {
        assert!(game.submit(game.observe(seat).submission(action)).is_err());
    }
    assert_eq!(fs::read(&path).unwrap(), final_bytes);

    // Reopening the finished Game 2 save matches both seat observations identically.
    let reopened_final = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened_final.observe(SF), sf_final);
    assert_eq!(reopened_final.observe(NY), ny_final);
}

#[test]
fn seed_53_game_two_visitor_save_glove_keeps_hit_boxes_and_revenue_out_and_records_two_zero_lead() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-53-two-zero.json");
    let mut game = seed_53_game_two_opening(&path);

    // SF reserves ST-013 (Glove, 1B, $2) On Deck (draws ST-006 Walk);
    // NY reserves FA-114 On Deck (draws ST-056 Double Play).
    let sf_open = game.observe(SF);
    let save_card = held_card(&sf_open, SF, 13);
    submit(&mut game, SF, Action::SetOnDeck { card: save_card });
    let ny_open = game.observe(NY);
    let mini_motor = held_card(&ny_open, NY, 114);
    let foxx = held_card(&ny_open, NY, 65);
    submit(&mut game, NY, Action::SetOnDeck { card: mini_motor });

    // Plays 1-2: SF ST-015 (1B/1B); NY ST-051 (Walk).
    play_card(&mut game, SF, 15);
    play_card(&mut game, NY, 51);

    // Plays 3-4: SF ST-010 (1B/1B); NY FA-065 Frankie Foxx (Glove cancels box 1).
    play_card(&mut game, SF, 10);
    play_card(&mut game, NY, 65);
    let foxx_glove = game.observe(NY);
    let Some(Decision::Glove { targets }) = &foxx_glove.decision else {
        panic!("Frankie Foxx must offer a Glove choice against ST-010's two singles");
    };
    submit(
        &mut game,
        NY,
        Action::CancelHit {
            target: targets[0].target,
        },
    );

    // Plays 5-6: SF ST-006 (Walk); NY ST-046 (Glove, no threats).
    play_card(&mut game, SF, 6);
    play_card(&mut game, NY, 46);

    // Plays 7-8: SF Pinch Hits ST-002 from Lineup -> draws ST-011 (Clutch 2B scores 2!); NY ST-060 (3B).
    pinch_hit(&mut game, SF, 2, PinchHitSource::Lineup);
    play_card(&mut game, NY, 60);

    // Plays 9-10: SF ST-008 (2B); NY ST-056 (Double Play removes SF's ST-011 on 1st).
    play_card(&mut game, SF, 8);
    play_card(&mut game, NY, 56);
    let dp = game.observe(NY);
    assert!(matches!(dp.decision, Some(Decision::RemoveRunners { .. })));
    submit(
        &mut game,
        NY,
        Action::RemoveRunners {
            bases: [true, false, false],
        },
    );

    // Plays 11-12: SF ST-009 (1B/1B); NY ST-054 (1B/1B -> two threats for SF's Visitor Save).
    play_card(&mut game, SF, 9);
    play_card(&mut game, NY, 54);

    // Visitor Save is pending for SF with both On Deck and Lineup available.
    let sf_save = game.observe(SF);
    assert_eq!(sf_save.game_one_end, Some(GameOneEnd::VisitorSave));
    assert_eq!(
        sf_save.decision,
        Some(Decision::VisitorSave {
            sources: ResponseSources {
                on_deck: true,
                lineup: true,
            },
        })
    );
    assert_eq!(sf_save.final_runs, None);
    let before_save_bytes = fs::read(&path).unwrap();
    assert_eq!(
        game.submit(game.observe(NY).submission(Action::DeclineVisitorSave)),
        Err(Refusal::WrongSeat)
    );
    assert_eq!(fs::read(&path).unwrap(), before_save_bytes);

    // SF plays Visitor Save from On Deck (ST-013: Glove, 1B, $2), pausing on a 2-target Glove choice.
    let save_submission = sf_save.submission(Action::PlayVisitorSave {
        source: ResponseSource::OnDeck,
    });
    game.submit(save_submission.clone()).unwrap();
    let save_glove_bytes = fs::read(&path).unwrap();
    assert_eq!(game.submit(save_submission), Err(Refusal::StaleDecision));
    assert_eq!(fs::read(&path).unwrap(), save_glove_bytes);

    let sf_save_glove = game.observe(SF);
    let Some(Decision::Glove { targets }) = &sf_save_glove.decision else {
        panic!("ST-013 Visitor Save must pause on a Glove choice against ST-054's two singles");
    };
    assert_eq!(targets.len(), 2);
    assert_eq!(sf_save_glove.game_one_end, Some(GameOneEnd::VisitorSave));
    assert_eq!(sf_save_glove.final_runs, None);
    assert_eq!(sf_save_glove.current_result(), None);
    let game_one = GameResult {
        game: 1,
        home: SF,
        winner: SF,
        runs: [4, 3],
    };
    assert_eq!(sf_save_glove.prior_results(), &[game_one]);
    assert_eq!(
        sf_save_glove.rosters.each_ref().map(|club| club.active),
        [15, 15]
    );
    // Reopening during the paused Visitor Save Glove choice preserves exact state.
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(SF),
        sf_save_glove
    );

    // Resolve the Visitor Save Glove choice -> surviving NY single resolves (0 runs),
    // ST-013's 1B Hit Box never enters play, ST-013 goes to Dugout with $0 revenue -> SF wins 5-3 (2-0 lead).
    let cancel_target = targets[0].target;
    submit(
        &mut game,
        SF,
        Action::CancelHit {
            target: cancel_target,
        },
    );
    let sf_final = game.observe(SF);
    let ny_final = game.observe(NY);

    let game_two_sweep = GameResult {
        game: 2,
        home: NY,
        winner: SF,
        runs: [5, 3],
    };
    for view in [&sf_final, &ny_final] {
        assert_eq!(view.game_one_end, Some(GameOneEnd::Decided { winner: SF }));
        assert_eq!(view.final_runs, Some([5, 3]));
        assert_eq!(view.results, vec![game_one, game_two_sweep]);
        assert_eq!(view.current_result(), Some(game_two_sweep));
        assert_eq!(view.prior_results(), &[game_one]);
        assert_eq!(
            view.standing,
            Some(Standing {
                game: 2,
                home: NY,
                wins: [2, 0],
            })
        );
        assert!(!view.series_over, "the series continues after Game 2");
        assert_eq!(view.order_chooser, Some(SF));
        assert_eq!(view.first_buyer, None);
        assert_eq!(
            view.field.as_ref().unwrap().diamonds.map(|d| d.score),
            [5, 3]
        );
        assert!(view.field.as_ref().unwrap().threatened.is_empty());
        // Save player ST-013 ($2) and outgoing PH ST-002 ($2) contribute $0 revenue and never enter In Play.
        assert_eq!(view.revenue[0].total, 6);
        assert_eq!(view.revenue[0].contributions.len(), 6);
        assert!(
            !view.revenue[0]
                .contributions
                .iter()
                .any(|entry| entry.card == save_card),
            "Visitor Save card must contribute $0 revenue"
        );
        assert!(
            !view.rosters[0]
                .in_play
                .iter()
                .any(|player| player.card == save_card),
            "Visitor Save card must not enter In Play"
        );
        assert!(
            view.rosters[0]
                .dugout
                .iter()
                .any(|player| player.card == save_card),
            "Visitor Save card must be discarded to Dugout"
        );
        assert_eq!(view.revenue[1].total, 7);
        assert_eq!(view.revenue[1].contributions.len(), 6);
        assert!(
            view.revenue[1]
                .contributions
                .iter()
                .any(|entry| entry.card == foxx && entry.amount == 2),
            "Frankie Foxx must contribute $2 to Game 2 revenue"
        );
        assert_eq!(view.rosters.each_ref().map(|club| club.active), [15, 15]);
        // Save card's 1B Hit Box never entered play (no ThreatsPlaced for save_card in Game 2).
        let game_two_start = view
            .events
            .iter()
            .rposition(|event| matches!(event, Event::GameStarted { .. }))
            .unwrap();
        let game_two_events = &view.events[game_two_start + 1..];
        assert!(game_two_events.contains(&Event::VisitorSavePlayed {
            seat: SF,
            card: save_card,
            source: ResponseSource::OnDeck,
        }));
        assert!(
            !game_two_events.iter().any(|event| matches!(
                event,
                Event::ThreatsPlaced { card, .. } | Event::HitResolved {
                    threat: baseball_highlights_unfolded::Threat {
                        target: baseball_highlights_unfolded::HitBox { card, .. },
                        ..
                    },
                    ..
                } if *card == save_card
            )),
            "Visitor Save card's Hit Boxes must stay out of play"
        );
        let finished: Vec<_> = view
            .events
            .iter()
            .filter_map(|event| match *event {
                Event::GameFinished { winner, runs } => Some((winner, runs)),
                _ => None,
            })
            .collect();
        assert_eq!(finished, vec![(SF, [4, 3]), (SF, [5, 3])]);
    }
    assert_eq!(ny_final.rosters[1].on_deck, Some(mini_motor));
    assert_eq!(sf_final.rosters[0].on_deck, None);

    // Recover the previous committed decision (the paused Visitor Save Glove choice) into a fresh save
    // and verify that replaying the cancel produces the exact same Game 2 final state.
    let recovered_path = dir.path().join("seed-53-recovered.json");
    let mut recovered = Game::recover_game_one(&path, &recovered_path).unwrap();
    assert_eq!(recovered.observe(SF), sf_save_glove);
    submit(
        &mut recovered,
        SF,
        Action::CancelHit {
            target: cancel_target,
        },
    );
    assert_eq!(recovered.observe(SF), sf_final);
    assert_eq!(recovered.observe(NY), ny_final);
}
