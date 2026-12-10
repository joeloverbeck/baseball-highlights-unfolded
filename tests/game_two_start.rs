use baseball_highlights_unfolded::{
    Action, Card, Decision, Event, Game, GameResult, Observation, OnDeckDestination,
    PinchHitSource, Refusal, Seat, Standing,
};
use serde_json::Value;
use std::{fs, path::Path};

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

fn saved_position(path: &Path) -> Value {
    let (_, payload) = unfolded_record_replacement::save::unseal(&fs::read(path).unwrap()).unwrap();
    payload["position"].clone()
}

fn cards(zone: &Value) -> Vec<Card> {
    serde_json::from_value(zone.clone()).unwrap()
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

fn seed_61_completed_buy_round(path: &Path) -> Game {
    use PinchHitSource::{Lineup, OnDeck};

    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let visitor = game.observe(SF);
    let reserved = held_card(&visitor, SF, 11);
    game.submit(visitor.submission(Action::SetOnDeck { card: reserved }))
        .unwrap();
    game.submit(game.observe(NY).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            play_card(&mut game, seat, serial);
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

    let play_pair = |game: &mut Game, (sf, sf_ph), (ny, ny_ph)| {
        extra_play(game, SF, sf, sf_ph);
        extra_play(game, NY, ny, ny_ph);
    };
    play_pair(&mut game, (15, None), (59, Some(Lineup)));
    game.submit(game.observe(NY).submission(Action::RemoveRunners {
        bases: [false, true, false],
    }))
    .unwrap();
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
        let card = *eligible.last().unwrap();
        game.submit(pending.submission(Action::Demote { card }))
            .unwrap();
        game.submit(game.observe(seat).submission(Action::Pass))
            .unwrap();
    }
    game
}

#[test]
fn seed_61_starts_game_two_from_short_lineups_with_private_opening_choices_and_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-61.json");
    let mut game = seed_61_completed_buy_round(&path);
    let mut sf_seat = Game::open_game_one(&path, None).unwrap();

    // Between-games display: Game 1 result, public Dugouts, series standing, next Home & first player.
    let sf_between = sf_seat.observe(SF);
    let ny_between = game.observe(NY);
    let game_one = GameResult {
        game: 1,
        home: NY,
        winner: SF,
        runs: [16, 14],
    };
    assert_eq!(sf_between.final_runs, Some([16, 14]));
    assert_eq!(ny_between.final_runs, Some([16, 14]));
    assert_eq!(sf_between.results, vec![game_one]);
    assert_eq!(sf_between.current_result(), Some(game_one));
    assert!(sf_between.prior_results().is_empty());
    assert_eq!(sf_between.rosters[0].dugout.len(), 14);
    assert_eq!(sf_between.rosters[1].dugout.len(), 11);
    assert_eq!(sf_between.rosters[0].dugout, ny_between.rosters[0].dugout);
    assert_eq!(sf_between.rosters[1].dugout, ny_between.rosters[1].dugout);
    let next = ny_between.next_game.unwrap();
    assert_eq!(sf_between.next_game, Some(next));
    assert_eq!(
        (
            next.standing,
            next.first_player,
            ny_between.acting_manager,
            &ny_between.decision,
            &sf_between.decision,
        ),
        (
            Standing {
                game: 2,
                home: SF,
                wins: [1, 0],
            },
            NY,
            Some(NY),
            &Some(Decision::StartGame),
            &None,
        )
    );

    // Wrong-seat Start attempt leaves prior save bytes intact.
    let before_start = fs::read(&path).unwrap();
    let stored_before = saved_position(&path);
    let expected_row = cards(&stored_before["row"]);
    let expected_market = cards(&stored_before["free_agent_deck"]);
    let expected_sf_minor = cards(&stored_before["clubs"][0]["minor_leagues"]);
    let expected_ny_minor = cards(&stored_before["clubs"][1]["minor_leagues"]);
    let sf_dugout = cards(&stored_before["clubs"][0]["dugout"]);
    let ny_dugout = cards(&stored_before["clubs"][1]["dugout"]);

    assert_eq!(
        sf_seat.submit(sf_between.submission(Action::StartGame)),
        Err(Refusal::WrongSeat)
    );
    assert_eq!(fs::read(&path).unwrap(), before_start);

    // Next Visitor (NY) starts Game 2; stale/duplicate Start attempts leave save bytes intact.
    let start_submission = ny_between.submission(Action::StartGame);
    game.submit(start_submission.clone()).unwrap();
    let after_start = fs::read(&path).unwrap();
    assert_eq!(game.submit(start_submission), Err(Refusal::StaleDecision));
    assert_eq!(fs::read(&path).unwrap(), after_start);
    let ny_after_start = game.observe(NY);
    assert_eq!(ny_after_start.final_runs, None);
    assert_eq!(ny_after_start.current_result(), None);
    assert_eq!(ny_after_start.results, vec![game_one]);
    assert_eq!(ny_after_start.prior_results(), &[game_one]);
    assert_eq!(
        ny_after_start
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [0, 0]
    );
    assert_eq!(
        game.submit(ny_after_start.submission(Action::StartGame)),
        Err(Refusal::WrongDecision)
    );
    assert_eq!(fs::read(&path).unwrap(), after_start);

    assert!(sf_seat.refresh().unwrap());
    let sf_open = sf_seat.observe(SF);
    let ny_open = game.observe(NY);

    // Zero runs, empty bases, no unresolved threats, SF hosts, NY plays first.
    for view in [&sf_open, &ny_open] {
        assert_eq!(view.next_game, None);
        assert_eq!(
            view.standing,
            Some(Standing {
                game: 2,
                home: SF,
                wins: [1, 0],
            })
        );
        assert_eq!(view.opening_setup, Some([true, true]));
        assert_eq!(view.acting_manager, None);
        let field = view.field.as_ref().unwrap();
        assert_eq!(field.home, SF);
        assert_eq!(field.acting, NY);
        assert_eq!(field.diamonds[0].score, 0);
        assert_eq!(field.diamonds[1].score, 0);
        assert_eq!(field.diamonds[0].bases, [None; 3]);
        assert_eq!(field.diamonds[1].bases, [None; 3]);
        assert!(field.threatened.is_empty());
        assert_eq!(view.rosters.each_ref().map(|club| club.active), [15, 15]);
        assert_eq!(view.rosters.each_ref().map(|club| club.lineup), [9, 9]);
        assert_eq!(
            view.rosters.each_ref().map(|club| club.dugout.len()),
            [0, 0]
        );
        assert_eq!(
            view.rosters.each_ref().map(|club| club.minor_leagues),
            [1, 1]
        );
        assert!(view.events.ends_with(&[
            Event::GameStarted { home: SF },
            Event::OpeningLineupRecycled {
                seat: SF,
                count: 14,
                drawn: 1,
                needed: 6,
            },
            Event::OpeningLineupRecycled {
                seat: NY,
                count: 11,
                drawn: 4,
                needed: 6,
            },
        ]));
    }

    // Speedo 42 from SF's 1-card Lineup, Wiffle + 3 ordered cards from NY's 4-card Lineup,
    // then each side replenished separately from its own Dugout.
    let sf_hand = sf_open.rosters[0].hand.as_ref().unwrap();
    let ny_hand = ny_open.rosters[1].hand.as_ref().unwrap();
    assert_eq!(sf_hand.len(), 6);
    assert_eq!(ny_hand.len(), 6);
    assert_eq!(sf_hand[0].identity.serial(), 104); // Speedo 42
    assert!(sf_hand[1..].iter().all(|card| sf_dugout.contains(card)));
    assert_eq!(&hand_serials(&ny_open, NY)[..4], &[96, 59, 51, 55]); // Wiffle + 3 from Lineup
    assert!(ny_hand[4..].iter().all(|card| ny_dugout.contains(card)));

    // Privacy: each seat sees only its own hand; neither sees the other hand or hidden Lineup order.
    assert_eq!(sf_open.rosters[1].hand, None);
    assert_eq!(ny_open.rosters[0].hand, None);
    let stored_open = saved_position(&path);
    assert_eq!(cards(&stored_open["row"]), expected_row);
    assert_eq!(cards(&stored_open["free_agent_deck"]), expected_market);
    assert_eq!(
        cards(&stored_open["clubs"][0]["minor_leagues"]),
        expected_sf_minor
    );
    assert_eq!(
        cards(&stored_open["clubs"][1]["minor_leagues"]),
        expected_ny_minor
    );
    let sf_top_replacement = *cards(&stored_open["clubs"][0]["lineup"]).last().unwrap();
    let start_event_index = sf_open
        .events
        .iter()
        .rposition(|event| matches!(event, Event::GameStarted { .. }))
        .unwrap();
    let game_two_events_json = serde_json::to_string(&sf_open.events[start_event_index..]).unwrap();
    assert!(!game_two_events_json.contains("FA-"));
    assert!(!game_two_events_json.contains("ST-"));
    let sf_ny_roster = serde_json::to_value(&sf_open.rosters[1]).unwrap();
    assert!(sf_ny_roster.get("hand").is_none());
    assert!(sf_ny_roster.get("on_deck").is_none());
    assert!(sf_ny_roster["lineup"].is_u64());
    let ny_sf_roster = serde_json::to_value(&ny_open.rosters[0]).unwrap();
    assert!(ny_sf_roster.get("hand").is_none());
    assert!(ny_sf_roster.get("on_deck").is_none());
    assert!(ny_sf_roster["lineup"].is_u64());

    // SF sets Speedo 42 On Deck and draws the actual top card of its replenished Lineup;
    // NY sees only SF's public counts and pending state, never the On Deck face or drawn card.
    let speedo = sf_hand[0];
    sf_seat
        .submit(sf_open.submission(Action::SetOnDeck { card: speedo }))
        .unwrap();
    let after_sf_choice = fs::read(&path).unwrap();

    // Reopen at private opening decision and verify exact match & privacy.
    let reopened = Game::open_game_one(&path, None).unwrap();
    let sf_waiting = reopened.observe(SF);
    let ny_pending = reopened.observe(NY);
    let mut expected_ny_pending = ny_open.clone();
    expected_ny_pending.revision += 1;
    expected_ny_pending.opening_setup = Some([false, true]);
    expected_ny_pending.acting_manager = Some(NY);
    expected_ny_pending.rosters[0].on_deck_count = 1;
    expected_ny_pending.rosters[0].lineup = 8;
    assert_eq!(ny_pending, expected_ny_pending);
    assert_eq!(sf_waiting.opening_setup, Some([false, true]));
    assert_eq!(sf_waiting.acting_manager, Some(NY));
    assert_eq!(sf_waiting.decision, None);
    assert_eq!(sf_waiting.rosters[0].on_deck, Some(speedo));
    assert_eq!(sf_waiting.rosters[0].on_deck_count, 1);
    assert_eq!(sf_waiting.rosters[0].lineup, 8);
    assert_eq!(
        sf_waiting.rosters[0].hand.as_ref().unwrap()[0],
        sf_top_replacement
    );
    assert_eq!(ny_pending.rosters[0].on_deck, None);
    assert_eq!(ny_pending.rosters[0].on_deck_count, 1);
    assert_eq!(ny_pending.rosters[0].hand, None);
    assert!(matches!(
        ny_pending.decision,
        Some(Decision::ArrangeOpening { .. })
    ));

    // Recover the previous committed decision (just after StartGame) into a fresh destination.
    let recovery = dir.path().join("recovered.json");
    let mut recovered = Game::recover_game_one(&path, &recovery).unwrap();
    assert_eq!(fs::read(&recovery).unwrap(), after_start);
    assert_eq!(recovered.observe(SF), sf_open);
    assert_eq!(recovered.observe(NY), ny_open);
    recovered
        .submit(sf_open.submission(Action::SetOnDeck { card: speedo }))
        .unwrap();
    assert_eq!(fs::read(&recovery).unwrap(), after_sf_choice);
    assert_eq!(fs::read(&path).unwrap(), after_sf_choice);

    // NY keeps six; board settles with NY opening as Visitor.
    assert!(game.refresh().unwrap());
    game.submit(game.observe(NY).submission(Action::KeepSix))
        .unwrap();
    assert!(sf_seat.refresh().unwrap());
    let ny_settled = game.observe(NY);
    let sf_settled = sf_seat.observe(SF);
    assert_eq!(ny_settled.opening_setup, None);
    assert_eq!(sf_settled.opening_setup, None);
    assert_eq!(ny_settled.acting_manager, Some(NY));
    assert_eq!(sf_settled.acting_manager, Some(NY));
    assert!(matches!(
        ny_settled.decision,
        Some(Decision::PlayCard {
            ref hand,
            pinch_hit: Some(_),
        }) if hand.len() == 6
    ));
    assert_eq!(sf_settled.decision, None);
    assert_eq!(sf_settled.rosters[0].on_deck, Some(speedo));
    assert_eq!(ny_settled.rosters[0].on_deck, None);
    assert_eq!(ny_settled.rosters[1].on_deck, None);
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(NY),
        ny_settled
    );
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(SF),
        sf_settled
    );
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
fn seed_53_starts_game_two_without_shuffling_for_actual_purchases_and_pass_branch() {
    let dir = tempfile::tempdir().unwrap();
    let order_path = dir.path().join("seed-53-order.json");
    let _ = seed_53_buy_order(&order_path);
    let order_bytes = fs::read(&order_path).unwrap();

    // Branch 1: Actual NY purchases (FA-114 Mini Motor CX then FA-065 Frankie Foxx), SF passes.
    let purchased_path = dir.path().join("seed-53-purchased.json");
    fs::write(&purchased_path, &order_bytes).unwrap();
    let mut game = Game::open_game_one(&purchased_path, None).unwrap();
    game.submit(
        game.observe(SF)
            .submission(Action::ChooseOrder { first: NY }),
    )
    .unwrap();
    for (purchase, demote) in [(114, 55), (65, 58)] {
        let shopping = game.observe(NY);
        let offer = shopping.offers[4].as_ref().unwrap();
        assert_eq!(offer.player.card.identity.serial(), purchase);
        game.submit(shopping.submission(Action::Sign {
            slot: 5,
            card: offer.player.card,
        }))
        .unwrap();
        let pending = game.observe(NY);
        let Some(Decision::Demote { eligible }) = &pending.decision else {
            panic!("signing owes a demotion");
        };
        let card = *eligible.last().unwrap();
        assert_eq!(card.identity.serial(), demote);
        game.submit(pending.submission(Action::Demote { card }))
            .unwrap();
    }
    game.submit(game.observe(NY).submission(Action::Pass))
        .unwrap();
    game.submit(game.observe(SF).submission(Action::Pass))
        .unwrap();

    let sf_between = game.observe(SF);
    let ny_between = game.observe(NY);
    let next = sf_between.next_game.unwrap();
    assert_eq!(
        (
            next.standing,
            next.first_player,
            sf_between.acting_manager,
            &sf_between.decision,
            &ny_between.decision,
            sf_between.final_runs,
        ),
        (
            Standing {
                game: 2,
                home: NY,
                wins: [1, 0],
            },
            SF,
            Some(SF),
            &Some(Decision::StartGame),
            &None,
            Some([4, 3]),
        )
    );

    let before_start = fs::read(&purchased_path).unwrap();
    let stored_before = saved_position(&purchased_path);
    let expected_row = cards(&stored_before["row"]);
    let expected_market = cards(&stored_before["free_agent_deck"]);
    let expected_ny_minors = cards(&stored_before["clubs"][1]["minor_leagues"]);
    let expected_sf_dugout = cards(&stored_before["clubs"][0]["dugout"]);
    let expected_ny_dugout = cards(&stored_before["clubs"][1]["dugout"]);
    let expected_sf_lineup = cards(&stored_before["clubs"][0]["lineup"]);
    let expected_ny_lineup = cards(&stored_before["clubs"][1]["lineup"]);

    // Wrong seat (NY, next Home) cannot start.
    assert_eq!(
        game.submit(ny_between.submission(Action::StartGame)),
        Err(Refusal::WrongSeat)
    );
    assert_eq!(fs::read(&purchased_path).unwrap(), before_start);

    // SF (next Visitor) starts Game 2; no shuffle occurs.
    game.submit(sf_between.submission(Action::StartGame))
        .unwrap();
    let sf_open = game.observe(SF);
    let ny_open = game.observe(NY);
    assert_eq!(
        sf_open.standing,
        Some(Standing {
            game: 2,
            home: NY,
            wins: [1, 0],
        })
    );
    assert_eq!(sf_open.field.as_ref().unwrap().home, NY);
    assert_eq!(sf_open.field.as_ref().unwrap().acting, SF);
    assert_eq!(
        sf_open.events.last(),
        Some(&Event::GameStarted { home: NY })
    );
    assert!(
        !sf_open
            .events
            .iter()
            .any(|event| matches!(event, Event::OpeningLineupRecycled { .. }))
    );

    // NY draws Foxx (FA-065) then Mini Motor CX (FA-114) from its existing 11-card Lineup.
    assert_eq!(&hand_serials(&ny_open, NY)[..2], &[65, 114]);
    let expected_sf_hand: Vec<_> = expected_sf_lineup.iter().rev().take(6).copied().collect();
    let expected_ny_hand: Vec<_> = expected_ny_lineup.iter().rev().take(6).copied().collect();
    assert_eq!(sf_open.rosters[0].hand.as_ref().unwrap(), &expected_sf_hand);
    assert_eq!(ny_open.rosters[1].hand.as_ref().unwrap(), &expected_ny_hand);

    let stored_after = saved_position(&purchased_path);
    assert_eq!(
        cards(&stored_after["clubs"][0]["lineup"]),
        expected_sf_lineup[..3]
    );
    assert_eq!(
        cards(&stored_after["clubs"][1]["lineup"]),
        expected_ny_lineup[..5]
    );
    assert_eq!(
        cards(&stored_after["clubs"][0]["dugout"]),
        expected_sf_dugout
    );
    assert_eq!(
        cards(&stored_after["clubs"][1]["dugout"]),
        expected_ny_dugout
    );
    assert_eq!(
        cards(&stored_after["clubs"][1]["minor_leagues"]),
        expected_ny_minors
    );
    assert_eq!(cards(&stored_after["row"]), expected_row);
    assert_eq!(cards(&stored_after["free_agent_deck"]), expected_market);
    assert_eq!(stored_after.get("recycle_random"), None);
    assert_eq!(sf_open.rosters.each_ref().map(|club| club.active), [15, 15]);

    // NY sets Foxx On Deck and draws the top of its 5-card Lineup (still no shuffle); SF keeps six.
    let foxx = ny_open.rosters[1].hand.as_ref().unwrap()[0];
    let expected_replacement = expected_ny_lineup[4];
    game.submit(ny_open.submission(Action::SetOnDeck { card: foxx }))
        .unwrap();
    game.submit(game.observe(SF).submission(Action::KeepSix))
        .unwrap();
    let settled_ny = game.observe(NY);
    let settled_sf = game.observe(SF);
    assert_eq!(settled_ny.rosters[1].on_deck, Some(foxx));
    assert_eq!(
        settled_ny.rosters[1].hand.as_ref().unwrap()[0],
        expected_replacement
    );
    assert_eq!(settled_ny.rosters[1].lineup, 4);
    assert_eq!(settled_ny.rosters[1].dugout.len(), 4);
    assert_eq!(settled_sf.rosters[1].on_deck, None);
    assert_eq!(settled_sf.acting_manager, Some(SF));
    assert!(matches!(
        settled_sf.decision,
        Some(Decision::PlayCard { .. })
    ));

    // Branch 2: Both managers pass without purchasing.
    let passed_path = dir.path().join("seed-53-passed.json");
    fs::write(&passed_path, &order_bytes).unwrap();
    let mut passed = Game::open_game_one(&passed_path, None).unwrap();
    passed
        .submit(
            passed
                .observe(SF)
                .submission(Action::ChooseOrder { first: SF }),
        )
        .unwrap();
    passed
        .submit(passed.observe(SF).submission(Action::Pass))
        .unwrap();
    passed
        .submit(passed.observe(NY).submission(Action::Pass))
        .unwrap();
    let pass_before = saved_position(&passed_path);
    let pass_row = cards(&pass_before["row"]);
    let pass_market = cards(&pass_before["free_agent_deck"]);
    let pass_sf_lineup = cards(&pass_before["clubs"][0]["lineup"]);
    let pass_ny_lineup = cards(&pass_before["clubs"][1]["lineup"]);
    let pass_sf_dugout = cards(&pass_before["clubs"][0]["dugout"]);
    let pass_ny_dugout = cards(&pass_before["clubs"][1]["dugout"]);

    passed
        .submit(passed.observe(SF).submission(Action::StartGame))
        .unwrap();
    let pass_after = saved_position(&passed_path);
    assert_eq!(
        passed.observe(SF).rosters[0].hand.as_ref().unwrap(),
        &pass_sf_lineup
            .iter()
            .rev()
            .take(6)
            .copied()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        passed.observe(NY).rosters[1].hand.as_ref().unwrap(),
        &pass_ny_lineup
            .iter()
            .rev()
            .take(6)
            .copied()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        cards(&pass_after["clubs"][0]["lineup"]),
        pass_sf_lineup[..3]
    );
    assert_eq!(
        cards(&pass_after["clubs"][1]["lineup"]),
        pass_ny_lineup[..3]
    );
    assert_eq!(cards(&pass_after["clubs"][0]["dugout"]), pass_sf_dugout);
    assert_eq!(cards(&pass_after["clubs"][1]["dugout"]), pass_ny_dugout);
    assert!(cards(&pass_after["clubs"][0]["minor_leagues"]).is_empty());
    assert!(cards(&pass_after["clubs"][1]["minor_leagues"]).is_empty());
    assert_eq!(cards(&pass_after["row"]), pass_row);
    assert_eq!(cards(&pass_after["free_agent_deck"]), pass_market);
    assert_eq!(pass_after.get("recycle_random"), None);
    assert_eq!(
        passed
            .observe(SF)
            .rosters
            .each_ref()
            .map(|club| club.active),
        [15, 15]
    );
}

