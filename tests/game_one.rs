use baseball_highlights_unfolded::{
    Action, Card, Decision, Event, Game, Hit, HitBox, Observation, Refusal, RunnerRemoval,
    RunnerSpeed, Seat,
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
            .chain(cards(&club["hand"]));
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
    assert_eq!(finished.acting_manager, None);
    assert_eq!(finished.decision, None);
    assert_eq!(finished.standing.unwrap().wins, [0, 0]);
    assert!(
        finished
            .rosters
            .iter()
            .all(|club| club.hand_count == 0 && club.in_play.len() == 6)
    );
    assert_eq!(
        game.submit(finished.submission(Action::PlayCard { card: sixth })),
        Err(Refusal::WrongDecision)
    );
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(NY),
        finished
    );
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
    assert_eq!(finished.acting_manager, None);
    assert_eq!(finished.decision, None);
    let field = finished.field.unwrap();
    assert!(!field.glove_pending);
    assert_eq!(field.batting, NY);
    assert_eq!(field.threatened[0].hit, Hit::Single);
    assert_eq!(field.threatened[0].target.card.identity.serial(), 46);
}
