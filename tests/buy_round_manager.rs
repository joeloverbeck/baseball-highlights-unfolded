use baseball_highlights_unfolded::{
    Action, Card, Decision, Event, Game, GameResult, Observation, PinchHitSource, Refusal, Seat,
    Standing, Submission,
    manager::{
        ChoiceHost, ChoiceView, CompanionStore, DeliveryState, ManagerBinding, PublicSnapshot,
        Speaker, Table, TalkHost, companion_path,
    },
};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Instant};
use unfolded_record_replacement::previous_path;

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

struct TestTable {
    game: Game,
}

impl Table for TestTable {
    fn game(&self) -> &Game {
        &self.game
    }

    fn settled(&self) -> bool {
        true
    }

    fn commit(&mut self, submission: Submission) -> Result<(), Refusal> {
        self.game.submit(submission)
    }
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

fn send_choice(host: &mut ChoiceHost<usize>, table: &mut TestTable, req: Value) -> Value {
    let answers = host.receive(table, 1, &req.to_string(), Instant::now());
    answers
        .into_iter()
        .find(|(id, _)| *id == 1)
        .map(|(_, val)| val)
        .expect("choice request must yield an answer")
}

fn send_talk(host: &mut TalkHost<usize>, public: &PublicSnapshot, req: Value) -> Value {
    let answers = host.receive(public, 1, &req.to_string(), Instant::now());
    answers
        .into_iter()
        .find(|(id, _)| *id == 1)
        .map(|(_, val)| val)
        .expect("talk request must yield an answer")
}

fn send_human(
    host: &mut TalkHost<usize>,
    public: &PublicSnapshot,
    req: Value,
) -> Vec<(usize, Value)> {
    host.receive_human(public, 1, &req.to_string(), Instant::now())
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
fn seed_53_earned_buy_round_to_game_two_with_same_opposing_manager() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("seed-53-buy-round.json");
    let game = seed_53_buy_order(&save_path);
    let series = game.observe(SF).series;
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };
    let comp_path = companion_path(&save_path);
    let store = CompanionStore::open(&comp_path, &series, binding.clone()).unwrap();
    let mut table = TestTable { game };
    let mut choice_host: ChoiceHost<usize> = ChoiceHost::new(NY);
    let mut talk_host: TalkHost<usize> = TalkHost::new(store);

    // Join both isolated opposing-manager channels.
    let joined = send_choice(
        &mut choice_host,
        &mut table,
        json!({ "op": "join", "club": "new_york" }),
    );
    let ny_player = joined["player"].as_str().unwrap().to_owned();
    let public = PublicSnapshot::from_game(&table.game);
    let talk_joined = send_talk(&mut talk_host, &public, json!({ "op": "join" }));
    let talk_session = talk_joined["session"].as_str().unwrap().to_owned();

    // Earned Game 1 regulation result: SF 4-3 NY; SF earned less revenue and sets buying order.
    let sf_order = table.game.observe(SF);
    assert_eq!(sf_order.final_runs, Some([4, 3]));
    assert_eq!(sf_order.order_chooser, Some(SF));
    assert_eq!(sf_order.decision, Some(Decision::ChooseOrder));

    // SF lets NY buy first so NY exercises signing + refill + demotion through ChoiceHost.
    table
        .game
        .submit(sf_order.submission(Action::ChooseOrder { first: NY }))
        .unwrap();

    // NY signs FA-114 (Mini Motor CX) from slot 5 -> same-slot refill reveals FA-065 (Frankie Foxx).
    let ny_shop_1 = send_choice(
        &mut choice_host,
        &mut table,
        json!({ "op": "observe", "player": &ny_player }),
    );
    let ny_rev_1 = ny_shop_1["revision"].as_u64().unwrap();
    let ny_balance_before = ny_shop_1["view"]["balance"].as_u64().unwrap();
    let slot5_before = ny_shop_1["view"]["offers"][4]["player"]["card"]["identity"]
        .as_str()
        .unwrap()
        .to_owned();
    let slot5_cost = ny_shop_1["view"]["offers"][4]["cost"].as_u64().unwrap();
    assert_eq!(slot5_before, "FA-114");

