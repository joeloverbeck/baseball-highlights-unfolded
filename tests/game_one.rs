use baseball_highlights_unfolded::{
    Action, Card, Decision, Event, ExtraRecycleSource, Game, GameOneEnd, Hit, HitBox, Observation,
    OnDeckDestination, PinchHitSource, Refusal, RunnerRemoval, RunnerSpeed, Seat,
};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

#[test]
fn visitor_can_use_their_reserved_ph_player_once_and_reopen() {
    use baseball_highlights_unfolded::PinchHitSource;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ph.json");
    let mut game = Game::open_game_one(&path, Some(0)).unwrap();
    let sf = game.observe(SF);
    let ny = game.observe(NY);
    let reserved = sf.rosters[0].hand.as_ref().unwrap()[2];
    let outgoing = sf.rosters[0].hand.as_ref().unwrap()[0];
    assert_eq!(reserved.identity.serial(), 2);
    assert_eq!(outgoing.identity.serial(), 14);
    game.submit(sf.submission(Action::SetOnDeck { card: reserved }))
        .unwrap();
    game.submit(game.observe(NY).submission(Action::SetOnDeck {
        card: ny.rosters[1].hand.as_ref().unwrap()[2],
    }))
    .unwrap();

    let manager = game.observe(SF);
    let observer = game.observe(NY);
    let bytes = fs::read(&path).unwrap();
    assert_eq!(observer.decision, None);
    assert_eq!(observer.rosters[0].on_deck, None);
    let action = Action::PinchHit {
        card: outgoing,
        source: PinchHitSource::OnDeck,
    };
    assert_eq!(
        game.submit(observer.submission(action)),
        Err(Refusal::WrongSeat)
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let submission = manager.submission(action);
    game.submit(submission.clone()).unwrap();
    assert_eq!(game.submit(submission), Err(Refusal::StaleDecision));
    let next = game.observe(NY);
    let club = &next.rosters[0];
    assert_eq!(club.dugout[0].card, outgoing);
    assert_eq!(club.in_play[0].card, reserved);
    assert_eq!(
        (club.lineup, club.on_deck_count, club.hand_count),
        (8, 0, 5)
    );
    assert_eq!(next.acting_manager, Some(NY));
    assert!(next.field.as_ref().unwrap().threatened.is_empty());
    assert_eq!(Game::open_game_one(path, None).unwrap().observe(NY), next);
}

fn saved_position(path: &Path) -> Value {
    let (_, payload) = unfolded_record_replacement::save::unseal(&fs::read(path).unwrap()).unwrap();
    payload["position"].clone()
}

fn cards(zone: &Value) -> Vec<Card> {
    serde_json::from_value(zone.clone()).unwrap()
}

fn assert_complete_inventory(position: &Value) {
    let market = cards(&position["row"])
        .into_iter()
        .chain(cards(&position["free_agent_deck"]));
    let mut instances = BTreeSet::new();
    let mut check_zone = |cards: Vec<Card>, serials: std::ops::RangeInclusive<u8>| {
        let actual = cards
            .iter()
            .map(|card| card.identity.serial())
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, serials.clone().collect());
        assert_eq!(cards.len(), serials.count());
        assert!(cards.iter().all(|card| instances.insert(card.instance)));
    };
    check_zone(market.collect(), 61..=120);
    for (club, serials) in position["clubs"]
        .as_array()
        .unwrap()
        .iter()
        .zip([1..=15, 46..=60])
    {
        let held = cards(&club["lineup"])
            .into_iter()
            .chain(cards(&club["hand"]))
            .chain(cards(&club["in_play"]))
            .chain(cards(&club["dugout"]));
        let on_deck: Option<Card> = serde_json::from_value(club["on_deck"].clone()).unwrap();
        check_zone(held.chain(on_deck).collect(), serials);
    }
}

#[test]
fn seeded_deal_keeps_both_hands_private_until_the_visitor_opener() {
    let dir = tempfile::tempdir().unwrap();
    let mut homes = Vec::new();
    let mut deals = Vec::new();
    for seed in [0, 2] {
        let path = dir.path().join(format!("game-{seed}.json"));
        let mut game = Game::open_game_one(&path, Some(seed)).unwrap();
        assert!(game.created_on_open());
        let sf = game.observe(SF);
        let ny = game.observe(NY);
        let bytes = fs::read(&path).unwrap();
        let reopened = Game::open_game_one(&path, None).unwrap();
        assert!(!reopened.created_on_open());
        assert_eq!(reopened.observe(SF), sf);
        assert_eq!(reopened.observe(NY), ny);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let standing = sf.standing.unwrap();
        homes.push(standing.home);
        assert_eq!(standing.game, 1);
        assert_eq!(standing.wins, [0, 0]);
        assert!(
            sf.field
                .as_ref()
                .unwrap()
                .diamonds
                .iter()
                .all(|diamond| { diamond.score == 0 && diamond.bases == [None; 3] })
        );
        assert_eq!(sf.offers, ny.offers);
        assert_eq!(sf.free_agent_deck, 54);
        let offers: BTreeSet<_> = sf
            .offers
            .iter()
            .flatten()
            .map(|offer| offer.player.card.identity)
            .collect();
        assert_eq!(offers.len(), 6);
        let initial_position = saved_position(&path);
        assert_complete_inventory(&initial_position);
        let repeat = dir.path().join(format!("same-seed-{seed}.json"));
        Game::open_game_one(&repeat, Some(seed)).unwrap();
        assert_eq!(saved_position(&repeat), initial_position);
        let fresh_deal = [
            initial_position["row"].clone(),
            initial_position["clubs"][0]["lineup"].clone(),
            initial_position["clubs"][1]["lineup"].clone(),
        ]
        .map(|pile| {
            cards(&pile)
                .into_iter()
                .map(|card| card.identity)
                .collect::<Vec<_>>()
        });
        deals.push(fresh_deal);
        for (index, view) in [&sf, &ny].into_iter().enumerate() {
            let Decision::ArrangeOpening { hand } = view.decision.as_ref().unwrap() else {
                panic!("both managers can arrange their own opening hand");
            };
            assert_eq!(hand.len(), 6);
            assert_eq!(view.rosters[index].hand.as_ref().unwrap().len(), 6);
            assert_eq!(view.rosters[1 - index].hand, None);
            assert!(view.rosters.iter().all(|roster| {
                roster.lineup == 9
                    && roster.hand_count == 6
                    && roster.active == 15
                    && roster.dugout.is_empty()
                    && roster.in_play.is_empty()
            }));
        }

        let reserved = ny.rosters[1].hand.as_ref().unwrap()[2];
        let sf_card = sf.rosters[0].hand.as_ref().unwrap()[0];
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            game.submit(ny.submission(Action::SetOnDeck { card: sf_card })),
            Err(Refusal::CardNotInHand)
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);

        game.submit(ny.submission(Action::SetOnDeck { card: reserved }))
            .unwrap();
        assert_eq!(
            game.submit(sf.submission(Action::KeepSix)),
            Err(Refusal::StaleDecision)
        );
        let waiting_sf = game.observe(SF);
        let waiting_ny = game.observe(NY);
        assert_eq!(waiting_ny.decision, None);
        assert_eq!(waiting_sf.rosters[1].on_deck, None);
        assert_eq!(waiting_sf.rosters[1].on_deck_count, 1);
        assert_eq!(waiting_ny.rosters[1].on_deck, Some(reserved));
        let old_hand = ny.rosters[1].hand.as_ref().unwrap();
        let new_hand = waiting_ny.rosters[1].hand.as_ref().unwrap();
        assert_eq!(new_hand.len(), 6);
        assert_eq!(
            new_hand
                .iter()
                .filter(|card| old_hand.contains(card))
                .count(),
            5
        );
        assert!(!new_hand.contains(&reserved));
        assert_eq!(
            new_hand[2],
            *cards(&initial_position["clubs"][1]["lineup"])
                .last()
                .unwrap()
        );
        let pending = saved_position(&path);
        assert_complete_inventory(&pending);
        assert_eq!(
            pending["free_agent_deck"],
            initial_position["free_agent_deck"]
        );
        assert_eq!(waiting_sf.rosters[1].lineup, 8);
        assert_eq!(waiting_sf.rosters[1].active, 15);
        assert_eq!(waiting_sf.events, sf.events);
        assert_eq!(waiting_sf.offers, sf.offers);
        assert_eq!(
            game.submit(waiting_ny.submission(Action::KeepSix)),
            Err(Refusal::WrongDecision)
        );

        let mut reopened = Game::open_game_one(&path, None).unwrap();
        assert_eq!(reopened.observe(SF), waiting_sf);
        assert_eq!(reopened.observe(NY), waiting_ny);
        reopened
            .submit(waiting_sf.submission(Action::KeepSix))
            .unwrap();
        assert!(game.refresh().unwrap());
        assert_eq!(game.observe(SF), reopened.observe(SF));
        assert_eq!(game.observe(NY), reopened.observe(NY));
        let visitor = standing.home.opponent();
        let opener = reopened.observe(visitor);
        assert_eq!(opener.acting_manager, Some(visitor));
        assert_eq!(opener.field.as_ref().unwrap().acting, visitor);
        let Some(Decision::PlayCard { hand, .. }) = &opener.decision else {
            panic!("setup must hand the Visitor its regulation play");
        };
        let card = hand[0].card;
        let other = reopened.observe(visitor.opponent());
        assert_eq!(other.decision, None);
        assert_eq!(
            reopened.submit(other.submission(Action::PlayCard { card })),
            Err(Refusal::WrongSeat)
        );
        assert_eq!(reopened.observe(visitor), opener);
        assert_eq!(
            opener.rosters[0].hand,
            if visitor == SF {
                sf.rosters[0].hand.clone()
            } else {
                None
            }
        );
        assert_eq!(reopened.observe(SF).opening_setup, None);

        let restored =
            Game::recover_game_one(&path, dir.path().join(format!("restored-{seed}.json")))
                .unwrap();
        assert_eq!(restored.observe(SF), waiting_sf);
        assert_eq!(restored.observe(NY), waiting_ny);
        let mut reopened = Game::open_game_one(&path, Some(seed)).unwrap();
        assert_eq!(reopened.observe(visitor), opener);
        reopened
            .submit(opener.submission(Action::PlayCard { card }))
            .unwrap();
        let home = reopened.observe(standing.home);
        assert!(matches!(home.decision, Some(Decision::PlayCard { .. })));
        let visitor_roster = home
            .rosters
            .iter()
            .find(|roster| roster.seat == visitor)
            .unwrap();
        assert_eq!(visitor_roster.in_play[0].card, card);
        assert_eq!(visitor_roster.hand_count, 5);
    }
    assert_eq!(homes, [NY, SF]);
    for pile in 0..3 {
        assert_ne!(deals[0][pile], deals[1][pile]);
    }
}