fn seed_61_six_card_lineups_completed_buy_round(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let visitor = game.observe(SF);
    let reserved = held_card(&visitor, SF, 11);
    game.submit(visitor.submission(Action::SetOnDeck { card: reserved }))
        .unwrap();
    game.submit(game.observe(NY).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            play_card(&mut game, seat, serial);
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
    // Play Extra Inning 1 cards straight from hand (no Lineup PH) until the tie breaks.
    for (sf, ny) in [(15, 59), (9, 57), (13, 51)] {
        if game.observe(SF).extra_commitments.is_none() {
            break;
        }
        extra_play(&mut game, SF, sf, None);
        extra_play(&mut game, NY, ny, None);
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
    // SF places its unused On Deck card atop its 5-card Lineup -> both clubs have 6 in Lineup.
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

#[test]
fn sixth_opening_card_consumes_last_lineup_card_so_on_deck_replacement_triggers_first_shuffle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("six-card-lineups.json");
    let mut game = seed_61_six_card_lineups_completed_buy_round(&path);

    let between = game.observe(NY);
    assert_eq!(between.rosters.each_ref().map(|club| club.lineup), [6, 6]);
    assert_eq!(
        between.rosters.each_ref().map(|club| club.dugout.len()),
        [9, 9]
    );
    let stored_before = saved_position(&path);
    let expected_sf_lineup = cards(&stored_before["clubs"][0]["lineup"]);
    let expected_ny_lineup = cards(&stored_before["clubs"][1]["lineup"]);
    let expected_sf_dugout = cards(&stored_before["clubs"][0]["dugout"]);
    let expected_ny_dugout = cards(&stored_before["clubs"][1]["dugout"]);
    assert_eq!(stored_before.get("recycle_random"), None);

    // Start Game 2: both clubs draw all 6 cards from their 6-card Lineups with NO shuffle.
    game.submit(between.submission(Action::StartGame)).unwrap();
    let after_start = fs::read(&path).unwrap();
    let sf_open = game.observe(SF);
    let ny_open = game.observe(NY);
    assert_eq!(sf_open.rosters.each_ref().map(|club| club.lineup), [0, 0]);
    assert_eq!(
        sf_open.rosters.each_ref().map(|club| club.dugout.len()),
        [9, 9]
    );
    assert_eq!(
        sf_open.rosters[0].hand.as_ref().unwrap(),
        &expected_sf_lineup.iter().rev().copied().collect::<Vec<_>>()
    );
    assert_eq!(
        ny_open.rosters[1].hand.as_ref().unwrap(),
        &expected_ny_lineup.iter().rev().copied().collect::<Vec<_>>()
    );
    assert!(
        !sf_open
            .events
            .iter()
            .any(|event| matches!(event, Event::OpeningLineupRecycled { .. }))
    );
    let stored_after_start = saved_position(&path);
    assert_eq!(stored_after_start.get("recycle_random"), None);
    assert_eq!(
        cards(&stored_after_start["clubs"][0]["dugout"]),
        expected_sf_dugout
    );
    assert_eq!(
        cards(&stored_after_start["clubs"][1]["dugout"]),
        expected_ny_dugout
    );

    // SF chooses KeepSix -> still NO shuffle for SF (Lineup stays 0, Dugout stays 9).
    game.submit(sf_open.submission(Action::KeepSix)).unwrap();
    let after_keep_six = fs::read(&path).unwrap();
    let ny_before_on_deck = game.observe(NY);
    assert_eq!(ny_before_on_deck.rosters[0].lineup, 0);
    assert_eq!(ny_before_on_deck.rosters[0].dugout.len(), 9);
    assert_eq!(saved_position(&path).get("recycle_random"), None);

    // NY sets a card On Deck -> drawing the replacement triggers the FIRST shuffle (NY's 9-card Dugout).
    let reserved = ny_before_on_deck.rosters[1].hand.as_ref().unwrap()[0];
    game.submit(ny_before_on_deck.submission(Action::SetOnDeck { card: reserved }))
        .unwrap();
    let ny_settled = game.observe(NY);
    let sf_settled = game.observe(SF);
    assert_eq!(ny_settled.rosters[0].lineup, 0);
    assert_eq!(ny_settled.rosters[0].dugout.len(), 9);
    assert_eq!(ny_settled.rosters[1].lineup, 8);
    assert_eq!(ny_settled.rosters[1].dugout.len(), 0);
    assert_eq!(ny_settled.rosters[1].on_deck, Some(reserved));
    assert_eq!(sf_settled.rosters[1].on_deck, None);
    assert_eq!(sf_settled.rosters[1].on_deck_count, 1);
    let replacement = ny_settled.rosters[1].hand.as_ref().unwrap()[0];
    assert!(expected_ny_dugout.contains(&replacement));
    assert_eq!(
        ny_settled.events.last(),
        Some(&Event::OpeningLineupRecycled {
            seat: NY,
            count: 9,
            drawn: 0,
            needed: 1,
        })
    );
    assert!(saved_position(&path).get("recycle_random").is_some());

    // Reopen matches exact settled state, and recovery restores the pre-SetOnDeck decision.
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(NY),
        ny_settled
    );
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(SF),
        sf_settled
    );
    let recovery = dir.path().join("recovered-before-on-deck.json");
    let mut recovered = Game::recover_game_one(&path, &recovery).unwrap();
    assert_eq!(fs::read(&recovery).unwrap(), after_keep_six);
    assert_ne!(after_keep_six, after_start);
    recovered
        .submit(ny_before_on_deck.submission(Action::SetOnDeck { card: reserved }))
        .unwrap();
    assert_eq!(fs::read(&recovery).unwrap(), fs::read(&path).unwrap());
}