    let signed_1 = send_choice(
        &mut choice_host,
        &mut table,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": &series,
            "revision": ny_rev_1,
            "id": "sign-slot-5-FA-114"
        }),
    );
    assert_eq!(signed_1["status"], "chosen");
    assert_eq!(
        signed_1["view"]["balance"].as_u64().unwrap(),
        ny_balance_before - slot5_cost
    );
    assert_eq!(
        signed_1["view"]["offers"][4]["player"]["card"]["identity"].as_str(),
        Some("FA-065"),
        "slot 5 must refill immediately with FA-065"
    );
    assert_eq!(signed_1["view"]["demotion_pending"], true);

    // Talk about the public signing in the Press Box (public-only snapshot, zero private leaks).
    let pub_after_sign = PublicSnapshot::from_game(&table.game);
    let (ex1, _) = talk_host
        .human_say(
            &pub_after_sign,
            "Bold pickup grabbing Mini Motor CX from slot 5 — who goes down to Minors?",
            Instant::now(),
        )
        .unwrap();
    let rep1 = send_talk(
        &mut talk_host,
        &pub_after_sign,
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": ex1,
            "text": "Speed wins Game 2, skip. Sending a rookie down to make room."
        }),
    );
    assert_eq!(rep1["status"], "replied");

    // NY makes the required demotion (ST-055).
    let demote_rev_1 = signed_1["revision"].as_u64().unwrap();
    let demoted_1 = send_choice(
        &mut choice_host,
        &mut table,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": &series,
            "revision": demote_rev_1,
            "id": "demote-ST-055"
        }),
    );
    assert_eq!(demoted_1["status"], "chosen");
    assert_eq!(demoted_1["view"]["demotion_pending"], false);

    // NY buys again (FA-065 Frankie Foxx from slot 5), demotes ST-058, then passes.
    let signed_2 = send_choice(
        &mut choice_host,
        &mut table,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": &series,
            "revision": demoted_1["revision"].as_u64().unwrap(),
            "id": "sign-slot-5-FA-065"
        }),
    );
    assert_eq!(signed_2["status"], "chosen");
    let demoted_2 = send_choice(
        &mut choice_host,
        &mut table,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": &series,
            "revision": signed_2["revision"].as_u64().unwrap(),
            "id": "demote-ST-058"
        }),
    );
    assert_eq!(demoted_2["status"], "chosen");
    let ny_passed = send_choice(
        &mut choice_host,
        &mut table,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": &series,
            "revision": demoted_2["revision"].as_u64().unwrap(),
            "id": "pass"
        }),
    );
    assert_eq!(ny_passed["status"], "chosen");

    // SF's turn to buy: sign an affordable player if eligible, demote, and pass.
    let sf_shop = table.game.observe(SF);
    let sf_signed_serial = if let Some(Decision::Sign { ref affordable }) = sf_shop.decision
        && let Some(offer) = sf_shop
            .offers
            .iter()
            .flatten()
            .find(|o| affordable.contains(&o.player.card))
    {
        let bought_serial = offer.player.card.identity.serial();
        table
            .game
            .submit(sf_shop.submission(Action::Sign {
                slot: offer.slot,
                card: offer.player.card,
            }))
            .unwrap();
        let sf_demote = table.game.observe(SF);
        let Some(Decision::Demote { eligible }) = &sf_demote.decision else {
            panic!("SF signing must require a demotion");
        };
        table
            .game
            .submit(sf_demote.submission(Action::Demote { card: eligible[0] }))
            .unwrap();
        Some(bought_serial)
    } else {
        None
    };
    table
        .game
        .submit(table.game.observe(SF).submission(Action::Pass))
        .unwrap();

    // Between games: Home/Visitor flips from Game 1 (SF Home) -> Game 2 (NY Home, SF Visitor).
    let sf_between = table.game.observe(SF);
    let next = sf_between.next_game.expect("between games state");
    assert_eq!(
        next.standing,
        Standing {
            game: 2,
            home: NY,
            wins: [1, 0],
        }
    );
    assert_eq!(next.first_player, SF);
    assert_eq!(sf_between.decision, Some(Decision::StartGame));

    // SF starts Game 2!
    table
        .game
        .submit(sf_between.submission(Action::StartGame))
        .unwrap();

    let sf_g2 = table.game.observe(SF);
    let ny_g2 = table.game.observe(NY);
    assert_eq!(sf_g2.field.as_ref().unwrap().home, NY);
    assert_eq!(sf_g2.field.as_ref().unwrap().acting, SF);
    assert_eq!(
        sf_g2.results,
        vec![GameResult {
            game: 1,
            home: SF,
            winner: SF,
            runs: [4, 3],
        }]
    );
    assert!(
        !sf_g2
            .current_game_events()
            .iter()
            .any(|event| matches!(event, Event::OpeningLineupRecycled { .. })),
        "Seed 53 Game 2 must deal from actual ordered Lineups without shuffling"
    );

    // Real acquisitions land directly in opening hands!
    assert_eq!(&hand_serials(&ny_g2, NY)[..2], &[65, 114]);
    if let Some(serial) = sf_signed_serial {
        assert_eq!(hand_serials(&sf_g2, SF)[0], serial);
    }

    // Legitimate private faces stay private across ChoiceView and PublicSnapshot!
    let ny_choice_g2 = serde_json::to_value(ChoiceView::for_game(&table.game, NY)).unwrap();
    let sf_choice_g2 = serde_json::to_value(ChoiceView::for_game(&table.game, SF)).unwrap();
    let pub_g2 = serde_json::to_value(PublicSnapshot::from_game(&table.game)).unwrap();
    assert!(ny_choice_g2["rosters"][0].get("hand").is_none());
    assert!(ny_choice_g2["rosters"][1]["hand"].as_array().unwrap().len() == 6);
    assert!(sf_choice_g2["rosters"][1].get("hand").is_none());
    assert!(sf_choice_g2["rosters"][0]["hand"].as_array().unwrap().len() == 6);
    assert!(pub_g2["rosters"][0].get("hand").is_none());
    assert!(pub_g2["rosters"][1].get("hand").is_none());

    // Transcript and manager binding stay intact across Game 2 start!
    assert_eq!(talk_host.record().manager, binding);
    assert_eq!(talk_host.record().transcript.len(), 2);
    assert_eq!(talk_host.record().transcript[0].speaker, Speaker::Human);
    assert_eq!(talk_host.record().transcript[1].speaker, Speaker::Manager);
}