fn start_regulation(path: &Path, seed: u64) -> Game {
    let mut game = Game::open_game_one(path, Some(seed)).unwrap();
    for seat in [SF, NY] {
        game.submit(game.observe(seat).submission(Action::KeepSix))
            .unwrap();
    }
    game
}

fn play_card(game: &mut Game, seat: Seat, serial: u8) -> Card {
    let manager = game.observe(seat);
    let observer = game.observe(seat.opponent());
    assert_eq!(manager.acting_manager, Some(seat));
    assert_eq!(observer.acting_manager, Some(seat));
    assert_eq!(observer.decision, None);
    let Some(Decision::PlayCard { hand, .. }) = &manager.decision else {
        panic!("expected the {seat:?} hand for starter {serial}");
    };
    let card = hand
        .iter()
        .find(|player| player.card.identity.serial() == serial)
        .unwrap()
        .card;
    game.submit(manager.submission(Action::PlayCard { card }))
        .unwrap();
    let committed = game.observe(seat);
    let roster = committed
        .rosters
        .iter()
        .find(|roster| roster.seat == seat)
        .unwrap();
    assert_eq!(roster.in_play.last().unwrap().card, card);
    assert_eq!(roster.hand_count, hand.len() - 1);
    assert!(!roster.hand.as_ref().unwrap().contains(&card));
    assert_eq!(roster.active, 15);
    assert_eq!(game.observe(seat.opponent()).field, committed.field);
    if committed.field.as_ref().unwrap().glove_pending {
        assert_eq!(committed.acting_manager, Some(seat));
        assert_eq!(game.observe(seat.opponent()).decision, None);
    }
    card
}

fn scores(view: &Observation) -> [u16; 2] {
    view.field
        .as_ref()
        .unwrap()
        .diamonds
        .map(|diamond| diamond.score)
}

#[test]
fn regulation_preserves_glove_boxes_walk_order_and_home_threats() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("regulation.json");
    let mut game = start_regulation(&path, 0);

    play_card(&mut game, SF, 2); // Pick Off has no eligible runner on the opener.
    let quick_eye = play_card(&mut game, NY, 58);
    let view = game.observe(SF);
    assert!(matches!(
        &view.events[view.events.len() - 2..],
        [
            Event::ImmediateHit { card, hit: Hit::Single, runs: 0, .. },
            Event::ThreatsPlaced { count: 1, .. }
        ] if *card == quick_eye
    ));
    let ny = view.field.unwrap().diamonds[1];
    assert_eq!(ny.bases[0].unwrap().card, quick_eye);
    assert_eq!(ny.bases[0].unwrap().speed, RunnerSpeed::Slow);

    let twins = play_card(&mut game, SF, 9);
    play_card(&mut game, NY, 46);
    let pending = game.observe(NY);
    let Some(Decision::Glove { targets }) = &pending.decision else {
        panic!("Glove must distinguish the two printed single boxes");
    };
    assert_eq!(targets.len(), 2);
    for (index, preview) in targets.iter().enumerate() {
        assert_eq!(preview.target.card, twins);
        assert_eq!(preview.cancelled, Hit::Single);
        assert_eq!(preview.target.number, index as u8 + 1);
        assert_eq!(preview.surviving[0].target.number, 2 - index as u8);
    }
    let field = pending.field.as_ref().unwrap();
    assert_eq!(field.diamonds[0].bases, [None; 3]);
    assert_eq!(field.diamonds[1].bases[1].unwrap().card, quick_eye);
    assert_eq!(field.diamonds[1].bases[2].unwrap().card, quick_eye);
    assert_eq!(field.threatened.len(), 2);
    let cancel = Action::CancelHit {
        target: targets[1].target,
    };
    let before = fs::read(&path).unwrap();
    let waiting = game.observe(SF);
    assert_eq!(waiting.decision, None);
    drop(game);
    let mut game = Game::open_game_one(&path, None).unwrap();
    assert_eq!(game.observe(NY), pending);
    assert_eq!(game.observe(SF), waiting);
    assert_eq!(
        game.submit(waiting.submission(cancel)),
        Err(Refusal::WrongSeat)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let choice = pending.submission(cancel);
    game.submit(choice.clone()).unwrap();
    assert_eq!(game.submit(choice), Err(Refusal::StaleDecision));
    let complete = game.observe(SF);
    assert!(matches!(
        &complete.events[pending.events.len()..],
        [
            Event::GloveCancelled { threat: cancelled, chosen: true, .. },
            Event::HitResolved { threat: surviving, runs: 0, .. },
            Event::ThreatsPlaced { seat: NY, .. }
        ] if cancelled.target.number == 2 && surviving.target.number == 1
    ));
    assert_eq!(complete.field.unwrap().diamonds, targets[1].diamonds);

    let twins = play_card(&mut game, SF, 15);
    let before_walk = game.observe(NY);
    assert_eq!(scores(&before_walk), [0, 1]);
    play_card(&mut game, NY, 51);
    let view = game.observe(SF);
    assert!(matches!(
        &view.events[before_walk.events.len()..],
        [
            Event::CardPlayed { seat: NY, .. },
            Event::HitResolved { threat: first, runs: 0, .. },
            Event::HitResolved { threat: second, runs: 0, .. },
            Event::ThreatsPlaced { seat: NY, count: 0, .. }
        ] if first.hit == Hit::Walk && second.hit == Hit::Walk
            && first.target.card == twins && second.target.card == twins
            && first.target.number == 1 && second.target.number == 2
    ));
    let bases = view.field.unwrap().diamonds[0]
        .bases
        .map(|base| base.unwrap());
    assert_eq!(
        bases.map(|runner| runner.card.identity.serial()),
        [15, 15, 9]
    );
    assert_eq!(
        bases.map(|runner| runner.speed),
        [
            RunnerSpeed::Average,
            RunnerSpeed::Average,
            RunnerSpeed::Slow
        ]
    );

    play_card(&mut game, SF, 3);
    let slow_double = play_card(&mut game, NY, 52);
    assert_eq!(scores(&game.observe(SF)), [2, 1]); // RB 3/15: Average scores from second on a single.
    play_card(&mut game, SF, 14);
    play_card(&mut game, NY, 53); // Same name as ST-052, different physical card and speed.
    assert_eq!(scores(&game.observe(SF)), [5, 2]);
    play_card(&mut game, SF, 13);
    let sixth = play_card(&mut game, NY, 60);
    let finished = game.observe(NY);
    let field = finished.field.as_ref().unwrap();
    assert_eq!(scores(&finished), [5, 2]);
    assert_eq!(field.diamonds[1].bases[1].unwrap().card, slow_double);
    assert_eq!(field.batting, NY);
    assert_eq!(field.threatened.len(), 1);
    assert_eq!(field.threatened[0].target.card, sixth);
    assert_eq!(field.threatened[0].hit, Hit::Triple);
    assert_eq!(finished.acting_manager, Some(SF));
    assert_eq!(finished.decision, None);
    assert_eq!(finished.standing.unwrap().wins, [0, 0]);
    assert!(
        finished
            .rosters
            .iter()
            .all(|club| club.hand_count == 0 && club.in_play.len() == 6)
    );
    assert_eq!(
        game.submit(
            game.observe(SF)
                .submission(Action::PlayCard { card: sixth })
        ),
        Err(Refusal::WrongDecision)
    );
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(NY),
        finished
    );

    let visitor = game.observe(SF);
    assert!(matches!(
        visitor.decision,
        Some(Decision::VisitorSave { .. })
    ));
    let before = fs::read(&path).unwrap();
    let mut reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.observe(SF), visitor);
    let decline = visitor.submission(Action::DeclineVisitorSave);
    reopened.submit(decline.clone()).unwrap();
    let result = reopened.observe(NY);
    assert_eq!(scores(&result), [5, 4]); // The triple scores NY's runners from second and third.
    assert_eq!(result.standing.unwrap().wins, [1, 0]);
    assert!(result.field.as_ref().unwrap().threatened.is_empty());
    assert_eq!(result.rosters, finished.rosters);
    assert_eq!(
        result.revenue.each_ref().map(|revenue| revenue.total),
        [9, 8]
    );
    assert_eq!(result.acting_manager, Some(SF));
    assert_eq!(result.order_chooser, Some(NY));
    let recorded = fs::read(&path).unwrap();
    assert_ne!(recorded, before);
    let mut reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.observe(NY), result);
    assert_eq!(reopened.submit(decline), Err(Refusal::StaleDecision));
    assert_eq!(
        reopened.submit(reopened.observe(SF).submission(Action::DeclineVisitorSave)),
        Err(Refusal::WrongDecision)
    );
    assert_eq!(fs::read(&path).unwrap(), recorded);

    let blind_path = dir.path().join("blind-save.json");
    fs::write(&blind_path, &before).unwrap();
    let mut blind = Game::open_game_one(&blind_path, None).unwrap();
    assert_eq!(
        blind.submit(visitor.submission(Action::PlayVisitorSave {
            source: PinchHitSource::OnDeck,
        })),
        Err(Refusal::VisitorSaveUnavailable)
    );
    assert_eq!(fs::read(&blind_path).unwrap(), before);
    blind
        .submit(visitor.submission(Action::PlayVisitorSave {
            source: PinchHitSource::Lineup,
        }))
        .unwrap();
    let saved = blind.observe(NY);
    assert_eq!(scores(&saved), [5, 2]); // ST-001's Glove cancels the only hit.
    assert_eq!(saved.game_one_end, Some(GameOneEnd::Decided { winner: SF }));
    assert_eq!(saved.rosters[0].dugout[0].card.identity.serial(), 1);
    assert_eq!(saved.rosters[0].lineup, visitor.rosters[0].lineup - 1);
    assert_eq!(saved.rosters[0].in_play, visitor.rosters[0].in_play);
    assert!(saved.field.as_ref().unwrap().threatened.is_empty());
}