#[test]
fn interrupt_after_signing_reopen_uncertain_delivery_retry_dismiss_and_previous_boundary_recovery()
{
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("seed-53-interrupt.json");
    let orig_prev = previous_path(&original);
    let orig_comp = companion_path(&original);
    let orig_comp_prev = previous_path(&orig_comp);

    let mut game = seed_53_buy_order(&original);
    game.submit(
        game.observe(SF)
            .submission(Action::ChooseOrder { first: NY }),
    )
    .unwrap();
    let rev_before_sign = game.revision();
    let balance_before_sign = game.observe(NY).balance;
    let slot5_card = game.observe(NY).offers[4].as_ref().unwrap().player.card;
    let slot5_cost = game.observe(NY).offers[4].as_ref().unwrap().cost;
    let series = game.observe(SF).series;
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };

    // Establish an earlier answered exchange at rev_before_sign so transcript has history
    // before the purchase boundary.
    let store = CompanionStore::open(&orig_comp, &series, binding.clone()).unwrap();
    let mut talk: TalkHost<usize> = TalkHost::new(store);
    let pub_before = PublicSnapshot::from_game(&game);
    let talk_session = send_talk(&mut talk, &pub_before, json!({ "op": "join" }))["session"]
        .as_str()
        .unwrap()
        .to_owned();
    let (ex_pre, _) = talk
        .human_say(&pub_before, "Good luck in the Buy Round!", Instant::now())
        .unwrap();
    let pre_reply = send_talk(
        &mut talk,
        &pub_before,
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": ex_pre,
            "text": "Appreciate it, skip — eyeing slot 5."
        }),
    );
    assert_eq!(pre_reply["status"], "replied");

    // Execute signing (moves baseball to rev_before_sign + 1 with pending demotion).
    game.submit(game.observe(NY).submission(Action::Sign {
        slot: 5,
        card: slot5_card,
    }))
    .unwrap();
    let rev_after_sign = game.revision();
    assert_eq!(rev_after_sign, rev_before_sign + 1);
    let pub_after_sign = PublicSnapshot::from_game(&game);

    // Send two human exchanges right after the signing while talk client is connected;
    // then interrupt/close before replies arrive!
    let (ex_retry, _) = talk
        .human_say(
            &pub_after_sign,
            "Big signing — who are you demoting?",
            Instant::now(),
        )
        .unwrap();
    let (ex_dismiss, _) = talk
        .human_say(
            &pub_after_sign,
            "Second question to dismiss after restart.",
            Instant::now(),
        )
        .unwrap();
    // Simulate client observing then disconnecting / table closing without replies.
    let _ = send_talk(
        &mut talk,
        &pub_after_sign,
        json!({ "op": "observe", "session": &talk_session }),
    );
    let _ = talk.close("Simulated interruption after signing");
    drop(talk);
    drop(game);

    // Reopen BOTH baseball save and companion store!
    let reopened_game = Game::open_game_one(&original, None).unwrap();
    assert_eq!(reopened_game.revision(), rev_after_sign);
    let ny_reopened = reopened_game.observe(NY);
    assert_eq!(ny_reopened.balance, balance_before_sign - slot5_cost);
    assert_eq!(
        ny_reopened.offers[4]
            .as_ref()
            .unwrap()
            .player
            .card
            .identity
            .serial(),
        65
    );
    assert!(matches!(
        ny_reopened.decision,
        Some(Decision::Demote { .. })
    ));

    let reopened_store = CompanionStore::open(&orig_comp, &series, binding.clone()).unwrap();
    let mut reopened_talk: TalkHost<usize> = TalkHost::new(reopened_store);
    let pending = &reopened_talk.record().pending_exchanges;
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0].exchange_id, ex_retry);
    assert_eq!(pending[0].delivery_state, DeliveryState::Uncertain);
    assert!(pending[0].uncertain_reason.is_some());
    assert_eq!(pending[1].exchange_id, ex_dismiss);
    assert_eq!(pending[1].delivery_state, DeliveryState::Uncertain);
    assert!(pending[1].uncertain_reason.is_some());

    // Reconnect a talk client, observe the uncertain pending exchanges, and wait without
    // replying: wait holds until explicit human Retry re-wakes under the SAME exchange_id!
    let pub_reopened = PublicSnapshot::from_game(&reopened_game);
    let talk_session_2 =
        send_talk(&mut reopened_talk, &pub_reopened, json!({ "op": "join" }))["session"]
            .as_str()
            .unwrap()
            .to_owned();
    let _ = send_talk(
        &mut reopened_talk,
        &pub_reopened,
        json!({ "op": "observe", "session": &talk_session_2 }),
    );
    let held_wait = reopened_talk.receive(
        &pub_reopened,
        42,
        &json!({ "op": "wait", "session": &talk_session_2 }).to_string(),
        Instant::now(),
    );
    assert!(
        held_wait.is_empty(),
        "observed uncertain exchanges hold until human Retry or Dismiss"
    );

    // Retry ex_retry via human-talk.sock -> resets to Pending and wakes waiting client with SAME exchange_id!
    let retry_answers = send_human(
        &mut reopened_talk,
        &pub_reopened,
        json!({ "op": "retry", "exchange_id": ex_retry }),
    );
    let human_ack = retry_answers
        .iter()
        .find(|(id, _)| *id == 1)
        .map(|(_, v)| v)
        .unwrap();
    assert_eq!(human_ack["status"], "retried");
    assert_eq!(human_ack["exchange_id"], ex_retry);
    let woken_talk = retry_answers
        .iter()
        .find(|(id, _)| *id == 42)
        .map(|(_, v)| v)
        .expect("waiting talk client must wake on retry");
    assert_eq!(woken_talk["status"], "exchange");
    assert_eq!(woken_talk["exchange"]["exchange_id"], ex_retry);
    assert_eq!(woken_talk["exchange"]["delivery_state"], "pending");

    // Manager replies once under the same exchange_id; any duplicate is refused!
    let retried_reply = send_talk(
        &mut reopened_talk,
        &pub_reopened,
        json!({
            "op": "reply",
            "session": &talk_session_2,
            "exchange_id": ex_retry,
            "text": "Sending ST-055 down after the restart."
        }),
    );
    assert_eq!(retried_reply["status"], "replied");
    let duplicate_reply = send_talk(
        &mut reopened_talk,
        &pub_reopened,
        json!({
            "op": "reply",
            "session": &talk_session_2,
            "exchange_id": ex_retry,
            "text": "Duplicate reply must be refused."
        }),
    );
    assert_eq!(duplicate_reply["status"], "refused");
    assert_eq!(duplicate_reply["reason"], "duplicate_exchange");

    // Dismiss ex_dismiss via human-talk.sock -> removed from pending, late reply refused as dismissed_exchange!
    let dismiss_answers = send_human(
        &mut reopened_talk,
        &pub_reopened,
        json!({ "op": "dismiss", "exchange_id": ex_dismiss }),
    );
    assert_eq!(dismiss_answers[0].1["status"], "dismissed");
    assert_eq!(dismiss_answers[0].1["exchange_id"], ex_dismiss);
    assert!(reopened_talk.record().pending_exchanges.is_empty());
    assert!(
        reopened_talk
            .record()
            .dismissed_exchanges
            .contains(&ex_dismiss)
    );
    let late_dismissed = send_talk(
        &mut reopened_talk,
        &pub_reopened,
        json!({
            "op": "reply",
            "session": &talk_session_2,
            "exchange_id": ex_dismiss,
            "text": "Too late after dismiss."
        }),
    );
    assert_eq!(late_dismissed["status"], "refused");
    assert_eq!(late_dismissed["reason"], "dismissed_exchange");
    drop(reopened_talk);
    drop(reopened_game);

    // Snapshot raw bytes of ALL original files before explicit previous-boundary recovery!
    let orig_bytes = fs::read(&original).unwrap();
    let orig_prev_bytes = fs::read(&orig_prev).unwrap();
    let orig_comp_bytes = fs::read(&orig_comp).unwrap();
    let orig_comp_prev_bytes = fs::read(&orig_comp_prev).unwrap();

    // Explicitly recover previous committed boundary (before the signing) into a fresh unused path!
    let fresh = dir.path().join("recovered-fresh.json");
    let fresh_comp = companion_path(&fresh);
    let mut recovered_game = Game::recover_game_one(&original, &fresh).unwrap();
    assert_eq!(recovered_game.revision(), rev_before_sign);
    let recovered_store =
        CompanionStore::recover(&orig_comp, &fresh_comp, &series, recovered_game.revision())
            .unwrap();
    let mut recovered_talk: TalkHost<usize> = TalkHost::new(recovered_store);

    // Recovered companion has coherent transcript (<= rev_before_sign), binding, mute setting,
    // and NO post-signing exchanges!
    assert_eq!(recovered_talk.record().manager, binding);
    assert!(!recovered_talk.record().muted);
    assert!(
        recovered_talk
            .record()
            .transcript
            .iter()
            .all(|msg| msg.baseball_revision <= rev_before_sign),
        "recovered transcript must stay coherent with recovered baseball revision"
    );
    assert!(
        recovered_talk
            .record()
            .pending_exchanges
            .iter()
            .all(|ex| ex.baseball_revision <= rev_before_sign),
        "recovered pending exchanges must not exceed recovered baseball revision"
    );
    assert_eq!(recovered_talk.record().transcript.len(), 2);
    assert!(recovered_talk.record().answered_exchanges.contains(&ex_pre));
    assert!(
        !previous_path(&fresh_comp).exists(),
        "fresh companion recovery must not create a spurious .previous backup"
    );

    // Re-playing the signing on the recovered path has exact single charge/refill semantics
    // and refuses duplicate reply on the earlier answered exchange!
    recovered_game
        .submit(recovered_game.observe(NY).submission(Action::Sign {
            slot: 5,
            card: slot5_card,
        }))
        .unwrap();
    let ny_replayed = recovered_game.observe(NY);
    assert_eq!(ny_replayed.balance, balance_before_sign - slot5_cost);
    assert_eq!(
        ny_replayed.offers[4]
            .as_ref()
            .unwrap()
            .player
            .card
            .identity
            .serial(),
        65
    );
    assert!(matches!(
        ny_replayed.decision,
        Some(Decision::Demote { .. })
    ));

    let pub_fresh = PublicSnapshot::from_game(&recovered_game);
    let fresh_session =
        send_talk(&mut recovered_talk, &pub_fresh, json!({ "op": "join" }))["session"]
            .as_str()
            .unwrap()
            .to_owned();
    let dup_pre = send_talk(
        &mut recovered_talk,
        &pub_fresh,
        json!({
            "op": "reply",
            "session": &fresh_session,
            "exchange_id": ex_pre,
            "text": "Cannot duplicate earlier answered exchange on recovered path."
        }),
    );
    assert_eq!(dup_pre["status"], "refused");
    assert_eq!(dup_pre["reason"], "duplicate_exchange");

    // ALL FOUR original files stayed byte-for-byte untouched!
    assert_eq!(fs::read(&original).unwrap(), orig_bytes);
    assert_eq!(fs::read(&orig_prev).unwrap(), orig_prev_bytes);
    assert_eq!(fs::read(&orig_comp).unwrap(), orig_comp_bytes);
    assert_eq!(fs::read(&orig_comp_prev).unwrap(), orig_comp_prev_bytes);

    // Pure-baseball-move fallback: when original.manager.json has NO .previous sidecar,
    // CompanionStore::recover projects original.manager.json into an unused destination cleanly
    // without touching original.manager.json, and refuses occupied/same paths.
    let single_save = dir.path().join("single-write.json");
    let single_comp = companion_path(&single_save);
    let mut single_game = seed_53_buy_order(&single_save);
    let single_series = single_game.observe(SF).series;
    let _single_store =
        CompanionStore::open(&single_comp, &single_series, binding.clone()).unwrap();
    assert!(!previous_path(&single_comp).exists());
    let single_comp_bytes = fs::read(&single_comp).unwrap();
    single_game
        .submit(
            single_game
                .observe(SF)
                .submission(Action::ChooseOrder { first: NY }),
        )
        .unwrap();
    let single_recovered = dir.path().join("single-recovered.json");
    let single_rec_comp = companion_path(&single_recovered);
    let rec_single_game = Game::recover_game_one(&single_save, &single_recovered).unwrap();
    let rec_single_store = CompanionStore::recover(
        &single_comp,
        &single_rec_comp,
        &single_series,
        rec_single_game.revision(),
    )
    .unwrap();
    assert_eq!(rec_single_store.record().manager, binding);
    assert_eq!(fs::read(&single_comp).unwrap(), single_comp_bytes);
    assert!(
        CompanionStore::recover(
            &single_comp,
            &single_rec_comp,
            &single_series,
            rec_single_game.revision(),
        )
        .is_err(),
        "recover must refuse an already-occupied destination"
    );
    assert!(
        CompanionStore::recover(
            &single_comp,
            &single_comp,
            &single_series,
            rec_single_game.revision(),
        )
        .is_err(),
        "recover must refuse overwriting the original companion"
    );
}