#[test]
fn known_visitor_save_reopens_at_its_glove_choice_and_never_enters_in_play() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("save-glove.json");
    let mut game = Game::open_game_one(&path, Some(0)).unwrap();
    let reserve = |game: &mut Game, seat, index: usize, serial| {
        let view = game.observe(seat);
        let card = view.rosters[index]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .copied()
            .find(|card| card.identity.serial() == serial)
            .unwrap();
        game.submit(view.submission(Action::SetOnDeck { card }))
            .unwrap();
        card
    };
    let save_card = reserve(&mut game, SF, 0, 13);
    let ny_reserved = reserve(&mut game, NY, 1, 60);
    for (sf, ny) in [(2, 58), (9, 46), (15, 51), (3, 52), (14, 53), (1, 54)] {
        play_card(&mut game, SF, sf);
        play_card(&mut game, NY, ny);
        if ny == 46 {
            let view = game.observe(NY);
            let Some(Decision::Glove { targets }) = &view.decision else {
                panic!("NY's Glove has two boxes")
            };
            game.submit(view.submission(Action::CancelHit {
                target: targets[1].target,
            }))
            .unwrap();
        }
    }
    let visitor = game.observe(SF);
    let home = game.observe(NY);
    assert_eq!(visitor.rosters[0].on_deck, Some(save_card));
    assert_eq!(home.rosters[0].on_deck, None);
    assert_eq!(home.decision, None);
    let action = Action::PlayVisitorSave {
        source: PinchHitSource::OnDeck,
    };
    let before = fs::read(&path).unwrap();
    assert_eq!(
        game.submit(home.submission(action)),
        Err(Refusal::WrongSeat)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    game.submit(visitor.submission(action)).unwrap();

    let pending = game.observe(SF);
    let Some(Decision::Glove { targets }) = &pending.decision else {
        panic!("Save Glove must choose a box")
    };
    assert_eq!(
        targets
            .iter()
            .map(|target| target.target.number)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(pending.rosters[0].active, 15);
    assert!(pending.rosters[0].dugout.is_empty());
    assert_eq!(pending.rosters[0].on_deck_count, 0);
    assert_eq!(
        pending.field.as_ref().unwrap().play.unwrap().defender.card,
        save_card
    );
    assert_eq!(game.observe(NY).decision, None);
    assert_eq!(game.observe(NY).field, pending.field);
    let mut reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.observe(SF), pending);
    reopened
        .submit(pending.submission(Action::CancelHit {
            target: targets[1].target,
        }))
        .unwrap();
    let result = reopened.observe(SF);
    assert_eq!(scores(&result), [5, 3]);
    assert_eq!(result.rosters[0].in_play, visitor.rosters[0].in_play);
    assert_eq!(result.rosters[0].dugout[0].card, save_card);
    assert_eq!(result.rosters[0].active, 15);
    assert_eq!(
        result.revenue.each_ref().map(|revenue| revenue.total),
        [7, 7]
    );
    assert!(
        result.revenue[0]
            .contributions
            .iter()
            .all(|entry| entry.card != save_card)
    );
    assert!(result.field.as_ref().unwrap().threatened.is_empty());
    assert!(result.events.iter().any(|event| matches!(event, Event::GloveCancelled { threat, chosen: true, .. } if threat.target == targets[1].target)));

    let cleanup_path = dir.path().join("unused-reserves.json");
    fs::write(&cleanup_path, before).unwrap();
    let mut game = Game::open_game_one(&cleanup_path, None).unwrap();
    game.submit(visitor.submission(Action::DeclineVisitorSave))
        .unwrap();
    let sf = game.observe(SF);
    let ny = game.observe(NY);
    let final_runs = sf.final_runs.unwrap();
    assert_eq!(sf.decision, Some(Decision::PlaceOnDeck { card: save_card }));
    assert_eq!(
        ny.decision,
        Some(Decision::PlaceOnDeck { card: ny_reserved })
    );
    assert_eq!(sf.rosters[1].on_deck, None);
    assert_eq!(ny.rosters[0].on_deck, None);
    assert_eq!(sf.revenue, ny.revenue);
    assert_eq!(sf.revenue.each_ref().map(|r| r.total), [7, 7]);
    assert_eq!(
        game.submit(sf.submission(Action::OpenBuyRound)),
        Err(Refusal::WrongDecision)
    );
    let placed = ny.submission(Action::PlaceOnDeck {
        destination: OnDeckDestination::Dugout,
    });
    game.submit(placed.clone()).unwrap();
    assert_eq!(game.submit(placed), Err(Refusal::StaleDecision));
    assert_eq!(game.observe(SF).rosters[1].dugout[0].card, ny_reserved);
    let mut game = Game::open_game_one(&cleanup_path, None).unwrap();
    assert_eq!(game.observe(SF).decision, sf.decision);
    game.submit(game.observe(SF).submission(Action::PlaceOnDeck {
        destination: OnDeckDestination::Lineup,
    }))
    .unwrap();
    assert_eq!(
        cards(&saved_position(&cleanup_path)["clubs"][0]["lineup"]).last(),
        Some(&save_card)
    );
    assert!(
        !serde_json::to_string(&game.observe(NY))
            .unwrap()
            .contains("ST-013")
    );

    let final_scorebook = game.observe(SF);
    assert_eq!(scores(&final_scorebook), final_runs);
    assert_eq!(final_scorebook.decision, Some(Decision::OpenBuyRound));
    game.submit(final_scorebook.submission(Action::OpenBuyRound))
        .unwrap();
    let order = game.observe(NY);
    assert_eq!(order.final_runs, Some(final_runs));
    assert_eq!(order.order_chooser, Some(NY)); // Equal revenue and SF won.
    assert_eq!(order.decision, Some(Decision::ChooseOrder));
    assert_eq!(order.balances, [7, 7]);
    game.submit(order.submission(Action::ChooseOrder { first: SF }))
        .unwrap();
    for buyer in [SF, NY] {
        game.submit(game.observe(buyer).submission(Action::Pass))
            .unwrap();
    }
    let complete = Game::open_game_one(&cleanup_path, None)
        .unwrap()
        .observe(SF);
    assert_eq!(complete.standing.unwrap().home, NY);
    let next = complete.next_game.unwrap();
    assert_eq!((next.standing.home, next.first_player), (SF, NY));
    assert_eq!(complete.final_runs, Some(final_runs));
}

#[test]
fn regulation_earnings_fund_both_buy_orders_and_repeat_signing_from_one_slot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("regulation.json");
    let mut game = start_regulation(&path, 53);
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
    let final_scorebook = game.observe(SF);
    assert_eq!(scores(&final_scorebook), [4, 3]);
    assert_eq!(final_scorebook.standing.unwrap().wins, [1, 0]);
    let ledger = final_scorebook.revenue.each_ref().map(|team| {
        team.contributions
            .iter()
            .map(|entry| (entry.card.identity.serial(), entry.amount))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        ledger[0],
        [(1, 0), (4, 2), (3, 2), (12, 2), (5, 1), (14, 0)]
    );
    assert_eq!(
        ledger[1],
        [(59, 0), (53, 1), (49, 2), (52, 2), (58, 2), (55, 1)]
    );
    game.submit(final_scorebook.submission(Action::OpenBuyRound))
        .unwrap();
    let order = game.observe(SF);
    assert_eq!(order.order_chooser, Some(SF)); // SF earned less despite winning.
    assert_eq!(order.final_runs, Some([4, 3]));
    assert_eq!(order.balances, [7, 8]);
    let order_record = fs::read(path).unwrap();

    for first in [SF, NY] {
        let path = dir.path().join(first.abbreviation());
        fs::write(&path, &order_record).unwrap();
        let mut game = Game::open_game_one(&path, None).unwrap();
        game.submit(order.submission(Action::ChooseOrder { first }))
            .unwrap();
        assert_eq!(game.observe(NY).buyer, Some(first));
        if first == SF {
            game.submit(game.observe(SF).submission(Action::Pass))
                .unwrap();
        }
        let mut signed = Vec::new();
        for (purchase, refill, demote) in [(114, 65, 55), (65, 103, 58)] {
            let shopping = game.observe(NY);
            let offer = shopping.offers[4].as_ref().unwrap();
            assert_eq!(
                (offer.slot, offer.player.card.identity.serial(), offer.cost),
                (5, purchase, 4)
            );
            let before = fs::read(&path).unwrap();
            if purchase == 65 {
                let pricey = shopping.offers[2].as_ref().unwrap();
                assert_eq!(pricey.balance_after, None);
                assert_eq!(
                    game.submit(shopping.submission(Action::Sign {
                        slot: pricey.slot,
                        card: pricey.player.card,
                    })),
                    Err(Refusal::Unaffordable)
                );
                assert_eq!(fs::read(&path).unwrap(), before);
            }
            let sign = shopping.submission(Action::Sign {
                slot: offer.slot,
                card: offer.player.card,
            });
            game.submit(sign.clone()).unwrap();
            signed.push(offer.player.card);
            let pending = game.observe(NY);
            assert_eq!(pending.balance, if purchase == 114 { 4 } else { 0 });
            assert_eq!(
                pending.offers[4]
                    .as_ref()
                    .unwrap()
                    .player
                    .card
                    .identity
                    .serial(),
                refill
            );
            for slot in [0, 1, 2, 3, 5] {
                assert_eq!(
                    pending.offers[slot].as_ref().unwrap().player,
                    shopping.offers[slot].as_ref().unwrap().player
                );
            }
            let Some(Decision::Demote { eligible }) = &pending.decision else {
                panic!("signing owes one demotion");
            };
            assert_eq!(eligible.last().unwrap().identity.serial(), demote);
            let demote = pending.submission(Action::Demote {
                card: *eligible.last().unwrap(),
            });
            let before_demotion = fs::read(&path).unwrap();
            game = Game::open_game_one(&path, None).unwrap();
            assert_eq!(game.observe(NY), pending);
            assert_eq!(game.observe(SF).decision, None);
            assert_eq!(game.submit(sign), Err(Refusal::StaleDecision));
            assert_eq!(
                game.submit(pending.submission(Action::Demote {
                    card: *signed.last().unwrap()
                })),
                Err(Refusal::Ineligible)
            );
            assert_eq!(fs::read(&path).unwrap(), before_demotion);
            game.submit(demote.clone()).unwrap();
            assert_eq!(game.observe(NY).rosters[1].active, 15);
            let demoted = fs::read(&path).unwrap();
            assert_eq!(game.submit(demote), Err(Refusal::StaleDecision));
            assert_eq!(fs::read(&path).unwrap(), demoted);
        }
        game.submit(game.observe(NY).submission(Action::Pass))
            .unwrap();
        if first == NY {
            let sf = game.observe(SF);
            assert!(
                matches!(sf.decision, Some(Decision::Sign { ref affordable }) if !affordable.is_empty())
            );
            game.submit(sf.submission(Action::Pass)).unwrap();
        }
        game = Game::open_game_one(&path, None).unwrap();
        let complete = game.observe(SF);
        assert_eq!(complete.balances, [0, 0]);
        assert!(complete.events.contains(&Event::Passed {
            seat: SF,
            unspent: 7
        }));
        assert_eq!(complete.final_runs, Some([4, 3]));
        assert_eq!(
            game.observe(NY).rosters[0].dugout,
            complete.rosters[0].dugout
        );
        assert_eq!(
            game.observe(NY).rosters[1].dugout,
            complete.rosters[1].dugout
        );
        let next = complete.next_game.unwrap();
        assert_eq!(
            (
                next.standing.game,
                next.standing.home,
                next.first_player,
                next.standing.wins
            ),
            (2, NY, SF, [1, 0])
        );
        assert_eq!(
            complete.rosters.each_ref().map(|club| club.active),
            [15, 15]
        );
        let stored = saved_position(&path);
        for (index, lineup, dugout) in [
            (
                0,
                vec![7, 11, 6, 8, 15, 10, 2, 13, 9],
                vec![1, 4, 3, 12, 5, 14],
            ),
            (
                1,
                vec![50, 47, 48, 57, 56, 46, 60, 54, 51, 114, 65],
                vec![59, 53, 49, 52],
            ),
        ] {
            let club = &stored["clubs"][index];
            let serials = |zone: &str| {
                cards(&club[zone])
                    .iter()
                    .map(|c| c.identity.serial())
                    .collect::<Vec<_>>()
            };
            assert_eq!(serials("lineup"), lineup);
            assert_eq!(serials("dugout"), dugout);
            assert!(serials("in_play").is_empty());
        }
        let ny = &stored["clubs"][1];
        assert_eq!(cards(&ny["lineup"])[9..], signed);
        assert_eq!(
            cards(&ny["minor_leagues"]),
            final_scorebook.rosters[1].in_play[4..]
                .iter()
                .rev()
                .map(|player| player.card)
                .collect::<Vec<_>>()
        );
    }
}