#[test]
fn seed_61_short_lineup_dugout_recycle_at_game_two_start_with_same_opposing_manager() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-61-short-lineup.json");
    let game = seed_61_completed_buy_round(&path);
    let series = game.observe(SF).series;
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };
    let comp_path = companion_path(&path);
    let store = CompanionStore::open(&comp_path, &series, binding.clone()).unwrap();
    let mut table = TestTable { game };
    let mut choice_host: ChoiceHost<usize> = ChoiceHost::new(NY);
    let mut talk_host: TalkHost<usize> = TalkHost::new(store);

    // Record Press Box exchange before Game 2 start.
    let pub_between = PublicSnapshot::from_game(&table.game);
    let talk_session = send_talk(&mut talk_host, &pub_between, json!({ "op": "join" }))["session"]
        .as_str()
        .unwrap()
        .to_owned();
    let (ex1, _) = talk_host
        .human_say(
            &pub_between,
            "Short Lineups heading into Game 2!",
            Instant::now(),
        )
        .unwrap();
    let rep1 = send_talk(
        &mut talk_host,
        &pub_between,
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": ex1,
            "text": "Fresh arms coming out of the Dugout."
        }),
    );
    assert_eq!(rep1["status"], "replied");

    // Verify short Lineups before Game 2 start (SF has 1 in Lineup / 14 in Dugout; NY has 4 / 11).
    let sf_between = table.game.observe(SF);
    assert_eq!(sf_between.rosters[0].lineup, 1);
    assert_eq!(sf_between.rosters[0].dugout.len(), 14);
    assert_eq!(sf_between.rosters[1].lineup, 4);
    assert_eq!(sf_between.rosters[1].dugout.len(), 11);

    // Opposing NY manager (next Visitor) starts Game 2 through ChoiceHost!
    let joined = send_choice(
        &mut choice_host,
        &mut table,
        json!({ "op": "join", "club": "new_york" }),
    );
    let ny_player = joined["player"].as_str().unwrap().to_owned();
    let start_rev = joined["revision"].as_u64().unwrap();
    let started = send_choice(
        &mut choice_host,
        &mut table,
        json!({
            "op": "choose",
            "player": &ny_player,
            "series": &series,
            "revision": start_rev,
            "id": "start-game"
        }),
    );
    assert_eq!(started["status"], "chosen");

    // Verify Dugout recycle triggered per printed rules for BOTH clubs!
    let sf_open = table.game.observe(SF);
    let ny_open = table.game.observe(NY);
    let game_one = GameResult {
        game: 1,
        home: NY,
        winner: SF,
        runs: [16, 14],
    };
    assert_eq!(sf_open.results, vec![game_one]);
    assert_eq!(
        sf_open.standing,
        Some(Standing {
            game: 2,
            home: SF,
            wins: [1, 0],
        })
    );
    assert_eq!(sf_open.field.as_ref().unwrap().home, SF);
    assert_eq!(sf_open.field.as_ref().unwrap().acting, NY);
    assert!(sf_open.events.ends_with(&[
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
    assert_eq!(hand_serials(&sf_open, SF)[0], 104); // Speedo 42
    assert_eq!(&hand_serials(&ny_open, NY)[..4], &[96, 59, 51, 55]);

    // Private hands stay private across ChoiceView and PublicSnapshot!
    let ny_choice = serde_json::to_value(ChoiceView::for_game(&table.game, NY)).unwrap();
    let sf_choice = serde_json::to_value(ChoiceView::for_game(&table.game, SF)).unwrap();
    let pub_open = serde_json::to_value(PublicSnapshot::from_game(&table.game)).unwrap();
    assert!(ny_choice["rosters"][0].get("hand").is_none());
    assert!(ny_choice["rosters"][1]["hand"].as_array().unwrap().len() == 6);
    assert!(sf_choice["rosters"][1].get("hand").is_none());
    assert!(sf_choice["rosters"][0]["hand"].as_array().unwrap().len() == 6);
    assert!(pub_open["rosters"][0].get("hand").is_none());
    assert!(pub_open["rosters"][1].get("hand").is_none());

    // Original Game 1 result, transcript, and manager binding stay intact!
    assert_eq!(talk_host.record().manager, binding);
    assert_eq!(talk_host.record().transcript.len(), 2);
    assert_eq!(
        talk_host.record().transcript[1].text,
        "Fresh arms coming out of the Dugout."
    );
}

#[test]
fn companion_recovery_preserves_committed_reply_trims_rolled_back_remark_and_falls_back_on_corrupt_active()
 {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("pure-baseball-recovery.json");
    let orig_comp = companion_path(&original);
    let orig_comp_prev = previous_path(&orig_comp);

    let mut game = seed_53_buy_order(&original);
    game.submit(
        game.observe(SF)
            .submission(Action::ChooseOrder { first: NY }),
    )
    .unwrap();
    let rev_n = game.revision();
    let series = game.observe(SF).series;
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };

    // Case (a): Reply committed at rev N -> pure baseball move at rev N+1 -> recover to rev N.
    // Note that committing the reply rotates orig_comp.previous (which still had ex1 pending!),
    // while active orig_comp has ex1 answered at rev N.
    let store = CompanionStore::open(&orig_comp, &series, binding.clone()).unwrap();
    let mut talk: TalkHost<usize> = TalkHost::new(store);
    let pub_n = PublicSnapshot::from_game(&game);
    let session = send_talk(&mut talk, &pub_n, json!({ "op": "join" }))["session"]
        .as_str()
        .unwrap()
        .to_owned();
    let (ex1, _) = talk
        .human_say(&pub_n, "Ready for slot 5?", Instant::now())
        .unwrap();
    let rep1 = send_talk(
        &mut talk,
        &pub_n,
        json!({
            "op": "reply",
            "session": &session,
            "exchange_id": ex1,
            "text": "Locked in on slot 5."
        }),
    );
    assert_eq!(rep1["status"], "replied");
    assert!(
        orig_comp_prev.exists(),
        "committing the reply must have rotated orig_comp.previous"
    );

    // Pure-baseball move advances game to rev N+1 without touching the companion store.
    let slot5_card = game.observe(NY).offers[4].as_ref().unwrap().player.card;
    game.submit(game.observe(NY).submission(Action::Sign {
        slot: 5,
        card: slot5_card,
    }))
    .unwrap();
    assert_eq!(game.revision(), rev_n + 1);
    let orig_comp_bytes = fs::read(&orig_comp).unwrap();
    let orig_comp_prev_bytes = fs::read(&orig_comp_prev).unwrap();

    // Recover to rev N -> must preserve committed reply at rev N, NOT reopen ex1 as pending/uncertain,
    // refuse duplicate reply on ex1, and create NO spurious dest.manager.json.previous!
    let dest_a = dir.path().join("recovered-a.json");
    let dest_a_comp = companion_path(&dest_a);
    let rec_game_a = Game::recover_game_one(&original, &dest_a).unwrap();
    assert_eq!(rec_game_a.revision(), rev_n);
    let rec_store_a =
        CompanionStore::recover(&orig_comp, &dest_a_comp, &series, rec_game_a.revision()).unwrap();
    assert!(
        !previous_path(&dest_a_comp).exists(),
        "fresh companion recovery must not create a spurious .previous sidecar"
    );
    assert_eq!(fs::read(&orig_comp).unwrap(), orig_comp_bytes);
    assert_eq!(fs::read(&orig_comp_prev).unwrap(), orig_comp_prev_bytes);

    let mut rec_talk_a: TalkHost<usize> = TalkHost::new(rec_store_a);
    assert_eq!(rec_talk_a.record().transcript.len(), 2);
    assert!(rec_talk_a.record().pending_exchanges.is_empty());
    assert!(rec_talk_a.record().answered_exchanges.contains(&ex1));
    assert!(rec_talk_a.uncertain_exchanges().is_empty());
    let pub_rec_a = PublicSnapshot::from_game(&rec_game_a);
    let rec_sess_a = send_talk(&mut rec_talk_a, &pub_rec_a, json!({ "op": "join" }))["session"]
        .as_str()
        .unwrap()
        .to_owned();
    let dup_a = send_talk(
        &mut rec_talk_a,
        &pub_rec_a,
        json!({
            "op": "reply",
            "session": &rec_sess_a,
            "exchange_id": ex1,
            "text": "Duplicate reply must stay refused after pure-baseball recovery."
        }),
    );
    assert_eq!(dup_a["status"], "refused");
    assert_eq!(dup_a["reason"], "duplicate_exchange");

    // Case (b): Remark delivered at rev N stays seen, while rolled-back remark at rev N+1 has
    // its remark_id trimmed so it can be re-issued cleanly on the recovered branch.
    let remark_n = send_talk(
        &mut talk,
        &pub_n,
        json!({
            "op": "remark",
            "session": &session,
            "remark_id": "keep-at-rev-n",
            "text": "Good inning before the buy."
        }),
    );
    assert_eq!(remark_n["status"], "remarked");
    let pub_n_plus_1 = PublicSnapshot::from_game(&game);
    let remark_n_plus_1 = send_talk(
        &mut talk,
        &pub_n_plus_1,
        json!({
            "op": "remark",
            "session": &session,
            "remark_id": "drop-at-rev-n-plus-1",
            "text": "Celebrated a rolled-back signing."
        }),
    );
    assert_eq!(remark_n_plus_1["status"], "remarked");
    assert!(
        talk.record()
            .seen_remarks
            .iter()
            .any(|id| id == "drop-at-rev-n-plus-1")
    );
    drop(talk);

    let dest_b = dir.path().join("recovered-b.json");
    let dest_b_comp = companion_path(&dest_b);
    let rec_game_b = Game::recover_game_one(&original, &dest_b).unwrap();
    assert_eq!(rec_game_b.revision(), rev_n);
    let rec_store_b =
        CompanionStore::recover(&orig_comp, &dest_b_comp, &series, rec_game_b.revision()).unwrap();
    assert!(!previous_path(&dest_b_comp).exists());
    assert!(
        rec_store_b
            .record()
            .seen_remarks
            .iter()
            .any(|id| id == "keep-at-rev-n")
    );
    assert!(
        !rec_store_b
            .record()
            .seen_remarks
            .iter()
            .any(|id| id == "drop-at-rev-n-plus-1"),
        "rolled-back remark_id at rev N+1 must be trimmed when recovering to rev N"
    );

    let mut rec_talk_b: TalkHost<usize> = TalkHost::new(rec_store_b);
    let pub_rec_b = PublicSnapshot::from_game(&rec_game_b);
    let rec_sess_b = send_talk(&mut rec_talk_b, &pub_rec_b, json!({ "op": "join" }))["session"]
        .as_str()
        .unwrap()
        .to_owned();
    let dup_kept = send_talk(
        &mut rec_talk_b,
        &pub_rec_b,
        json!({
            "op": "remark",
            "session": &rec_sess_b,
            "remark_id": "keep-at-rev-n",
            "text": "Should remain deduplicated."
        }),
    );
    assert_eq!(dup_kept["status"], "refused");
    assert_eq!(dup_kept["reason"], "duplicate_remark");
    let reissued = send_talk(
        &mut rec_talk_b,
        &pub_rec_b,
        json!({
            "op": "remark",
            "session": &rec_sess_b,
            "remark_id": "drop-at-rev-n-plus-1",
            "text": "Re-issued cleanly on the recovered branch."
        }),
    );
    assert_eq!(reissued["status"], "remarked");
    assert_eq!(reissued["remark_id"], "drop-at-rev-n-plus-1");

    // Case (c): Corrupt active .manager.json with valid .manager.json.previous falls back cleanly
    // to .previous without touching either original file and without creating dest.previous!
    let valid_prev_bytes = fs::read(&orig_comp_prev).unwrap();
    fs::write(&orig_comp, b"{corrupt active companion").unwrap();
    let corrupt_active_bytes = fs::read(&orig_comp).unwrap();

    let dest_c = dir.path().join("recovered-c.json");
    let dest_c_comp = companion_path(&dest_c);
    let rec_game_c = Game::recover_game_one(&original, &dest_c).unwrap();
    let rec_store_c =
        CompanionStore::recover(&orig_comp, &dest_c_comp, &series, rec_game_c.revision()).unwrap();
    assert_eq!(rec_store_c.record().manager, binding);
    assert!(
        rec_store_c.record().answered_exchanges.contains(&ex1),
        "fallback to valid .previous must recover the committed rev N reply"
    );
    assert!(
        rec_store_c
            .record()
            .seen_remarks
            .iter()
            .any(|id| id == "keep-at-rev-n"),
        "fallback to valid .previous must retain rev N remark_id"
    );
    assert!(
        !previous_path(&dest_c_comp).exists(),
        "fallback recovery must not create a spurious .previous sidecar"
    );
    assert_eq!(fs::read(&orig_comp).unwrap(), corrupt_active_bytes);
    assert_eq!(fs::read(&orig_comp_prev).unwrap(), valid_prev_bytes);
}