fn tied_regulation(path: &Path, reserve_ny: bool) -> (Game, Card) {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let visitor = game.observe(SF);
    let reserved = visitor.rosters[0]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == 11)
        .unwrap();
    game.submit(visitor.submission(Action::SetOnDeck { card: reserved }))
        .unwrap();
    let home = game.observe(NY);
    let arrange = if reserve_ny {
        let card = held_card(&home, NY, 50);
        Action::SetOnDeck { card }
    } else {
        Action::KeepSix
    };
    game.submit(home.submission(arrange)).unwrap();
    let closer = if reserve_ny { 51 } else { 50 };
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, closer)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            play_card(&mut game, seat, serial);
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
    (game, reserved)
}

#[test]
fn offensive_save_can_cycle_with_no_threats_and_carries_both_tied_diamonds_forward() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("save-tie.json");
    let (mut game, reserved) = tied_regulation(&path, false);
    let visitor = game.observe(SF);
    let field = visitor.field.as_ref().unwrap();
    assert_eq!(scores(&visitor), [2, 2]);
    assert!(field.threatened.is_empty());
    assert_eq!(
        field.diamonds.map(|diamond| diamond
            .bases
            .map(|base| base.map(|runner| runner.card.identity.serial()))),
        [[None, Some(7), Some(10)], [Some(48), Some(54), Some(54)]]
    );
    let source = Action::PlayVisitorSave {
        source: PinchHitSource::OnDeck,
    };
    game.submit(visitor.submission(source)).unwrap();
    let result = game.observe(SF);
    for view in [&result, &game.observe(NY)] {
        assert!(matches!(&view.decision, Some(Decision::PlayCard { hand, .. }) if hand.len() == 3));
        assert_eq!(
            view.rosters.each_ref().map(|roster| roster.hand_count),
            [3, 3]
        );
    }
    assert_eq!(result.standing.unwrap().wins, [0, 0]);
    assert_eq!(result.field.as_ref().unwrap().diamonds, field.diamonds);
    assert_eq!(result.rosters[0].dugout[0].card, reserved);
    assert_eq!(result.rosters[0].in_play, visitor.rosters[0].in_play);
    assert!(
        matches!(&result.events[visitor.events.len()..], [Event::VisitorSavePlayed { card, .. }] if *card == reserved)
    );
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(SF),
        result
    );
}

#[test]
fn visitor_save_pick_off_removes_only_an_eligible_runner_before_the_triple() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("save-pick-off.json");
    let mut game = Game::open_game_one(&path, Some(0)).unwrap();
    let visitor = game.observe(SF);
    let reserved = visitor.rosters[0].hand.as_ref().unwrap()[2];
    assert_eq!(reserved.identity.serial(), 2);
    game.submit(visitor.submission(Action::SetOnDeck { card: reserved }))
        .unwrap();
    game.submit(game.observe(NY).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(1, 58), (9, 46), (15, 51), (3, 52), (14, 53), (13, 60)] {
        play_card(&mut game, SF, sf);
        play_card(&mut game, NY, ny);
        let view = game.observe(NY);
        if let Some(Decision::Glove { targets }) = &view.decision {
            game.submit(view.submission(Action::CancelHit {
                target: targets[1].target,
            }))
            .unwrap();
        }
    }
    let visitor = game.observe(SF);
    game.submit(visitor.submission(Action::PlayVisitorSave {
        source: PinchHitSource::OnDeck,
    }))
    .unwrap();
    let pending = game.observe(SF);
    assert_eq!(
        pending.decision,
        Some(Decision::RemoveRunners {
            effect: RunnerRemoval::PickOff { count: 1 },
            eligible: [false, true, true],
        })
    );
    let before = fs::read(&path).unwrap();
    let mut reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.observe(SF), pending);
    for bases in [[true, false, false], [false, true, true]] {
        assert_eq!(
            reopened.submit(pending.submission(Action::RemoveRunners { bases })),
            Err(Refusal::InvalidRunners)
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    reopened
        .submit(pending.submission(Action::RemoveRunners {
            bases: [false, false, true],
        }))
        .unwrap();
    let final_view = reopened.observe(NY);
    assert_eq!(final_view.rosters[0].dugout[0].card, reserved);
    assert_eq!(final_view.rosters[0].in_play, visitor.rosters[0].in_play);
    assert!(matches!(&final_view.events[pending.events.len()..], [
        Event::RunnersChosen { removed: [None, None, Some(_)], .. },
        Event::HitResolved { threat, runs: 1, .. },
        Event::GameFinished { .. },
    ] if threat.hit == Hit::Triple));
}

#[test]
fn clutch_precedes_hit_settlement_and_fastball_cancels_a_natural() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compulsory.json");
    let mut game = start_regulation(&path, 3);
    play_card(&mut game, SF, 8);
    play_card(&mut game, NY, 60);
    let before = game.observe(SF);
    let clutch = play_card(&mut game, SF, 11);
    let after = game.observe(NY);
    assert!(matches!(
        &after.events[before.events.len()..],
        [
            Event::CardPlayed { seat: SF, .. },
            Event::ImmediateHit { card, hit: Hit::Double, runs: 1, .. },
            Event::HitResolved { seat: NY, threat, runs: 0 },
            Event::ThreatsPlaced { seat: SF, count: 1, .. }
        ] if *card == clutch && threat.hit == Hit::Triple
    ));
    let field = after.field.as_ref().unwrap();
    assert_eq!(field.diamonds[0].bases[1].unwrap().card, clutch);
    assert_eq!(
        field.diamonds[1].bases[2].unwrap().card.identity.serial(),
        60
    );
    play_card(&mut game, NY, 57);
    let countered = game.observe(SF);
    assert!(matches!(
        &countered.events[after.events.len()..],
        [
            Event::CardPlayed { seat: NY, .. },
            Event::FastballCancelled { seat: NY },
            Event::ThreatsPlaced {
                seat: NY,
                count: 1,
                ..
            }
        ]
    ));
    assert_eq!(countered.field.unwrap().diamonds, field.diamonds);
}

#[test]
fn pick_off_targets_the_runner_from_the_exact_proxy_before_settling_hits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("same-face.json");
    let mut game = start_regulation(&path, 2);
    let ny = game.observe(NY);
    let Some(Decision::PlayCard { hand, .. }) = ny.decision else {
        panic!("NY visits in seed 2");
    };
    let donor = hand
        .iter()
        .find(|player| player.card.identity.serial() == 54)
        .unwrap();
    let proxy = hand
        .iter()
        .find(|player| player.card.identity.serial() == 55)
        .unwrap();
    assert_eq!(donor.name, proxy.name);
    assert_eq!(donor.printed_face, proxy.printed_face);
    assert_ne!(donor.card, proxy.card);
    assert_eq!(play_card(&mut game, NY, 55), proxy.card);
    assert!(
        game.observe(NY).rosters[1]
            .hand
            .as_ref()
            .unwrap()
            .contains(&donor.card)
    );

    play_card(&mut game, SF, 13);
    let field = game.observe(SF).field.unwrap();
    let target = HitBox {
        card: proxy.card,
        number: 1,
    };
    assert_eq!(field.threatened[0].target, target);
    game.submit(game.observe(SF).submission(Action::CancelHit { target }))
        .unwrap();
    play_card(&mut game, NY, 53);
    let sf = game.observe(SF);
    let pick_off = sf.rosters[0]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .find(|card| card.identity.serial() == 2)
        .unwrap();
    assert_eq!(
        sf.field.as_ref().unwrap().diamonds[1].bases[0]
            .unwrap()
            .card,
        proxy.card
    );
    game.submit(sf.submission(Action::PlayCard { card: *pick_off }))
        .unwrap();
    let pending = game.observe(SF);
    assert_eq!(pending.acting_manager, Some(SF));
    let live = pending.field.as_ref().unwrap();
    assert_eq!(live.threatened, sf.field.as_ref().unwrap().threatened);
    assert_eq!(live.diamonds, sf.field.as_ref().unwrap().diamonds);
    assert_eq!(game.observe(NY).decision, None);
    assert_eq!(
        pending.decision,
        Some(Decision::RemoveRunners {
            effect: RunnerRemoval::PickOff { count: 1 },
            eligible: [true, false, false],
        })
    );
    let remove_first = Action::RemoveRunners {
        bases: [true, false, false],
    };
    let before = fs::read(&path).unwrap();
    let mut reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.observe(SF), pending);
    for (submission, refused) in [
        (
            reopened.observe(NY).submission(remove_first),
            Refusal::WrongSeat,
        ),
        (sf.submission(remove_first), Refusal::StaleDecision),
        (
            pending.submission(Action::RemoveRunners {
                bases: [true, true, false],
            }),
            Refusal::InvalidRunners,
        ),
        (
            pending.submission(Action::RemoveRunners {
                bases: [false, true, false],
            }),
            Refusal::InvalidRunners,
        ),
    ] {
        assert_eq!(reopened.submit(submission), Err(refused));
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    reopened.submit(pending.submission(remove_first)).unwrap();
    let committed = reopened.observe(NY);
    assert_eq!(reopened.observe(SF).field, committed.field);
    let diamond = &committed.field.as_ref().unwrap().diamonds[1];
    assert_eq!(
        diamond.bases.map(|r| r.map(|r| r.card.identity.serial())),
        [None, Some(53), None]
    );
    assert!(matches!(&committed.events[pending.events.len()..], [
        Event::RunnersChosen { seat: SF, removed: [Some(runner), None, None], .. },
        Event::HitResolved { seat: NY, threat, runs: 0 },
        Event::ThreatsPlaced { seat: SF, count: 0, .. }
    ] if runner.card == proxy.card && threat.hit == Hit::Double));
    let after = fs::read(&path).unwrap();
    assert_eq!(
        reopened.submit(pending.submission(remove_first)),
        Err(Refusal::StaleDecision)
    );
    assert_eq!(fs::read(&path).unwrap(), after);
    let recovered = Game::recover_game_one(&path, dir.path().join("recovered.json")).unwrap();
    assert_eq!(recovered.observe(SF), pending);
}

#[test]
fn double_play_removes_only_selected_bases_before_the_pending_single() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("double-play.json");
    let mut game = start_regulation(&path, 7);
    let twins = play_card(&mut game, SF, 10); // Two Slow batters on one physical card.
    play_card(&mut game, NY, 60);
    let batter = play_card(&mut game, SF, 4);
    let defender = play_card(&mut game, NY, 56);
    let pending = game.observe(NY);
    assert_eq!(
        pending.decision,
        Some(Decision::RemoveRunners {
            effect: RunnerRemoval::DoublePlay,
            eligible: [true, true, false],
        })
    );
    let field = pending.field.as_ref().unwrap();
    assert_eq!(
        field.diamonds[0].bases.map(|r| r.map(|r| r.card)),
        [Some(twins), Some(twins), None]
    );
    assert_eq!(field.threatened[0].target.card, batter);
    assert_eq!(game.observe(SF).decision, None);
    let saved = fs::read(&path).unwrap();
    for (index, (bases, expected)) in [
        (
            [false, false, false],
            [Some(batter), Some(twins), Some(twins)],
        ),
        ([true, false, false], [Some(batter), None, Some(twins)]),
        ([false, true, false], [Some(batter), Some(twins), None]),
        ([true, true, false], [Some(batter), None, None]),
    ]
    .into_iter()
    .enumerate()
    {
        let branch = dir.path().join(format!("choice-{index}.json"));
        fs::write(&branch, &saved).unwrap();
        let mut attempt = Game::open_game_one(&branch, None).unwrap();
        assert_eq!(attempt.observe(NY), pending);
        attempt
            .submit(pending.submission(Action::RemoveRunners { bases }))
            .unwrap();
        let after = attempt.observe(SF);
        let result = after.field.as_ref().unwrap();
        assert_eq!(
            result.diamonds[0].bases.map(|r| r.map(|r| r.card)),
            expected
        );
        assert_eq!(result.diamonds[1], field.diamonds[1]);
        assert_eq!(result.threatened[0].target.card, defender);
        assert_eq!(result.diamonds[0].score, 0);
        assert_eq!(attempt.observe(NY).field, after.field);
    }
}

#[test]
fn double_play_excludes_fast_runners_while_pick_off_can_target_them() {
    use baseball_highlights_unfolded::{Diamond, Runner};
    // SF and NY starters have no Fast runner. Use the printed speeds of
    // Rizzuto, the SF Rookie Robot and the SF Veteran Natural for this rule.
    let runner = |identity: &str, speed| {
        Some(Runner {
            card: Card {
                identity: identity.parse().unwrap(),
                instance: identity[3..].parse().unwrap(),
            },
            speed,
        })
    };
    let diamond = Diamond {
        score: 0,
        bases: [
            runner("FA-062", RunnerSpeed::Fast),
            runner("ST-010", RunnerSpeed::Slow),
            runner("ST-013", RunnerSpeed::Average),
        ],
    };
    assert_eq!(
        RunnerRemoval::DoublePlay.eligible(&diamond),
        [false, true, true]
    );
    assert_eq!(
        RunnerRemoval::PickOff { count: 1 }.eligible(&diamond),
        [true; 3]
    );
}

#[test]
fn ny_pick_off_allows_only_one_of_two_occupied_bases() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one-of-two.json");
    let mut game = start_regulation(&path, 11);
    play_card(&mut game, SF, 15); // Two Average runners reach base.
    play_card(&mut game, NY, 52);
    play_card(&mut game, SF, 14); // The home run is still a threatened hit.
    play_card(&mut game, NY, 47);
    let pending = game.observe(NY);
    assert_eq!(
        pending.decision,
        Some(Decision::RemoveRunners {
            effect: RunnerRemoval::PickOff { count: 1 },
            eligible: [true, true, false],
        })
    );
    let saved = fs::read(&path).unwrap();
    assert_eq!(
        game.submit(pending.submission(Action::RemoveRunners {
            bases: [true, true, false]
        })),
        Err(Refusal::InvalidRunners)
    );
    assert_eq!(fs::read(&path).unwrap(), saved);
    game.submit(pending.submission(Action::RemoveRunners {
        bases: [false, true, false],
    }))
    .unwrap();
    let field = game.observe(SF).field.unwrap();
    assert_eq!(field.diamonds[0].score, 2);
    assert_eq!(field.diamonds[0].bases, [None; 3]);
}

#[test]
fn homes_sixth_play_finishes_its_glove_before_the_visitor_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("last-glove.json");
    let mut game = start_regulation(&path, 0);
    for (sf, ny) in [(2, 58), (9, 51), (3, 52), (14, 53), (13, 60), (15, 46)] {
        play_card(&mut game, SF, sf);
        play_card(&mut game, NY, ny);
    }
    let pending = game.observe(NY);
    let Some(Decision::Glove { targets }) = &pending.decision else {
        panic!("an empty hand must leave Home's Glove choice available");
    };
    assert!(pending.rosters.iter().all(|club| club.hand_count == 0));
    let mut reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.observe(NY), pending);
    reopened
        .submit(pending.submission(Action::CancelHit {
            target: targets[0].target,
        }))
        .unwrap();
    let finished = reopened.observe(SF);
    assert_eq!(finished.acting_manager, Some(SF));
    assert!(matches!(
        finished.decision,
        Some(Decision::VisitorSave { .. })
    ));
    let field = finished.field.unwrap();
    assert!(!field.glove_pending);
    assert_eq!(field.batting, NY);
    assert_eq!(field.threatened[0].hit, Hit::Single);
    assert_eq!(field.threatened[0].target.card.identity.serial(), 46);
}

fn held_card(view: &Observation, seat: Seat, serial: u8) -> Card {
    view.rosters
        .iter()
        .find(|roster| roster.seat == seat)
        .unwrap()
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap()
}

#[test]
fn first_extra_pair_discloses_nothing_until_both_commit_and_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.json");
    let (mut game, sf_on_deck) = tied_regulation(&path, true);
    game.submit(game.observe(SF).submission(Action::DeclineVisitorSave))
        .unwrap();
    let position = fs::read(&path).unwrap();
    let sf = game.observe(SF);
    let ny = game.observe(NY);
    assert_eq!(scores(&sf), [2, 2]);
    let selected = held_card(&ny, NY, 59);
    let on_deck = ny.rosters[1].on_deck.unwrap();
    let blind = *cards(&saved_position(&path)["clubs"][1]["lineup"])
        .last()
        .unwrap();
    let opposing = held_card(&sf, SF, 9);
    let mut reference = sf.clone();
    reference.extra_commitments = Some([false, true]);
    reference.acting_manager = Some(SF);
    reference.revision += 1;
    let reference = serde_json::to_vec(&reference).unwrap();
    for (label, first, revealed) in [
        ("hand", Action::PlayCard { card: selected }, selected),
        (
            "on-deck",
            Action::PinchHit {
                card: selected,
                source: PinchHitSource::OnDeck,
            },
            on_deck,
        ),
        (
            "blind",
            Action::PinchHit {
                card: selected,
                source: PinchHitSource::Lineup,
            },
            blind,
        ),
    ] {
        let fork = dir.path().join(format!("{label}.json"));
        fs::write(&fork, &position).unwrap();
        let mut game = Game::open_game_one(&fork, None).unwrap();
        game.submit(ny.submission(first)).unwrap();
        let committed = fs::read(&fork).unwrap();
        assert_eq!(serde_json::to_vec(&game.observe(SF)).unwrap(), reference);
        assert!(game.observe(NY).decision.is_none());
        assert_eq!(
            game.submit(sf.submission(Action::PlayCard { card: opposing })),
            Err(Refusal::StaleDecision)
        );
        assert_eq!(
            game.submit(game.observe(NY).submission(first)),
            Err(Refusal::WrongSeat)
        );
        let mut game = Game::open_game_one(&fork, None).unwrap();
        assert_eq!(fs::read(&fork).unwrap(), committed);
        assert_eq!(serde_json::to_vec(&game.observe(SF)).unwrap(), reference);
        game.submit(
            game.observe(SF)
                .submission(Action::PlayCard { card: opposing }),
        )
        .unwrap();
        let result = game.observe(SF);
        let field = result.field.as_ref().unwrap();
        if label != "blind" {
            assert_eq!(field.extra_pair, Some([opposing, revealed]));
        }
        assert_eq!(
            result.rosters.each_ref().map(|roster| roster.hand_count),
            [2, 2]
        );
        assert_complete_inventory(&saved_position(&fork));
        let events = &result.events[sf.events.len()..];
        assert!(events.contains(&Event::ExtraPairRevealed {
            cards: [opposing, revealed],
        }));
        if label == "hand" {
            assert_eq!(scores(&result), [5, 6]);
            assert_eq!(
                result.game_one_end,
                Some(GameOneEnd::Decided { winner: NY })
            );
            assert_eq!(result.standing.unwrap().wins, [0, 1]);
            assert!(matches!(
                events,
                [
                    Event::ExtraPairRevealed { .. },
                    Event::ThreatsPlaced {
                        seat: NY,
                        count: 1,
                        ..
                    },
                    Event::ThreatsPlaced {
                        seat: SF,
                        count: 2,
                        ..
                    },
                    Event::HitResolved {
                        seat: NY,
                        runs: 4,
                        ..
                    },
                    Event::HitResolved {
                        seat: SF,
                        runs: 1,
                        ..
                    },
                    Event::HitResolved {
                        seat: SF,
                        runs: 2,
                        ..
                    },
                    Event::GameFinished {
                        winner: NY,
                        runs: [5, 6]
                    }
                ]
            ));
        } else {
            assert_eq!(result.rosters[1].dugout.last().unwrap().card, selected);
        }
        if label == "blind" {
            assert_eq!(revealed.identity.serial(), 55);
            assert_eq!(scores(&result), [5, 5]);
            assert_eq!(result.game_one_end, None);
            assert_eq!(result.extra_commitments, Some([false; 2]));
        }
        if label == "on-deck" {
            assert!(
                matches!(&game.observe(NY).decision, Some(Decision::Glove { targets })
                if targets.len() == 2 && targets.iter().all(|target| target.target.card == opposing))
            );
            let pending = game.observe(NY);
            let Decision::Glove { targets } = pending.decision.as_ref().unwrap() else {
                unreachable!()
            };
            assert_eq!(
                Game::open_game_one(&fork, None).unwrap().observe(NY),
                pending
            );
            game.submit(pending.submission(Action::CancelHit {
                target: targets[0].target,
            }))
            .unwrap();
            assert_eq!(scores(&game.observe(NY)), [3, 2]);
            let ended = fs::read(&fork).unwrap();
            for (name, destination, zone) in [
                ("lineup", OnDeckDestination::Lineup, "lineup"),
                ("dugout", OnDeckDestination::Dugout, "dugout"),
            ] {
                let cleanup = dir.path().join(format!("place-{name}.json"));
                fs::write(&cleanup, &ended).unwrap();
                let mut game = Game::open_game_one(&cleanup, None).unwrap();
                let sf = game.observe(SF);
                let ny = game.observe(NY);
                assert_eq!(
                    sf.decision,
                    Some(Decision::PlaceOnDeck { card: sf_on_deck })
                );
                assert_eq!(ny.decision, None);
                assert_eq!(ny.rosters[0].on_deck, None);
                game.submit(sf.submission(Action::PlaceOnDeck { destination }))
                    .unwrap();
                let ready = game.observe(SF);
                assert_eq!(scores(&ready), [3, 2]);
                assert_eq!(ready.decision, Some(Decision::OpenBuyRound));
                let club = &saved_position(&cleanup)["clubs"][0];
                assert_eq!(cards(&club[zone]).last(), Some(&sf_on_deck));
                assert!(
                    !ready.revenue[0]
                        .contributions
                        .iter()
                        .any(|c| c.card == sf_on_deck)
                );
            }
        }
    }
}

#[test]
fn visitor_can_commit_first_and_the_pair_can_stay_tied_after_both_actions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.json");
    let (mut game, _) = tied_regulation(&path, false);
    game.submit(game.observe(SF).submission(Action::DeclineVisitorSave))
        .unwrap();
    let before = game.observe(SF);
    let sf = held_card(&before, SF, 13);
    let ny = held_card(&game.observe(NY), NY, 57);
    game.submit(before.submission(Action::PlayCard { card: sf }))
        .unwrap();
    assert_eq!(game.observe(NY).extra_commitments, Some([true, false]));
    let mut game = Game::open_game_one(&path, None).unwrap();
    game.submit(game.observe(NY).submission(Action::PlayCard { card: ny }))
        .unwrap();
    let after = game.observe(SF);
    assert_eq!(scores(&after), [2, 2]);
    assert_eq!(after.game_one_end, None);
    assert_eq!(after.extra_commitments, Some([false; 2]));
    assert!(after.field.as_ref().unwrap().extra_pair.is_none());
    assert_eq!(after.standing.unwrap().wins, [0, 0]);
    assert_eq!(
        after.rosters.each_ref().map(|roster| roster.hand_count),
        [2, 2]
    );
    assert_eq!(
        before.field.unwrap().diamonds,
        after.field.unwrap().diamonds
    );
    assert!(matches!(&after.events[before.events.len()..],
        [Event::ExtraPairRevealed { cards },
         Event::ThreatsPlaced { seat: NY, count: 1, .. },
         Event::ThreatsPlaced { seat: SF, count: 1, .. },
         Event::FastballCancelled { seat: NY },
         Event::GloveCancelled { seat: SF, threat, chosen: false }]
        if *cards == [sf, ny] && threat.target.card == ny));
}

fn extra_play(game: &mut Game, seat: Seat, serial: u8, source: Option<PinchHitSource>) {
    let view = game.observe(seat);
    let card = held_card(&view, seat, serial);
    let action = match source {
        Some(source) => Action::PinchHit { card, source },
        None => Action::PlayCard { card },
    };
    game.submit(view.submission(action)).unwrap();
}

#[test]
fn long_tie_recycles_each_clubs_supply_and_finishes_its_earned_buy_round() {
    use ExtraRecycleSource::{Dugout, PlayedExtraCards};
    use PinchHitSource::{Lineup, OnDeck};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long-tie.json");
    let branch = dir.path().join("resumed.json");
    let (mut game, _) = tied_regulation(&path, false);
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
    let before = game.observe(SF);
    assert_eq!(
        before.rosters.each_ref().map(|club| club.hand_count),
        [1, 1]
    );
    assert_eq!(before.rosters.each_ref().map(|club| club.lineup), [1, 2]);
    play_pair(&mut game, (1, None), (58, Some(Lineup)));

    let sf = game.observe(SF);
    let ny = game.observe(NY);
    // The two Gloves cancel the only threats before the refill. All four runners stay.
    assert_eq!(scores(&sf), [7, 7]);
    assert_eq!(
        sf.field.as_ref().unwrap().diamonds,
        before.field.unwrap().diamonds
    );
    let recycle = |seat, from, count, drawn| Event::ExtraLineupRecycled {
        seat,
        from,
        count,
        drawn,
    };
    assert!(sf.events.ends_with(&[
        recycle(SF, Dugout, 1, 1),
        recycle(SF, PlayedExtraCards, 6, 2),
        recycle(NY, Dugout, 2, 1),
    ]));
    let hand_serials = |view: &Observation, index: usize| {
        view.rosters[index]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .map(|card| card.identity.serial())
            .collect::<Vec<_>>()
    };
    assert_eq!(hand_serials(&sf, 0), [6, 14, 12]);
    assert_eq!(hand_serials(&ny, 1), [60, 59, 58]);
    assert!(sf.rosters[1].hand.is_none() && ny.rosters[0].hand.is_none());
    assert_eq!(
        sf.rosters.each_ref().map(|club| club.in_play.len()),
        [6, 12]
    );
    assert_complete_inventory(&saved_position(&path));

    extra_play(&mut game, SF, 6, Some(OnDeck));
    let waiting = game.observe(NY);
    let mut expected = ny;
    expected.revision += 1;
    expected.extra_commitments = Some([true, false]);
    expected.acting_manager = Some(NY);
    assert_eq!(waiting, expected);
    fs::copy(&path, &branch).unwrap();
    let mut resumed = Game::open_game_one(&branch, None).unwrap();
    assert_eq!(resumed.observe(NY), waiting);

    for session in [&mut game, &mut resumed] {
        extra_play(session, NY, 59, None);
        play_pair(session, (12, None), (58, None));
        play_pair(session, (14, None), (60, None));
        let view = session.observe(NY);
        assert_eq!(
            view.events.last(),
            Some(&recycle(NY, PlayedExtraCards, 9, 0))
        );
        assert_eq!(
            view.rosters.each_ref().map(|club| club.in_play.len()),
            [9, 6]
        );
        assert_eq!(hand_serials(&view, 1), [49, 57, 46]);
        for (sf, ny) in [(13, 49), (9, 57), (8, 46)] {
            play_pair(session, (sf, None), (ny, None));
        }
        let view = session.observe(SF);
        assert_eq!(view.events.last(), Some(&recycle(SF, Dugout, 1, 2)));
        assert_eq!(hand_serials(&view, 0), [1, 15, 6]);
        play_pair(session, (1, None), (60, None));
        play_pair(session, (15, None), (58, None));
    }

    assert_eq!(fs::read(&path).unwrap(), fs::read(&branch).unwrap());
    assert_complete_inventory(&saved_position(&path));
    let result = game.observe(SF);
    assert_eq!(result, resumed.observe(SF));
    // At 13–13, ST-015's two singles bring in three SF runners and ST-058's double brings in one for NY.
    assert_eq!(scores(&result), [16, 14]);
    assert_eq!(
        result.game_one_end,
        Some(GameOneEnd::Decided { winner: SF })
    );
    assert_eq!(result.standing.unwrap().wins, [1, 0]);
    assert_eq!(
        result.revenue.each_ref().map(|revenue| revenue.total),
        [18, 19]
    );
    assert_eq!(
        result
            .revenue
            .each_ref()
            .map(|revenue| revenue.contributions.len()),
        [14, 15]
    );
    assert_eq!(
        result.rosters.each_ref().map(|club| club.in_play.len()),
        [14, 11]
    );
    for (club, revenue) in result.rosters.iter().zip(&result.revenue) {
        let credited: BTreeSet<_> = revenue
            .contributions
            .iter()
            .map(|entry| entry.card.instance)
            .collect();
        assert_eq!(credited.len(), revenue.contributions.len());
        assert!(
            club.in_play
                .iter()
                .all(|player| credited.contains(&player.card.instance))
        );
    }
    let ny_recycled = result.revenue[1]
        .contributions
        .iter()
        .filter(|entry| {
            !result.rosters[1]
                .in_play
                .iter()
                .any(|player| player.card == entry.card)
        })
        .map(|entry| entry.card.identity.serial())
        .collect::<BTreeSet<_>>();
    assert_eq!(ny_recycled, BTreeSet::from([51, 55, 56, 59]));

    game.submit(result.submission(Action::OpenBuyRound))
        .unwrap();
    let order = game.observe(SF);
    assert_eq!(order.final_runs, Some([16, 14]));
    assert!(order.field.is_none());
    assert_eq!(order.order_chooser, Some(SF));
    assert_eq!(order.balances, [18, 19]);
    for (roster, serial) in order.rosters.iter().zip([6, 56]) {
        assert_eq!(roster.hand_count, 0);
        assert_eq!(roster.dugout.len(), 1);
        assert_eq!(roster.dugout[0].card.identity.serial(), serial);
    }
    game.submit(order.submission(Action::ChooseOrder { first: SF }))
        .unwrap();

    for (seat, price, signing, refill, last, count, unspent) in
        [(SF, 6, 104, 96, 15, 14, 12), (NY, 4, 96, 115, 58, 11, 15)]
    {
        let shopping = game.observe(seat);
        let offer = shopping.offers[4].as_ref().unwrap();
        assert_eq!(offer.player.card.identity.serial(), signing);
        assert_eq!(offer.cost, price);
        game.submit(shopping.submission(Action::Sign {
            slot: 5,
            card: offer.player.card,
        }))
        .unwrap();
        let pending = game.observe(seat);
        assert_eq!(
            pending.offers[4]
                .as_ref()
                .unwrap()
                .player
                .card
                .identity
                .serial(),
            refill
        );
        let Some(Decision::Demote { eligible }) = &pending.decision else {
            panic!("each signing requires one demotion");
        };
        assert_eq!(eligible.len(), count);
        let card = *eligible.last().unwrap();
        assert_eq!(card.identity.serial(), last);
        let pending_bytes = fs::read(&path).unwrap();
        game = Game::open_game_one(&path, None).unwrap();
        assert_eq!(game.observe(seat), pending);
        game.submit(pending.submission(Action::Demote { card }))
            .unwrap();
        let after_demotion = fs::read(&path).unwrap();

        let recovery = dir
            .path()
            .join(format!("{}-recovery.json", seat.abbreviation()));
        let mut recovered = Game::recover_game_one(&path, &recovery).unwrap();
        assert_eq!(fs::read(&recovery).unwrap(), pending_bytes);
        assert_eq!(recovered.observe(seat), pending);
        recovered
            .submit(pending.submission(Action::Demote { card }))
            .unwrap();
        assert_eq!(fs::read(&recovery).unwrap(), after_demotion);
        assert_eq!(fs::read(&path).unwrap(), after_demotion);
        game.submit(game.observe(seat).submission(Action::Pass))
            .unwrap();
        assert_eq!(
            game.observe(seat).events.last(),
            Some(&Event::Passed { seat, unspent })
        );
    }

    let final_bytes = fs::read(&path).unwrap();
    let completed = Game::open_game_one(&path, None).unwrap();
    for seat in [SF, NY] {
        let view = completed.observe(seat);
        assert_eq!(view.final_runs, Some([16, 14]));
        assert_eq!(view.balances, [0, 0]);
        assert_eq!(view.rosters.each_ref().map(|club| club.active), [15, 15]);
        let next = view.next_game.unwrap();
        assert_eq!(next.standing.game, 2);
        assert_eq!(next.standing.home, SF);
        assert_eq!(next.first_player, NY);
        assert_eq!(next.standing.wins, [1, 0]);
    }
    let stored = saved_position(&path);
    for (index, lineup, dugout, demoted) in [
        (
            0,
            vec![104],
            vec![6, 5, 3, 2, 10, 7, 4, 11, 12, 14, 13, 9, 8, 1],
            15,
        ),
        (
            1,
            vec![55, 51, 59, 96],
            vec![56, 52, 47, 53, 54, 48, 50, 49, 57, 46, 60],
            58,
        ),
    ] {
        let club = &stored["clubs"][index];
        let serials = |zone| {
            cards(&club[zone])
                .iter()
                .map(|card| card.identity.serial())
                .collect::<Vec<_>>()
        };
        assert_eq!(serials("lineup"), lineup);
        assert_eq!(serials("dugout"), dugout);
        assert_eq!(serials("minor_leagues"), [demoted]);
        assert!(serials("in_play").is_empty());
    }
    assert_eq!(fs::read(&path).unwrap(), final_bytes);
}
