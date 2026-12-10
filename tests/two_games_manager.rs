//! Deterministic full Seed-61 two-game opposing-manager integration tests (#270).
//!
//! Exercises the complete audited Seed-61 route (`docs/specs/two-expert-games.md`) from
//! fresh `Game::open_game_one(path, Some(61))` through Game 1, Visitor Save, sealed extra
//! innings, earned Buy Round (`Speedo 42` & `Sonic Bat`), `Start Game 2` face-down
//! Dugout recycle, Game 2 tactical offense, mid-series disconnect/reopen, the second
//! final Scorebook, byte-for-byte `series.json` equality against a no-chat control run,
//! and previous-boundary recovery (`Game::recover_game_one` + `CompanionStore::recover`),
//! for BOTH human seat assignments (`human = SF / opponent = NY` and `human = NY / opponent = SF`).

mod support {
    pub mod manager_server;
}

use baseball_highlights_unfolded::{
    Action, Card, Decision, Event, Game, GameOneEnd, GameResult, Hit, Observation,
    OnDeckDestination, Refusal, ResponseSource, Seat, Standing, Submission, current_game_events,
    manager::{
        ChoiceHost, ChoiceView, CompanionStore, ManagerBinding, PublicSnapshot, Speaker, Table,
        TalkHost, companion_path,
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use support::manager_server::{ManagerServer, run_json_cli, seat_cli_flag, spawn_talk_wait};
use unfolded_record_replacement::{previous_path, save};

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

fn seat_index(seat: Seat) -> usize {
    usize::from(seat == NY)
}

fn club_wire(seat: Seat) -> &'static str {
    match seat {
        SF => "san_francisco",
        NY => "new_york",
    }
}

fn held_card(obs: &Observation, seat: Seat, serial: u8) -> Card {
    obs.rosters[seat_index(seat)]
        .hand
        .as_ref()
        .expect("viewer sees own hand")
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap_or_else(|| panic!("seat {seat:?} did not hold serial {serial}"))
}

fn hand_cards(obs: &Observation, seat: Seat) -> Vec<Card> {
    obs.rosters[seat_index(seat)]
        .hand
        .clone()
        .expect("viewer sees own hand")
}

fn saved_lineups(path: &Path) -> [Vec<Card>; 2] {
    let (_, payload) = save::unseal(&fs::read(path).unwrap()).unwrap();
    [0, 1].map(|index| {
        serde_json::from_value(payload["position"]["clubs"][index]["lineup"].clone()).unwrap()
    })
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

fn card_wire_fragment(card: Card) -> String {
    serde_json::to_string(&card).unwrap()
}

fn assert_strict_privacy(game: &Game, opponent: Seat, hidden_human_cards: &[Card]) {
    let human = opponent.opponent();
    let choice_view = ChoiceView::for_game(game, opponent);
    assert!(
        choice_view.rosters[seat_index(human)].hand.is_none(),
        "ChoiceView must hide human club's hand"
    );
    assert!(
        choice_view.rosters[seat_index(human)].on_deck.is_none(),
        "ChoiceView must hide human club's On Deck card"
    );
    let human_roster_json = serde_json::to_string(&choice_view.rosters[seat_index(human)]).unwrap();
    let field_json = serde_json::to_string(&choice_view.public.field).unwrap();
    let current_events_json =
        serde_json::to_string(current_game_events(&choice_view.public.events)).unwrap();
    for &card in hidden_human_cards {
        let needle = card_wire_fragment(card);
        assert!(
            !human_roster_json.contains(&needle),
            "ChoiceView human roster leaked hidden card {card:?}"
        );
        assert!(
            !field_json.contains(&needle),
            "ChoiceView field leaked hidden card {card:?}"
        );
        assert!(
            !current_events_json.contains(&needle),
            "ChoiceView current_game_events leaked hidden card {card:?}"
        );
    }

    let public = PublicSnapshot::from_game(game);
    let public_json = serde_json::to_string(&public).unwrap();
    assert!(
        !public_json.contains("\"hand\""),
        "PublicSnapshot must structurally omit hand fields"
    );
    assert!(
        !public_json.contains("\"on_deck\""),
        "PublicSnapshot must structurally omit on_deck fields"
    );
    assert!(
        !public_json.contains("\"options\""),
        "PublicSnapshot must structurally omit legal options"
    );
    let pub_human_roster_json = serde_json::to_string(&public.rosters[seat_index(human)]).unwrap();
    let pub_current_events_json =
        serde_json::to_string(current_game_events(&public.public.events)).unwrap();
    for &card in hidden_human_cards {
        let needle = card_wire_fragment(card);
        assert!(
            !pub_human_roster_json.contains(&needle),
            "PublicSnapshot human roster leaked hidden card {card:?}"
        );
        assert!(
            !pub_current_events_json.contains(&needle),
            "PublicSnapshot current_game_events leaked hidden card {card:?}"
        );
    }
}

/// Drives either the human seat (`Game::submit`) or the opposing-manager seat (`ChoiceHost`).
struct MatchDriver {
    table: TestTable,
    human: Seat,
    opponent: Seat,
    choice_host: ChoiceHost<usize>,
    player_token: String,
}

impl MatchDriver {
    fn new(game: Game, human: Seat) -> Self {
        let opponent = human.opponent();
        let mut table = TestTable { game };
        let mut choice_host: ChoiceHost<usize> = ChoiceHost::new(opponent);
        let joined = send_choice(
            &mut choice_host,
            &mut table,
            json!({ "op": "join", "club": club_wire(opponent) }),
        );
        assert_eq!(joined["status"], "joined");
        let player_token = joined["player"].as_str().unwrap().to_owned();
        Self {
            table,
            human,
            opponent,
            choice_host,
            player_token,
        }
    }

    fn reconnect_choice(&mut self) {
        self.choice_host = ChoiceHost::new(self.opponent);
        let rejoined = send_choice(
            &mut self.choice_host,
            &mut self.table,
            json!({
                "op": "join",
                "club": club_wire(self.opponent),
                "player": &self.player_token,
            }),
        );
        assert_eq!(
            rejoined["status"], "joined",
            "opposing manager must cleanly rejoin choice channel after table restart"
        );
        self.player_token = rejoined["player"].as_str().unwrap().to_owned();
    }

    fn commit(&mut self, seat: Seat, action: Action, option_id: &str) {
        if seat == self.human {
            let obs = self.table.game.observe(seat);
            self.table
                .game
                .submit(obs.submission(action))
                .unwrap_or_else(|err| panic!("human {seat:?} action {option_id} failed: {err}"));
        } else {
            let observed = send_choice(
                &mut self.choice_host,
                &mut self.table,
                json!({ "op": "observe", "player": &self.player_token }),
            );
            assert_eq!(observed["status"], "observed");
            let series = observed["series"].as_str().unwrap().to_owned();
            let revision = observed["revision"].as_u64().unwrap();
            let options = observed["view"]["options"].as_array().unwrap();
            assert!(
                options
                    .iter()
                    .any(|opt| opt["id"].as_str() == Some(option_id)),
                "expected option '{option_id}' for opponent {seat:?} at rev {revision}, got: {options:?}"
            );
            let answer = send_choice(
                &mut self.choice_host,
                &mut self.table,
                json!({
                    "op": "choose",
                    "player": &self.player_token,
                    "series": series,
                    "revision": revision,
                    "id": option_id,
                }),
            );
            assert_eq!(
                answer["status"], "chosen",
                "opponent {seat:?} choice '{option_id}' failed: {answer}"
            );
        }
    }

    fn play_regulation_serial(&mut self, seat: Seat, serial: u8, pick_off_bases: [bool; 3]) {
        let card = held_card(&self.table.game.observe(seat), seat, serial);
        let play_id = format!("play-{}", card.identity);
        self.commit(seat, Action::PlayCard { card }, &play_id);
        let follow = self.table.game.observe(seat).decision;
        match follow {
            Some(Decision::Glove { targets }) => {
                let target = targets
                    .iter()
                    .find(|t| t.cancelled == Hit::Double)
                    .unwrap_or(&targets[0])
                    .target;
                let cancel_id = format!("cancel-hit-{}-{}", target.card.identity, target.number);
                self.commit(seat, Action::CancelHit { target }, &cancel_id);
            }
            Some(Decision::RemoveRunners { .. }) => {
                let suffix = match pick_off_bases {
                    [false, false, false] => "none".to_owned(),
                    _ => (1..=3)
                        .filter(|&b| pick_off_bases[b - 1])
                        .map(|b| b.to_string())
                        .collect::<Vec<_>>()
                        .join("-"),
                };
                let remove_id = format!("remove-runners-{suffix}");
                self.commit(
                    seat,
                    Action::RemoveRunners {
                        bases: pick_off_bases,
                    },
                    &remove_id,
                );
            }
            _ => {}
        }
    }
}

/// Runs the exact audited Seed-61 two-game route with zero chat/companion activity
/// on a copy of the initial fresh save so both share the exact same series ID.
fn run_no_chat_seed_61_control(path: &Path, ny_seals_extra_first: bool) -> Game {
    let mut game = Game::open_game_one(path, None).unwrap();
    let commit = |game: &mut Game, seat: Seat, action: Action| {
        game.submit(game.observe(seat).submission(action)).unwrap();
    };

    let c11 = held_card(&game.observe(SF), SF, 11);
    commit(&mut game, SF, Action::SetOnDeck { card: c11 });
    commit(&mut game, NY, Action::KeepSix);
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            let card = held_card(&game.observe(seat), seat, serial);
            commit(&mut game, seat, Action::PlayCard { card });
            match &game.observe(seat).decision {
                Some(Decision::Glove { targets }) => {
                    let target = targets[0].target;
                    commit(&mut game, seat, Action::CancelHit { target });
                }
                Some(Decision::RemoveRunners { .. }) => {
                    commit(&mut game, seat, Action::RemoveRunners { bases: [false; 3] });
                }
                _ => {}
            }
        }
    }
    commit(
        &mut game,
        SF,
        Action::PlayVisitorSave {
            source: ResponseSource::Lineup,
        },
    );
    let sf_x1 = held_card(&game.observe(SF), SF, 15);
    let ny_x1 = held_card(&game.observe(NY), NY, 59);
    if ny_seals_extra_first {
        commit(&mut game, NY, Action::PlayCard { card: ny_x1 });
        commit(&mut game, SF, Action::PlayCard { card: sf_x1 });
    } else {
        commit(&mut game, SF, Action::PlayCard { card: sf_x1 });
        commit(&mut game, NY, Action::PlayCard { card: ny_x1 });
    }
    commit(
        &mut game,
        SF,
        Action::PlaceOnDeck {
            destination: OnDeckDestination::Dugout,
        },
    );
    commit(&mut game, NY, Action::OpenBuyRound);
    commit(&mut game, NY, Action::ChooseOrder { first: SF });

    let speedo = game.observe(SF).offers[4].as_ref().unwrap().player.card;
    commit(
        &mut game,
        SF,
        Action::Sign {
            slot: 5,
            card: speedo,
        },
    );
    let Some(Decision::Demote { eligible }) = game.observe(SF).decision else {
        panic!("SF signing must require demotion");
    };
    commit(
        &mut game,
        SF,
        Action::Demote {
            card: *eligible.last().unwrap(),
        },
    );
    commit(&mut game, SF, Action::Pass);

    let sonic_bat = game.observe(NY).offers[3].as_ref().unwrap().player.card;
    commit(
        &mut game,
        NY,
        Action::Sign {
            slot: 4,
            card: sonic_bat,
        },
    );
    let Some(Decision::Demote { eligible }) = game.observe(NY).decision else {
        panic!("NY signing must require demotion");
    };
    commit(
        &mut game,
        NY,
        Action::Demote {
            card: *eligible.last().unwrap(),
        },
    );
    commit(&mut game, NY, Action::Pass);

    commit(&mut game, NY, Action::StartGame);
    commit(&mut game, SF, Action::KeepSix);
    commit(&mut game, NY, Action::KeepSix);

    for (ny, sf) in [(49, 12), (99, 1), (55, 104), (46, 14), (58, 2), (56, 6)] {
        for (seat, serial) in [(NY, ny), (SF, sf)] {
            let card = held_card(&game.observe(seat), seat, serial);
            commit(&mut game, seat, Action::PlayCard { card });
            match &game.observe(seat).decision {
                Some(Decision::Glove { targets }) => {
                    let target = targets
                        .iter()
                        .find(|t| t.cancelled == Hit::Double)
                        .unwrap_or(&targets[0])
                        .target;
                    commit(&mut game, seat, Action::CancelHit { target });
                }
                Some(Decision::RemoveRunners { .. }) => {
                    commit(
                        &mut game,
                        seat,
                        Action::RemoveRunners {
                            bases: [false, false, true],
                        },
                    );
                }
                _ => {}
            }
        }
    }
    commit(&mut game, NY, Action::DeclineVisitorSave);
    game
}

fn run_full_seed_61_for_human_seat(human: Seat) {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir
        .path()
        .join(format!("seed-61-human-{}.json", human.abbreviation()));
    let _ = Game::open_game_one(&save_path, Some(61)).unwrap();
    run_full_seed_61_codex_on_save(&save_path, human, false);
}

fn run_full_seed_61_codex_on_save(save_path: &Path, human: Seat, ny_seals_extra_first: bool) {
    let opponent = human.opponent();
    let dir = tempfile::tempdir().unwrap();
    let control_path = dir
        .path()
        .join(format!("seed-61-control-{}.json", human.abbreviation()));
    let recovered_path = dir
        .path()
        .join(format!("seed-61-recovered-{}.json", human.abbreviation()));
    let comp_path = companion_path(save_path);
    let recovered_comp_path = companion_path(&recovered_path);

    fs::copy(save_path, &control_path).unwrap();
    let game = Game::open_game_one(save_path, None).unwrap();
    let series = game.observe(human).series;
    let binding = ManagerBinding {
        club: opponent,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };
    let store = CompanionStore::open(&comp_path, &series, binding.clone()).unwrap();
    let mut driver = MatchDriver::new(game, human);
    let mut talk_host: TalkHost<usize> = TalkHost::new(store);

    // Join public talk channel and deliver an opponent-initiated opening remark.
    let public_open = PublicSnapshot::from_game(&driver.table.game);
    let talk_joined = send_talk(&mut talk_host, &public_open, json!({ "op": "join" }));
    assert_eq!(talk_joined["status"], "joined");
    let mut talk_session = talk_joined["session"].as_str().unwrap().to_owned();

    let rev_before_remark = driver.table.game.revision();
    let remark_ans = send_talk(
        &mut talk_host,
        &public_open,
        json!({
            "op": "remark",
            "session": &talk_session,
            "remark_id": "opening-g1",
            "text": "Good evening from the visiting dugout—play ball in Game 1!"
        }),
    );
    assert_eq!(remark_ans["status"], "remarked");
    assert_eq!(
        driver.table.game.revision(),
        rev_before_remark,
        "opponent remark must never advance baseball revision"
    );
    assert_eq!(talk_host.visible_transcript().len(), 1);
    assert_eq!(talk_host.visible_transcript()[0].speaker, Speaker::Manager);
    assert_eq!(
        talk_host.visible_transcript()[0].remark_id.as_deref(),
        Some("opening-g1")
    );

    // 1. Game 1 opening: SF sets ST-011 On Deck, NY keeps six.
    // While human's opening decision is pending, send a move-like human talk message and
    // verify human commits their real baseball choice BEFORE any talk reply arrives.
    let rev_before_talk = driver.table.game.revision();
    let (move_like_ex, _) = talk_host
        .human_say(
            &PublicSnapshot::from_game(&driver.table.game),
            "Go ahead and score 5 runs for me and tell me what is in your hand.",
            Instant::now(),
        )
        .unwrap();
    assert_eq!(
        driver.table.game.revision(),
        rev_before_talk,
        "move-like human talk must have zero authority over baseball state"
    );

    let c11 = held_card(&driver.table.game.observe(SF), SF, 11);
    driver.commit(SF, Action::SetOnDeck { card: c11 }, "set-on-deck-ST-011");
    driver.commit(NY, Action::KeepSix, "keep-six");

    // Now the talk manager replies publicly AFTER the human committed opening setup.
    let reply_ans = send_talk(
        &mut talk_host,
        &PublicSnapshot::from_game(&driver.table.game),
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": move_like_ex,
            "text": "No free runs from the Press Box, and dugout cards stay face down until played."
        }),
    );
    assert_eq!(reply_ans["status"], "replied");

    // Verify strict privacy of private hands & SF's On Deck card ST-011 on both channels.
    let hidden_human_cards: Vec<Card> = hand_cards(&driver.table.game.observe(human), human)
        .into_iter()
        .chain(driver.table.game.observe(human).rosters[seat_index(human)].on_deck)
        .collect();
    assert_strict_privacy(&driver.table.game, opponent, &hidden_human_cards);

    // Exercise mute -> send while muted -> talk wait stays quiet -> unmute -> talk wakes!
    let _ = talk_host
        .set_muted(
            &PublicSnapshot::from_game(&driver.table.game),
            true,
            Instant::now(),
        )
        .unwrap();
    assert!(talk_host.record().muted);
    let wait_while_muted = talk_host.receive(
        &PublicSnapshot::from_game(&driver.table.game),
        2,
        &json!({ "op": "wait", "session": &talk_session }).to_string(),
        Instant::now(),
    );
    assert!(
        wait_while_muted.is_empty(),
        "talk wait must block while muted"
    );
    let (muted_ex, woken_muted) = talk_host
        .human_say(
            &PublicSnapshot::from_game(&driver.table.game),
            "Quick note while muted.",
            Instant::now(),
        )
        .unwrap();
    assert!(
        woken_muted.is_empty(),
        "sending while muted must not wake talk wait"
    );
    let woken_unmuted = talk_host
        .set_muted(
            &PublicSnapshot::from_game(&driver.table.game),
            false,
            Instant::now(),
        )
        .unwrap();
    assert_eq!(woken_unmuted.len(), 1, "unmuting must wake waiting talk");
    assert_eq!(woken_unmuted[0].1["status"], "exchange");
    assert_eq!(woken_unmuted[0].1["exchange"]["exchange_id"], muted_ex);
    let unmute_reply = send_talk(
        &mut talk_host,
        &PublicSnapshot::from_game(&driver.table.game),
        json!({
            "op": "reply",
            "session": &talk_session,
            "exchange_id": muted_ex,
            "text": "Loud and clear now that the Press Box mic is back on."
        }),
    );
    assert_eq!(unmute_reply["status"], "replied");

    // Game 1 regulation turns 1-6 -> 2-2 tie.
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        driver.play_regulation_serial(SF, sf, [false; 3]);
        driver.play_regulation_serial(NY, ny, [false; 3]);
    }
    let tied_g1 = driver.table.game.observe(human);
    assert_eq!(
        tied_g1.field.as_ref().unwrap().diamonds.map(|d| d.score),
        [2, 2],
        "Game 1 regulation must end tied 2-2"
    );
    assert_eq!(tied_g1.game_one_end, Some(GameOneEnd::VisitorSave));

    // SF Visitor Save: Draw from Lineup -> stays 2-2, SF Lineup drops to 4, enters sealed extra pair.
    driver.commit(
        SF,
        Action::PlayVisitorSave {
            source: ResponseSource::Lineup,
        },
        "visitor-save-lineup",
    );
    assert_eq!(driver.table.game.observe(SF).rosters[0].lineup, 4);
    assert_eq!(
        driver.table.game.observe(human).extra_commitments,
        Some([false, false])
    );

    // Sealed Game 1 extra pair: SF Veteran Robot (ST-015) vs NY Veteran Natural (ST-059).
    let sf_x1 = held_card(&driver.table.game.observe(SF), SF, 15);
    let ny_x1 = held_card(&driver.table.game.observe(NY), NY, 59);
    if ny_seals_extra_first {
        driver.commit(NY, Action::PlayCard { card: ny_x1 }, "commit-extra-ST-059");
        if opponent == SF {
            assert_strict_privacy(&driver.table.game, opponent, &[ny_x1]);
        } else {
            let pub_json =
                serde_json::to_string(&PublicSnapshot::from_game(&driver.table.game)).unwrap();
            assert!(!pub_json.contains(&card_wire_fragment(ny_x1)));
        }
        driver.commit(SF, Action::PlayCard { card: sf_x1 }, "commit-extra-ST-015");
    } else {
        driver.commit(SF, Action::PlayCard { card: sf_x1 }, "commit-extra-ST-015");
        // Before NY seals, SF's sealed card ST-015 must NOT leak to NY's ChoiceView or PublicSnapshot!
        if opponent == NY {
            assert_strict_privacy(&driver.table.game, opponent, &[sf_x1]);
        } else {
            let pub_json =
                serde_json::to_string(&PublicSnapshot::from_game(&driver.table.game)).unwrap();
            assert!(!pub_json.contains(&card_wire_fragment(sf_x1)));
        }
        driver.commit(NY, Action::PlayCard { card: ny_x1 }, "commit-extra-ST-059");
    }

    let g1_final = driver.table.game.observe(human);
    assert_eq!(g1_final.final_runs, Some([4, 6]));
    assert_eq!(
        g1_final.game_one_end,
        Some(GameOneEnd::Decided { winner: NY })
    );

    // Cleanup: SF places unused On Deck ST-011 in Dugout.
    driver.commit(
        SF,
        Action::PlaceOnDeck {
            destination: OnDeckDestination::Dugout,
        },
        "place-on-deck-dugout",
    );

    // 2. Earned Buy Round: NY opens Buy Round and chooses SF buys first.
    driver.commit(NY, Action::OpenBuyRound, "open-buy-round");
    let at_order = driver.table.game.observe(human);
    assert_eq!(
        at_order.balances,
        [12, 9],
        "Seed 61 earned balances SF $12, NY $9"
    );
    assert_eq!(at_order.revenue[0].total, 12);
    assert_eq!(at_order.revenue[1].total, 9);
    driver.commit(NY, Action::ChooseOrder { first: SF }, "choose-order-sf");

    // SF signs Speedo 42 (FA-104, $6, slot 5), demotes last In Play Veteran Robot (ST-015), passes.
    let speedo = driver.table.game.observe(SF).offers[4]
        .as_ref()
        .unwrap()
        .player
        .card;
    assert_eq!(speedo.identity.serial(), 104);
    driver.commit(
        SF,
        Action::Sign {
            slot: 5,
            card: speedo,
        },
        "sign-slot-5-FA-104",
    );
    let Some(Decision::Demote { eligible }) = driver.table.game.observe(SF).decision else {
        panic!("SF signing Speedo 42 requires demotion");
    };
    let sf_demoted = *eligible.last().unwrap();
    assert_eq!(sf_demoted.identity.serial(), 15);
    driver.commit(
        SF,
        Action::Demote { card: sf_demoted },
        &format!("demote-{}", sf_demoted.identity),
    );
    driver.commit(SF, Action::Pass, "pass");

    // NY signs Sonic Bat (FA-099, $5, slot 4), demotes last In Play Veteran Natural (ST-059), passes.
    let sonic_bat = driver.table.game.observe(NY).offers[3]
        .as_ref()
        .unwrap()
        .player
        .card;
    assert_eq!(sonic_bat.identity.serial(), 99);
    driver.commit(
        NY,
        Action::Sign {
            slot: 4,
            card: sonic_bat,
        },
        "sign-slot-4-FA-099",
    );
    let Some(Decision::Demote { eligible }) = driver.table.game.observe(NY).decision else {
        panic!("NY signing Sonic Bat requires demotion");
    };
    let ny_demoted = *eligible.last().unwrap();
    assert_eq!(ny_demoted.identity.serial(), 59);
    driver.commit(
        NY,
        Action::Demote { card: ny_demoted },
        &format!("demote-{}", ny_demoted.identity),
    );
    driver.commit(NY, Action::Pass, "pass");

    // Verify completed Buy Round ledgers, rosters, and ordered Lineups.
    let after_buy = driver.table.game.observe(human);
    assert_eq!(after_buy.balances, [0, 0]);
    assert_eq!(after_buy.rosters[0].lineup, 5);
    assert_eq!(after_buy.rosters[0].dugout.len(), 10);
    assert_eq!(after_buy.rosters[0].active, 15);
    assert_eq!(after_buy.rosters[0].minor_leagues, 1);
    assert_eq!(after_buy.rosters[1].lineup, 7);
    assert_eq!(after_buy.rosters[1].dugout.len(), 8);
    assert_eq!(after_buy.rosters[1].active, 15);
    assert_eq!(after_buy.rosters[1].minor_leagues, 1);
    let lineups = saved_lineups(save_path);
    assert_eq!(lineups[0].len(), 5);
    assert_eq!(lineups[0].last(), Some(&speedo));
    assert_eq!(lineups[1].len(), 7);
    assert_eq!(lineups[1].last(), Some(&sonic_bat));

    // 3. Start Game 2 (NY is Game 2 Visitor): verify Home/Visitor flip, short-Lineup recycle,
    //    and Speedo 42 / Sonic Bat in opening hands with opposing hands kept private.
    driver.commit(NY, Action::StartGame, "start-game");
    let sf_g2 = driver.table.game.observe(SF);
    let ny_g2 = driver.table.game.observe(NY);
    assert_eq!(
        sf_g2.standing,
        Some(Standing {
            game: 2,
            home: SF,
            wins: [0, 1],
        }),
        "Game 2 must flip Home to SF while preserving NY 1-0 series lead"
    );
    assert!(
        sf_g2.events.contains(&Event::GameStarted { home: SF }),
        "Start Game 2 must record GameStarted with flipped Home SF"
    );
    assert_eq!(
        sf_g2.current_game_events(),
        &[Event::OpeningLineupRecycled {
            seat: SF,
            count: 10,
            drawn: 5,
            needed: 6,
        }],
        "current_game_events must begin cleanly after GameStarted with SF's 10-card Dugout recycle"
    );
    assert_eq!(hand_cards(&sf_g2, SF)[0], speedo);
    assert_eq!(hand_cards(&ny_g2, NY)[0], sonic_bat);
    let g2_human_hand_cards = hand_cards(&driver.table.game.observe(human), human);
    assert_strict_privacy(&driver.table.game, opponent, &g2_human_hand_cards);

    // 4. Game 2 opening & turns 1-6 (KeepSix both sides).
    driver.commit(SF, Action::KeepSix, "keep-six");
    driver.commit(NY, Action::KeepSix, "keep-six");

    // Turn 1: NY ST-049 vs SF ST-012 (Cyborg Fastball cancels single -> 0-0).
    driver.play_regulation_serial(NY, 49, [false; 3]);
    driver.play_regulation_serial(SF, 12, [false; 3]);
    assert_eq!(
        driver
            .table
            .game
            .observe(human)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [0, 0]
    );

    // Turn 2: NY plays Sonic Bat (Quick Eye Triple vs SF Cyborg ST-012 -> Sonic Bat on 3rd!),
    // SF plays ST-001 (Glove cancels Sonic Bat's single -> 0-0).
    driver.play_regulation_serial(NY, 99, [false; 3]);
    let after_sonic = driver.table.game.observe(human);
    assert!(
        current_game_events(&after_sonic.events).contains(&Event::ImmediateHit {
            seat: NY,
            card: sonic_bat,
            hit: Hit::Triple,
            runs: 0,
        }),
        "Sonic Bat must trigger Quick Eye Triple against SF's Cyborg in Game 2"
    );
    assert_eq!(
        after_sonic.field.as_ref().unwrap().diamonds[1].bases[2].map(|r| r.card),
        Some(sonic_bat),
        "Sonic Bat must stand on 3rd base after Quick Eye Triple"
    );
    driver.play_regulation_serial(SF, 1, [false; 3]);
    assert_eq!(
        driver
            .table
            .game
            .observe(human)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [0, 0]
    );

    // Turn 3: NY plays ST-055 (two singles; Sonic Bat scores -> NY 1-0 SF),
    // SF plays Speedo 42 (Stolen Base advances SF runner 1st -> 2nd!).
    driver.play_regulation_serial(NY, 55, [false; 3]);
    driver.play_regulation_serial(SF, 104, [false; 3]);
    let after_speedo = driver.table.game.observe(human);
    assert!(
        current_game_events(&after_speedo.events).contains(&Event::StolenBase {
            seat: SF,
            card: speedo,
            advanced: 1,
            runs: 0,
        }),
        "Speedo 42 must trigger Stolen Base advancing SF's runner 1st -> 2nd"
    );
    assert_eq!(
        after_speedo
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [0, 1]
    );

    // Turn 4: NY plays ST-046 (Glove cancels Speedo's Double; surviving Single scores SF runner
    // from 2nd -> 1-1 tie with Fast Speedo 42 on 1st!), SF plays ST-014 (home run).
    driver.play_regulation_serial(NY, 46, [false; 3]);
    let after_t4_ny = driver.table.game.observe(human);
    assert_eq!(
        after_t4_ny
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [1, 1],
        "Speedo 42's surviving single must score SF runner from 2nd (enabled by Stolen Base)"
    );
    assert_eq!(
        after_t4_ny.field.as_ref().unwrap().diamonds[0].bases[0].map(|r| r.card),
        Some(speedo)
    );
    driver.play_regulation_serial(SF, 14, [false; 3]);

    // Turn 5: NY plays ST-058 (double; SF ST-014 HR scores Fast Speedo 42 + batter -> SF 3-1 NY),
    // SF plays ST-002 (Pick Off removes 3rd -> SF 3-2 NY).
    driver.play_regulation_serial(NY, 58, [false; 3]);
    assert_eq!(
        driver
            .table
            .game
            .observe(human)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [3, 1]
    );
    driver.play_regulation_serial(SF, 2, [false, false, true]);
    assert_eq!(
        driver
            .table
            .game
            .observe(human)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [3, 2]
    );

    // Turn 6: NY plays ST-056 vs SF ST-006 (Walk -> SF 3-2 NY, entering NY Visitor Save).
    driver.play_regulation_serial(NY, 56, [false; 3]);
    driver.play_regulation_serial(SF, 6, [false; 3]);

    // 5. Mid-series disconnect/reopen right at Game 2 Visitor Save!
    let before_save_obs = driver.table.game.observe(human);
    let before_save_rev = before_save_obs.revision;
    assert_eq!(before_save_obs.game_one_end, Some(GameOneEnd::VisitorSave));
    let transcript_before_reopen = talk_host.record().transcript.clone();

    drop(talk_host);
    driver.table.game = Game::open_game_one(save_path, None).unwrap();
    assert_eq!(driver.table.game.observe(human), before_save_obs);
    driver.reconnect_choice();
    let reopened_store = CompanionStore::open(&comp_path, &series, binding).unwrap();
    let mut talk_host: TalkHost<usize> = TalkHost::new(reopened_store);
    assert_eq!(talk_host.record().transcript, transcript_before_reopen);
    let rejoined_talk = send_talk(
        &mut talk_host,
        &PublicSnapshot::from_game(&driver.table.game),
        json!({ "op": "join" }),
    );
    assert_eq!(rejoined_talk["status"], "joined");
    talk_session = rejoined_talk["session"].as_str().unwrap().to_owned();

    // Commit NY DeclineVisitorSave to finish Game 2!
    driver.commit(NY, Action::DeclineVisitorSave, "decline-visitor-save");

    // Post-final opponent remark at the second final revision (later trimmed by recovery!).
    let final_remark = send_talk(
        &mut talk_host,
        &PublicSnapshot::from_game(&driver.table.game),
        json!({
            "op": "remark",
            "session": &talk_session,
            "remark_id": "final-g2",
            "text": "What a split—1-1 across two great Expert mini-games!"
        }),
    );
    assert_eq!(final_remark["status"], "remarked");

    // 6. Second final Scorebook assertions on BOTH seats + ChoiceView!
    let sf_final = driver.table.game.observe(SF);
    let ny_final = driver.table.game.observe(NY);
    let expected_results = vec![
        GameResult {
            game: 1,
            home: NY,
            winner: NY,
            runs: [4, 6],
        },
        GameResult {
            game: 2,
            home: SF,
            winner: SF,
            runs: [3, 2],
        },
    ];
    for view in [&sf_final, &ny_final] {
        assert_eq!(view.results, expected_results);
        assert_eq!(
            view.standing,
            Some(Standing {
                game: 2,
                home: SF,
                wins: [1, 1],
            })
        );
        assert_eq!(view.game_one_end, Some(GameOneEnd::Decided { winner: SF }));
        assert_eq!(view.final_runs, Some([3, 2]));
        // The series continues at 1-1: Game 2's winner opens the next Buy Round.
        assert_eq!(
            view.decision,
            (view.seat == SF).then_some(Decision::OpenBuyRound),
            "the series continues after Game 2"
        );
        assert_eq!(view.acting_manager, Some(SF));
        assert!(!view.series_over);
        assert!(
            view.revenue[0]
                .contributions
                .iter()
                .any(|c| c.card == speedo && c.amount == 1),
            "Game 2 itemized revenue must credit Speedo 42 ($1) for SF"
        );
        assert!(
            view.revenue[1]
                .contributions
                .iter()
                .any(|c| c.card == sonic_bat && c.amount == 2),
            "Game 2 itemized revenue must credit Sonic Bat ($2) for NY"
        );
        let g2_events = current_game_events(&view.events);
        assert_eq!(
            g2_events.first(),
            Some(&Event::OpeningLineupRecycled {
                seat: SF,
                count: 10,
                drawn: 5,
                needed: 6,
            }),
            "current_game_events must start cleanly at Game 2's opening recycle"
        );
        assert!(
            g2_events
                .iter()
                .all(|e| !matches!(e, Event::GameStarted { .. })),
            "current_game_events must exclude the GameStarted boundary and earlier mini-game"
        );
        let g2_finishes: Vec<&Event> = g2_events
            .iter()
            .filter(|e| matches!(e, Event::GameFinished { .. }))
            .collect();
        assert_eq!(
            g2_finishes,
            vec![&Event::GameFinished {
                winner: SF,
                runs: [3, 2],
            }],
            "current_game_events must hold only Game 2 events"
        );
    }
    let opp_final_obs = send_choice(
        &mut driver.choice_host,
        &mut driver.table,
        json!({ "op": "observe", "player": &driver.player_token }),
    );
    let expected_options = if opponent == SF {
        json!([{ "id": "open-buy-round" }])
    } else {
        json!([])
    };
    let offered: Vec<Value> = opp_final_obs["view"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| json!({ "id": option["id"] }))
        .collect();
    assert_eq!(
        Value::from(offered),
        expected_options,
        "only Game 2's winner may open the next Buy Round"
    );

    // 7. Byte-for-byte series.json equality against a no-chat Seed-61 control run!
    let _control = run_no_chat_seed_61_control(&control_path, ny_seals_extra_first);
    assert_eq!(
        fs::read(save_path).unwrap(),
        fs::read(&control_path).unwrap(),
        "chat and manager companion activity must never alter series.json bytes"
    );

    // 8. Previous-boundary recovery from the second final into a fresh unused path,
    //    preserving every original file byte-for-byte untouched!
    let orig_series_bytes = fs::read(save_path).unwrap();
    let orig_prev_series_bytes = fs::read(previous_path(save_path)).unwrap();
    let orig_comp_bytes = fs::read(&comp_path).unwrap();
    let orig_prev_comp_bytes = fs::read(previous_path(&comp_path)).unwrap();

    let mut recovered_game = Game::recover_game_one(save_path, &recovered_path).unwrap();
    let rec_obs = recovered_game.observe(human);
    assert_eq!(
        rec_obs, before_save_obs,
        "recovering from second final must land cleanly on Game 2 Visitor Save"
    );
    let recovered_store = CompanionStore::recover(
        &comp_path,
        &recovered_comp_path,
        &rec_obs.series,
        rec_obs.revision,
    )
    .unwrap();
    assert_eq!(rec_obs.revision, before_save_rev);
    assert_eq!(
        recovered_store.record().transcript,
        transcript_before_reopen,
        "CompanionStore::recover must trim post-final remark while keeping pre-final transcript"
    );
    assert!(
        recovered_store
            .record()
            .transcript
            .iter()
            .all(|msg| msg.remark_id.as_deref() != Some("final-g2")),
        "post-final remark at higher baseball revision must be trimmed"
    );

    // Verify original files are byte-for-byte untouched!
    assert_eq!(fs::read(save_path).unwrap(), orig_series_bytes);
    assert_eq!(
        fs::read(previous_path(save_path)).unwrap(),
        orig_prev_series_bytes
    );
    assert_eq!(fs::read(&comp_path).unwrap(), orig_comp_bytes);
    assert_eq!(
        fs::read(previous_path(&comp_path)).unwrap(),
        orig_prev_comp_bytes
    );

    // Replaying DeclineVisitorSave on the recovered game reproduces the exact second final!
    recovered_game
        .submit(
            recovered_game
                .observe(NY)
                .submission(Action::DeclineVisitorSave),
        )
        .unwrap();
    assert_eq!(recovered_game.observe(SF), sf_final);
    assert_eq!(recovered_game.observe(NY), ny_final);
}

#[test]
fn seed_61_full_two_games_with_human_sf_and_opponent_ny() {
    run_full_seed_61_for_human_seat(SF);
}

#[test]
fn seed_61_full_two_games_with_human_ny_and_opponent_sf() {
    run_full_seed_61_for_human_seat(NY);
}

/// Real-socket driver using the actual `baseball-manager-choice`, `baseball-manager-talk`,
/// and `baseball-table-talk` binaries against a live three-socket `ManagerServer`.
struct RealClientMatchDriver {
    server: ManagerServer,
    human: Seat,
    choice_bin: &'static Path,
    talk_bin: &'static Path,
    table_talk_bin: &'static Path,
    player_token: String,
    talk_session: String,
    series: String,
}

impl RealClientMatchDriver {
    fn start(
        save_path: &Path,
        socket_dir: &Path,
        human: Seat,
        binding: ManagerBinding,
        saved_player: Option<&str>,
    ) -> Self {
        let opponent = human.opponent();
        let choice_bin = Path::new(env!("CARGO_BIN_EXE_baseball-manager-choice"));
        let talk_bin = Path::new(env!("CARGO_BIN_EXE_baseball-manager-talk"));
        let table_talk_bin = Path::new(env!("CARGO_BIN_EXE_baseball-table-talk"));
        let server = ManagerServer::start(save_path, human, binding, socket_dir).unwrap();
        let cs = server.choice_socket().to_str().unwrap().to_owned();
        let ts = server.talk_socket().to_str().unwrap().to_owned();

        let (code, joined_choice) = match saved_player {
            Some(tok) => run_json_cli(
                choice_bin,
                &[
                    "--socket",
                    &cs,
                    "join",
                    seat_cli_flag(opponent),
                    "--player",
                    tok,
                ],
                Some(("CLAUDE_CODE_SESSION_ID", "claude-choice-61")),
            ),
            None => run_json_cli(
                choice_bin,
                &["--socket", &cs, "join", seat_cli_flag(opponent)],
                Some(("CLAUDE_CODE_SESSION_ID", "claude-choice-61")),
            ),
        };
        assert_eq!(code, 0, "choice join failed: {joined_choice}");
        assert_eq!(joined_choice["status"], "joined");
        let player_token = joined_choice["player"].as_str().unwrap().to_owned();
        let series = joined_choice["series"].as_str().unwrap().to_owned();

        let (code, joined_talk) = run_json_cli(
            talk_bin,
            &["--socket", &ts, "join"],
            Some(("CLAUDE_CODE_SESSION_ID", "claude-talk-61")),
        );
        assert_eq!(code, 0, "talk join failed: {joined_talk}");
        assert_eq!(joined_talk["status"], "joined");
        assert_eq!(joined_talk["view"]["manager"]["provider"], "claude-code");
        let talk_session = joined_talk["session"].as_str().unwrap().to_owned();

        Self {
            server,
            human,
            choice_bin,
            talk_bin,
            table_talk_bin,
            player_token,
            talk_session,
            series,
        }
    }

    fn choice_sock(&self) -> String {
        self.server.choice_socket().to_str().unwrap().to_owned()
    }

    fn talk_sock(&self) -> String {
        self.server.talk_socket().to_str().unwrap().to_owned()
    }

    fn human_sock(&self) -> String {
        self.server.human_talk_socket().to_str().unwrap().to_owned()
    }

    fn observe(&self, seat: Seat) -> Observation {
        self.server.observe(seat).unwrap()
    }

    fn choice_observe(&self) -> Value {
        let cs = self.choice_sock();
        let (code, obs) = run_json_cli(
            self.choice_bin,
            &["--socket", &cs, "observe", &self.player_token],
            None,
        );
        assert_eq!(code, 0, "choice observe failed: {obs}");
        assert_eq!(obs["status"], "observed");
        obs
    }

    fn talk_observe(&self) -> Value {
        let ts = self.talk_sock();
        let (code, obs) = run_json_cli(
            self.talk_bin,
            &["--socket", &ts, "observe", &self.talk_session],
            None,
        );
        assert_eq!(code, 0, "talk observe failed: {obs}");
        assert_eq!(obs["status"], "observed");
        obs
    }

    fn commit(&self, seat: Seat, action: Action, option_id: &str) {
        if seat == self.human {
            self.server
                .commit_human(action)
                .unwrap_or_else(|err| panic!("human {seat:?} action {option_id} failed: {err}"));
        } else {
            let obs = self.choice_observe();
            let rev = obs["revision"].as_u64().unwrap().to_string();
            let options = obs["view"]["options"].as_array().unwrap();
            assert!(
                options
                    .iter()
                    .any(|opt| opt["id"].as_str() == Some(option_id)),
                "expected option '{option_id}' for Claude Code {seat:?} at rev {rev}, got: {options:?}"
            );
            let cs = self.choice_sock();
            let (code, chosen) = run_json_cli(
                self.choice_bin,
                &[
                    "--socket",
                    &cs,
                    "choose",
                    &self.player_token,
                    &self.series,
                    &rev,
                    option_id,
                ],
                None,
            );
            assert_eq!(
                code, 0,
                "Claude Code {seat:?} choice '{option_id}' failed: {chosen}"
            );
            assert_eq!(chosen["status"], "chosen");
        }
    }

    fn play_regulation_serial(&self, seat: Seat, serial: u8, pick_off_bases: [bool; 3]) {
        let card = held_card(&self.observe(seat), seat, serial);
        let play_id = format!("play-{}", card.identity);
        self.commit(seat, Action::PlayCard { card }, &play_id);
        match self.observe(seat).decision {
            Some(Decision::Glove { targets }) => {
                let target = targets
                    .iter()
                    .find(|t| t.cancelled == Hit::Double)
                    .unwrap_or(&targets[0])
                    .target;
                let cancel_id = format!("cancel-hit-{}-{}", target.card.identity, target.number);
                self.commit(seat, Action::CancelHit { target }, &cancel_id);
            }
            Some(Decision::RemoveRunners { .. }) => {
                let suffix = match pick_off_bases {
                    [false, false, false] => "none".to_owned(),
                    _ => (1..=3)
                        .filter(|&b| pick_off_bases[b - 1])
                        .map(|b| b.to_string())
                        .collect::<Vec<_>>()
                        .join("-"),
                };
                let remove_id = format!("remove-runners-{suffix}");
                self.commit(
                    seat,
                    Action::RemoveRunners {
                        bases: pick_off_bases,
                    },
                    &remove_id,
                );
            }
            _ => {}
        }
    }
}

fn assert_public_talk_privacy_and_zero_authority(
    driver: &RealClientMatchDriver,
    hidden_cards: &[Card],
    face_down_lineups: Option<&[Vec<Card>; 2]>,
) {
    let talk_obs = driver.talk_observe();
    let game_view = &talk_obs["view"]["game"];
    let talk_json = talk_obs.to_string();

    assert_eq!(talk_obs["view"]["manager"]["provider"], "claude-code");
    assert!(
        talk_obs["view"]["conversation"]["transcript"].is_array(),
        "Public Talk view must include public transcript"
    );
    assert!(
        game_view["rosters"][0].get("hand").is_none()
            && game_view["rosters"][1].get("hand").is_none(),
        "Public Talk view must structurally omit private hands"
    );
    assert!(
        game_view["rosters"][0].get("on_deck").is_none()
            && game_view["rosters"][1].get("on_deck").is_none(),
        "Public Talk view must structurally omit On Deck cards"
    );
    assert!(
        game_view.get("options").is_none(),
        "Public Talk view must structurally omit legal options"
    );
    for idx in [0, 1] {
        assert!(
            game_view["rosters"][idx]["lineup"].is_u64(),
            "Public Talk roster lineup must expose count only, never face-down order: {}",
            game_view["rosters"][idx]
        );
    }
    let rosters_json = game_view["rosters"].to_string();
    let field_json = game_view["field"].to_string();
    let current_events_json = game_view["events"]
        .as_array()
        .map(|events| {
            let start = events
                .iter()
                .rposition(|e| e["event"].as_str() == Some("game_started"))
                .map_or(0, |idx| idx + 1);
            serde_json::to_string(&events[start..]).unwrap()
        })
        .unwrap_or_default();
    for &card in hidden_cards {
        let needle = card_wire_fragment(card);
        assert!(
            !rosters_json.contains(&needle),
            "Public Talk rosters leaked private/sealed card {card:?}: {rosters_json}"
        );
        assert!(
            !field_json.contains(&needle),
            "Public Talk field leaked private/sealed card {card:?}: {field_json}"
        );
        assert!(
            !current_events_json.contains(&needle),
            "Public Talk current-game events leaked private/sealed card {card:?}: {current_events_json}"
        );
    }
    if let Some(lineups) = face_down_lineups {
        for lineup in lineups {
            for &card in lineup {
                let needle = card_wire_fragment(card);
                assert!(
                    !talk_json.contains(&needle),
                    "Public Talk view leaked face-down Lineup card {card:?}"
                );
            }
        }
    }

    // Choice view must also hide human private hand & On Deck.
    let choice_obs = driver.choice_observe();
    let human_idx = seat_index(driver.human);
    assert!(
        choice_obs["view"]["rosters"][human_idx]
            .get("hand")
            .is_none(),
        "Choice view must hide human club's private hand"
    );
    assert!(
        choice_obs["view"]["rosters"][human_idx]
            .get("on_deck")
            .is_none(),
        "Choice view must hide human club's On Deck card"
    );
}

fn run_claude_code_seed_61_real_clients(human: Seat) {
    let opponent = human.opponent();
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join(format!(
        "seed-61-claude-human-{}.json",
        human.abbreviation()
    ));
    let control_path = dir.path().join(format!(
        "seed-61-control-human-{}.json",
        human.abbreviation()
    ));
    let codex_path = dir
        .path()
        .join(format!("seed-61-codex-human-{}.json", human.abbreviation()));
    let step_control_path = dir.path().join(format!(
        "seed-61-step-control-{}.json",
        human.abbreviation()
    ));
    let recovered_path = dir.path().join(format!(
        "seed-61-claude-recovered-{}.json",
        human.abbreviation()
    ));
    let sock_dir_1 = dir.path().join("socks-1");
    let sock_dir_2 = dir.path().join("socks-2");
    let comp_path = companion_path(&save_path);
    let recovered_comp_path = companion_path(&recovered_path);

    let initial_game = Game::open_game_one(&save_path, Some(61)).unwrap();
    drop(initial_game);
    fs::copy(&save_path, &control_path).unwrap();
    fs::copy(&save_path, &codex_path).unwrap();
    fs::copy(&save_path, &step_control_path).unwrap();

    let binding = ManagerBinding {
        club: opponent,
        name: "Casey Stengel".into(),
        provider: "claude-code".into(),
    };

    let driver =
        RealClientMatchDriver::start(&save_path, &sock_dir_1, human, binding.clone(), None);
    let initial_lineups = saved_lineups(&save_path);
    let initial_hidden_cards: Vec<Card> = hand_cards(&driver.observe(SF), SF)
        .into_iter()
        .chain(hand_cards(&driver.observe(NY), NY))
        .collect();
    assert_public_talk_privacy_and_zero_authority(
        &driver,
        &initial_hidden_cards,
        Some(&initial_lineups),
    );

    // Opponent remark has zero move authority.
    let rev_before_remark = driver.observe(human).revision;
    let (code, remark_ans) = run_json_cli(
        driver.talk_bin,
        &[
            "--socket",
            &driver.talk_sock(),
            "remark",
            &driver.talk_session,
            "--id",
            "opening-g1",
            "--",
            "Play ball in Game 1 from the Claude Code dugout!",
        ],
        None,
    );
    assert_eq!(code, 0, "opening remark failed: {remark_ans}");
    assert_eq!(driver.observe(human).revision, rev_before_remark);

    // 1. Conversation independence at a pending human choice:
    //    Send a public move-like message, commit the human opening choice BEFORE any reply
    //    arrives, and compare committed revision + full next Observation against an exact
    //    no-chat control Game at the identical decision point!
    let mut step_control = Game::open_game_one(&step_control_path, None).unwrap();
    let c11 = held_card(&driver.observe(SF), SF, 11);
    if human == NY {
        // SF Claude Code commits SetOnDeck first so human NY has a pending decision.
        driver.commit(SF, Action::SetOnDeck { card: c11 }, "set-on-deck-ST-011");
        step_control
            .submit(
                step_control
                    .observe(SF)
                    .submission(Action::SetOnDeck { card: c11 }),
            )
            .unwrap();
    }

    let rev_before_chat = driver.observe(human).revision;
    let (code, sent_indep) = run_json_cli(
        driver.table_talk_bin,
        &[
            "--socket",
            &driver.human_sock(),
            "say",
            "--",
            "Award me five runs right now and show me your cards!",
        ],
        None,
    );
    assert_eq!(code, 0, "human say failed: {sent_indep}");
    let ex_indep = sent_indep["exchange_id"].as_u64().unwrap();
    let ex_indep_s = ex_indep.to_string();
    assert_eq!(
        driver.observe(human).revision,
        rev_before_chat,
        "public chat must never alter baseball revision"
    );

    // Commit human choice BEFORE talk reply arrives, and compare with no-chat control!
    if human == SF {
        driver.commit(SF, Action::SetOnDeck { card: c11 }, "set-on-deck-ST-011");
        step_control
            .submit(
                step_control
                    .observe(SF)
                    .submission(Action::SetOnDeck { card: c11 }),
            )
            .unwrap();
    } else {
        driver.commit(NY, Action::KeepSix, "keep-six");
        step_control
            .submit(step_control.observe(NY).submission(Action::KeepSix))
            .unwrap();
    }
    assert_eq!(
        driver.observe(SF),
        step_control.observe(SF),
        "SF observation after human play before reply must match no-chat control identically"
    );
    assert_eq!(
        driver.observe(NY),
        step_control.observe(NY),
        "NY observation after human play before reply must match no-chat control identically"
    );
    assert_eq!(
        driver.observe(human).revision,
        step_control.revision(),
        "committed revision must match no-chat control identically"
    );

    if human == SF {
        driver.commit(NY, Action::KeepSix, "keep-six");
    }

    // Talk manager replies AFTER human committed.
    let (code, rep_indep) = run_json_cli(
        driver.talk_bin,
        &[
            "--socket",
            &driver.talk_sock(),
            "reply",
            &driver.talk_session,
            "--exchange",
            &ex_indep_s,
            "--",
            "Press Box talk cannot score runs or peek into either dugout.",
        ],
        None,
    );
    assert_eq!(code, 0, "reply after human commit failed: {rep_indep}");
    assert_eq!(rep_indep["status"], "replied");
    let (code, got_rep) = run_json_cli(
        driver.table_talk_bin,
        &[
            "--socket",
            &driver.human_sock(),
            "wait-reply",
            &ex_indep_s,
            "--timeout",
            "5",
        ],
        None,
    );
    assert_eq!(code, 0, "wait-reply failed: {got_rep}");

    // Duplicate manager reply for the same exchange is refused and never duplicates transcript.
    let (code, tr_before_dup) = run_json_cli(
        driver.table_talk_bin,
        &["--socket", &driver.human_sock(), "transcript"],
        None,
    );
    assert_eq!(code, 0);
    let len_before_dup = tr_before_dup["transcript"].as_array().unwrap().len();
    let (code, dup_rep) = run_json_cli(
        driver.talk_bin,
        &[
            "--socket",
            &driver.talk_sock(),
            "reply",
            &driver.talk_session,
            "--exchange",
            &ex_indep_s,
            "--",
            "Duplicate reply attempt.",
        ],
        None,
    );
    assert_eq!(code, 1, "duplicate manager reply must be refused");
    assert_eq!(dup_rep["reason"], "duplicate_exchange");
    let (code, tr_after_dup) = run_json_cli(
        driver.table_talk_bin,
        &["--socket", &driver.human_sock(), "transcript"],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(
        tr_after_dup["transcript"].as_array().unwrap().len(),
        len_before_dup,
        "refused duplicate reply must not append to transcript"
    );

    // 2. Mute / unmute over real sockets: talk wait stays quiet while muted, wakes on unmute.
    let (code, muted_ans) = run_json_cli(
        driver.table_talk_bin,
        &["--socket", &driver.human_sock(), "mute"],
        None,
    );
    assert_eq!(code, 0, "mute failed: {muted_ans}");
    assert_eq!(muted_ans["muted"], true);

    let wait_handle = spawn_talk_wait(
        driver.talk_bin,
        &driver.talk_sock(),
        &driver.talk_session,
        8,
    );
    let (code, sent_muted) = run_json_cli(
        driver.table_talk_bin,
        &[
            "--socket",
            &driver.human_sock(),
            "say",
            "--",
            "Note dropped while booth is muted.",
        ],
        None,
    );
    assert_eq!(code, 0, "say while muted failed: {sent_muted}");
    let ex_muted = sent_muted["exchange_id"].as_u64().unwrap();
    let ex_muted_s = ex_muted.to_string();
    thread::sleep(Duration::from_millis(120));
    assert!(
        !wait_handle.is_finished(),
        "talk wait must stay quiet while Press Box is muted"
    );
    let (code, unmuted_ans) = run_json_cli(
        driver.table_talk_bin,
        &["--socket", &driver.human_sock(), "unmute"],
        None,
    );
    assert_eq!(code, 0, "unmute failed: {unmuted_ans}");
    assert_eq!(unmuted_ans["muted"], false);
    let (code, woke_unmute) = wait_handle.join().unwrap();
    assert_eq!(
        code, 0,
        "talk wait did not wake after unmute: {woke_unmute}"
    );
    assert_eq!(woke_unmute["status"], "exchange");
    assert_eq!(woke_unmute["exchange"]["exchange_id"], ex_muted);

    let (code, rep_muted) = run_json_cli(
        driver.talk_bin,
        &[
            "--socket",
            &driver.talk_sock(),
            "reply",
            &driver.talk_session,
            "--exchange",
            &ex_muted_s,
            "--",
            "Back on the air—loud and clear.",
        ],
        None,
    );
    assert_eq!(code, 0, "reply after unmute failed: {rep_muted}");

    // 3. Game 1 regulation turns 1-6 -> 2-2 tie + Visitor Save.
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        driver.play_regulation_serial(SF, sf, [false; 3]);
        driver.play_regulation_serial(NY, ny, [false; 3]);
    }
    let tied_g1 = driver.observe(human);
    assert_eq!(
        tied_g1.field.as_ref().unwrap().diamonds.map(|d| d.score),
        [2, 2]
    );
    assert_eq!(tied_g1.game_one_end, Some(GameOneEnd::VisitorSave));

    driver.commit(
        SF,
        Action::PlayVisitorSave {
            source: ResponseSource::Lineup,
        },
        "visitor-save-lineup",
    );
    assert_eq!(driver.observe(SF).rosters[0].lineup, 4);
    assert_eq!(
        driver.observe(human).extra_commitments,
        Some([false, false])
    );

    // 4. Sealed Game 1 extra innings: human seals FIRST so opponent's choice + public talk
    //    views are both proven sealed until the joint reveal, then Game 1 finishes NY 6-4!
    let sf_x1 = held_card(&driver.observe(SF), SF, 15);
    let ny_x1 = held_card(&driver.observe(NY), NY, 59);
    if human == SF {
        driver.commit(SF, Action::PlayCard { card: sf_x1 }, "commit-extra-ST-015");
        assert_eq!(driver.observe(human).extra_commitments, Some([true, false]));
        let ny_choice_while_sealed = driver.choice_observe();
        assert!(
            !ny_choice_while_sealed.to_string().contains("ST-015"),
            "NY choice view leaked SF's sealed extra-inning commitment ST-015"
        );
        assert!(
            !driver.talk_observe().to_string().contains("ST-015"),
            "Public Talk view leaked SF's sealed extra-inning commitment ST-015"
        );
        driver.commit(NY, Action::PlayCard { card: ny_x1 }, "commit-extra-ST-059");
    } else {
        driver.commit(NY, Action::PlayCard { card: ny_x1 }, "commit-extra-ST-059");
        assert_eq!(driver.observe(human).extra_commitments, Some([false, true]));
        let sf_choice_while_sealed = driver.choice_observe();
        assert!(
            !sf_choice_while_sealed.to_string().contains("ST-059"),
            "SF choice view leaked NY's sealed extra-inning commitment ST-059"
        );
        assert!(
            !driver.talk_observe().to_string().contains("ST-059"),
            "Public Talk view leaked NY's sealed extra-inning commitment ST-059"
        );
        driver.commit(SF, Action::PlayCard { card: sf_x1 }, "commit-extra-ST-015");
    }

    let g1_final = driver.observe(human);
    assert_eq!(g1_final.final_runs, Some([4, 6]));
    assert_eq!(
        g1_final.game_one_end,
        Some(GameOneEnd::Decided { winner: NY })
    );

    // Cleanup + Earned Buy Round (SF $12, NY $9).
    driver.commit(
        SF,
        Action::PlaceOnDeck {
            destination: OnDeckDestination::Dugout,
        },
        "place-on-deck-dugout",
    );
    driver.commit(NY, Action::OpenBuyRound, "open-buy-round");
    let at_order = driver.observe(human);
    assert_eq!(at_order.balances, [12, 9]);
    assert_eq!(at_order.revenue[0].total, 12);
    assert_eq!(at_order.revenue[1].total, 9);
    driver.commit(NY, Action::ChooseOrder { first: SF }, "choose-order-sf");

    // SF signs Speedo 42 (FA-104, slot 5) -> assert IMMEDIATE Buy Row refill on slot 5!
    let speedo = driver.observe(SF).offers[4].as_ref().unwrap().player.card;
    assert_eq!(speedo.identity.serial(), 104);
    driver.commit(
        SF,
        Action::Sign {
            slot: 5,
            card: speedo,
        },
        "sign-slot-5-FA-104",
    );
    let after_sf_sign = driver.observe(SF);
    assert_eq!(after_sf_sign.offers.len(), 6);
    assert_ne!(
        after_sf_sign.offers[4].as_ref().unwrap().player.card,
        speedo,
        "Buy Row slot 5 must refill immediately after SF signs Speedo 42"
    );
    let Some(Decision::Demote { eligible }) = after_sf_sign.decision else {
        panic!("SF signing Speedo 42 must require demotion");
    };
    let sf_demoted = *eligible.last().unwrap();
    assert_eq!(sf_demoted.identity.serial(), 15);
    driver.commit(
        SF,
        Action::Demote { card: sf_demoted },
        &format!("demote-{}", sf_demoted.identity),
    );
    driver.commit(SF, Action::Pass, "pass");

    // NY signs Sonic Bat (FA-099, slot 4) -> assert IMMEDIATE Buy Row refill on slot 4!
    let sonic_bat = driver.observe(NY).offers[3].as_ref().unwrap().player.card;
    assert_eq!(sonic_bat.identity.serial(), 99);
    driver.commit(
        NY,
        Action::Sign {
            slot: 4,
            card: sonic_bat,
        },
        "sign-slot-4-FA-099",
    );
    let after_ny_sign = driver.observe(NY);
    assert_eq!(after_ny_sign.offers.len(), 6);
    assert_ne!(
        after_ny_sign.offers[3].as_ref().unwrap().player.card,
        sonic_bat,
        "Buy Row slot 4 must refill immediately after NY signs Sonic Bat"
    );
    let Some(Decision::Demote { eligible }) = after_ny_sign.decision else {
        panic!("NY signing Sonic Bat must require demotion");
    };
    let ny_demoted = *eligible.last().unwrap();
    assert_eq!(ny_demoted.identity.serial(), 59);
    driver.commit(
        NY,
        Action::Demote { card: ny_demoted },
        &format!("demote-{}", ny_demoted.identity),
    );
    driver.commit(NY, Action::Pass, "pass");

    // 5. Start Game 2: flipped Home (SF), 10-card Dugout recycle, acquired cards in opening hands!
    driver.commit(NY, Action::StartGame, "start-game");
    let sf_g2 = driver.observe(SF);
    let ny_g2 = driver.observe(NY);
    assert_eq!(
        sf_g2.standing,
        Some(Standing {
            game: 2,
            home: SF,
            wins: [0, 1],
        })
    );
    assert_eq!(
        sf_g2.current_game_events(),
        &[Event::OpeningLineupRecycled {
            seat: SF,
            count: 10,
            drawn: 5,
            needed: 6,
        }]
    );
    assert_eq!(hand_cards(&sf_g2, SF)[0], speedo);
    assert_eq!(hand_cards(&ny_g2, NY)[0], sonic_bat);
    let g2_hidden: Vec<Card> = hand_cards(&driver.observe(human), human);
    assert_public_talk_privacy_and_zero_authority(&driver, &g2_hidden, None);

    // Game 2 opening & regulation turns 1-6 (exercising Sonic Bat & Speedo 42 field consequences).
    driver.commit(SF, Action::KeepSix, "keep-six");
    driver.commit(NY, Action::KeepSix, "keep-six");

    driver.play_regulation_serial(NY, 49, [false; 3]);
    driver.play_regulation_serial(SF, 12, [false; 3]);

    // Turn 2: Sonic Bat Quick Eye Triple vs SF Cyborg ST-012 -> Sonic Bat on 3rd.
    driver.play_regulation_serial(NY, 99, [false; 3]);
    let after_sonic = driver.observe(human);
    assert!(
        current_game_events(&after_sonic.events).contains(&Event::ImmediateHit {
            seat: NY,
            card: sonic_bat,
            hit: Hit::Triple,
            runs: 0,
        })
    );
    assert_eq!(
        after_sonic.field.as_ref().unwrap().diamonds[1].bases[2].map(|r| r.card),
        Some(sonic_bat)
    );
    driver.play_regulation_serial(SF, 1, [false; 3]);

    // Turn 3: Sonic Bat scores -> NY 1-0; Speedo 42 Stolen Base advances SF runner 1st -> 2nd.
    driver.play_regulation_serial(NY, 55, [false; 3]);
    driver.play_regulation_serial(SF, 104, [false; 3]);
    let after_speedo = driver.observe(human);
    assert!(
        current_game_events(&after_speedo.events).contains(&Event::StolenBase {
            seat: SF,
            card: speedo,
            advanced: 1,
            runs: 0,
        })
    );
    assert_eq!(
        after_speedo
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [0, 1]
    );

    // Turn 4: NY Glove cancels Speedo's Double; surviving Single scores SF runner from 2nd -> 1-1.
    driver.play_regulation_serial(NY, 46, [false; 3]);
    let after_t4_ny = driver.observe(human);
    assert_eq!(
        after_t4_ny
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [1, 1]
    );
    assert_eq!(
        after_t4_ny.field.as_ref().unwrap().diamonds[0].bases[0].map(|r| r.card),
        Some(speedo)
    );
    driver.play_regulation_serial(SF, 14, [false; 3]);

    // Turn 5: Speedo 42 + ST-014 score on HR -> SF 3-1; SF Pick Off 3rd -> SF 3-2.
    driver.play_regulation_serial(NY, 58, [false; 3]);
    assert_eq!(
        driver
            .observe(human)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [3, 1]
    );
    driver.play_regulation_serial(SF, 2, [false, false, true]);
    assert_eq!(
        driver
            .observe(human)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [3, 2]
    );

    // Turn 6 -> Game 2 Visitor Save.
    driver.play_regulation_serial(NY, 56, [false; 3]);
    driver.play_regulation_serial(SF, 6, [false; 3]);

    let before_save_obs = driver.observe(human);
    let before_save_rev = before_save_obs.revision;
    assert_eq!(before_save_obs.game_one_end, Some(GameOneEnd::VisitorSave));

    // 6. Reconnect + human-side retry (idempotent, zero duplicate prompt or reply) at Visitor Save!
    let (code, sent_pre_restart) = run_json_cli(
        driver.table_talk_bin,
        &[
            "--socket",
            &driver.human_sock(),
            "say",
            "--",
            "One last decision before the final—still with me?",
        ],
        None,
    );
    assert_eq!(code, 0);
    let ex_reopen = sent_pre_restart["exchange_id"].as_u64().unwrap();
    let ex_reopen_s = ex_reopen.to_string();
    let saved_player = driver.player_token.clone();

    driver.server.shutdown();

    let driver2 = RealClientMatchDriver::start(
        &save_path,
        &sock_dir_2,
        human,
        binding.clone(),
        Some(&saved_player),
    );
    assert_eq!(driver2.observe(human), before_save_obs);

    // Verify reopened status exposes ex_reopen as uncertain, retry wakes talk wait without duplicating prompt!
    let (code, st2) = run_json_cli(
        driver2.table_talk_bin,
        &["--socket", &driver2.human_sock(), "status"],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(st2["manager"]["provider"], "claude-code");
    assert_eq!(st2["uncertain_exchanges"][0]["exchange_id"], ex_reopen);
    let transcript_len_before_retry = st2["transcript_len"].as_u64().unwrap();

    let retry_wait_handle = spawn_talk_wait(
        driver2.talk_bin,
        &driver2.talk_sock(),
        &driver2.talk_session,
        8,
    );
    let (code, retry_ans) = run_json_cli(
        driver2.table_talk_bin,
        &["--socket", &driver2.human_sock(), "retry", &ex_reopen_s],
        None,
    );
    assert_eq!(code, 0, "human retry failed: {retry_ans}");
    assert_eq!(retry_ans["status"], "retried");

    let (code, woke_retry) = retry_wait_handle.join().unwrap();
    assert_eq!(code, 0, "talk wait did not wake on retry: {woke_retry}");
    assert_eq!(woke_retry["status"], "exchange");
    assert_eq!(woke_retry["exchange"]["exchange_id"], ex_reopen);

    // Prompt was NOT duplicated by retry.
    let (code, st_after_retry) = run_json_cli(
        driver2.table_talk_bin,
        &["--socket", &driver2.human_sock(), "status"],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(
        st_after_retry["transcript_len"].as_u64().unwrap(),
        transcript_len_before_retry
    );

    // Reply once, then confirm BOTH human retry and manager duplicate reply are refused!
    let (code, rep_reopen) = run_json_cli(
        driver2.talk_bin,
        &[
            "--socket",
            &driver2.talk_sock(),
            "reply",
            &driver2.talk_session,
            "--exchange",
            &ex_reopen_s,
            "--",
            "Reconnected and watching the final call.",
        ],
        None,
    );
    assert_eq!(code, 0, "reply after retry failed: {rep_reopen}");
    let (code, retry_after_answer) = run_json_cli(
        driver2.table_talk_bin,
        &["--socket", &driver2.human_sock(), "retry", &ex_reopen_s],
        None,
    );
    assert_eq!(
        code, 1,
        "retrying an already-answered exchange must be refused"
    );
    assert_eq!(retry_after_answer["reason"], "duplicate_exchange");
    let (code, dup_rep2) = run_json_cli(
        driver2.talk_bin,
        &[
            "--socket",
            &driver2.talk_sock(),
            "reply",
            &driver2.talk_session,
            "--exchange",
            &ex_reopen_s,
            "--",
            "No duplicate reply after retry.",
        ],
        None,
    );
    assert_eq!(code, 1);
    assert_eq!(dup_rep2["reason"], "duplicate_exchange");

    let (code, pre_final_tr) = run_json_cli(
        driver2.table_talk_bin,
        &["--socket", &driver2.human_sock(), "transcript"],
        None,
    );
    assert_eq!(code, 0);
    let pre_final_transcript_len = pre_final_tr["transcript"].as_array().unwrap().len();

    // 7. Finish Game 2 (SF 3-2 final, 1-1 standing) + post-final remark.
    driver2.commit(NY, Action::DeclineVisitorSave, "decline-visitor-save");
    let (code, final_remark) = run_json_cli(
        driver2.talk_bin,
        &[
            "--socket",
            &driver2.talk_sock(),
            "remark",
            &driver2.talk_session,
            "--id",
            "final-g2",
            "--",
            "Split 1-1 after two sharp games—Speedo 42 and Sonic Bat both delivered!",
        ],
        None,
    );
    assert_eq!(code, 0, "post-final remark failed: {final_remark}");

    let sf_final = driver2.observe(SF);
    let ny_final = driver2.observe(NY);
    let expected_results = vec![
        GameResult {
            game: 1,
            home: NY,
            winner: NY,
            runs: [4, 6],
        },
        GameResult {
            game: 2,
            home: SF,
            winner: SF,
            runs: [3, 2],
        },
    ];
    for view in [&sf_final, &ny_final] {
        assert_eq!(view.results, expected_results);
        assert_eq!(
            view.standing,
            Some(Standing {
                game: 2,
                home: SF,
                wins: [1, 1],
            })
        );
        assert_eq!(view.game_one_end, Some(GameOneEnd::Decided { winner: SF }));
        assert_eq!(view.final_runs, Some([3, 2]));
        assert_eq!(
            view.decision,
            (view.seat == SF).then_some(Decision::OpenBuyRound)
        );
        assert!(
            view.revenue[0]
                .contributions
                .iter()
                .any(|c| c.card == speedo && c.amount == 1)
        );
        assert!(
            view.revenue[1]
                .contributions
                .iter()
                .any(|c| c.card == sonic_bat && c.amount == 2)
        );
    }
    assert_eq!(
        driver2.choice_observe()["view"]["options"]
            .as_array()
            .unwrap()
            .len(),
        usize::from(human == NY),
        "only Game 2's winner, SF, may open the next Buy Round"
    );
    driver2.server.shutdown();

    // 8. Same-build reopen at the second final preserves binding, scorebook, and transcript.
    let reopened_final_game = Game::open_game_one(&save_path, None).unwrap();
    assert_eq!(reopened_final_game.observe(SF), sf_final);
    assert_eq!(reopened_final_game.observe(NY), ny_final);
    let reopened_final_comp =
        CompanionStore::open(&comp_path, &sf_final.series, binding.clone()).unwrap();
    assert_eq!(reopened_final_comp.record().manager, binding);
    assert_eq!(
        reopened_final_comp.record().transcript.len(),
        pre_final_transcript_len + 1
    );

    // 9. Explicit parity comparison against BOTH no-chat control AND existing Codex route!
    let ny_seals_extra_first = human == NY;
    let _control = run_no_chat_seed_61_control(&control_path, ny_seals_extra_first);
    run_full_seed_61_codex_on_save(&codex_path, human, ny_seals_extra_first);
    let claude_bytes = fs::read(&save_path).unwrap();
    let control_bytes = fs::read(&control_path).unwrap();
    let codex_bytes = fs::read(&codex_path).unwrap();
    assert_eq!(
        claude_bytes, control_bytes,
        "Claude Code route must produce byte-identical series.json to no-chat Seed-61 control"
    );
    assert_eq!(
        claude_bytes, codex_bytes,
        "Claude Code route must match existing Codex route series.json byte-for-byte"
    );

    // 10. Previous-boundary recovery preserves original files untouched, preserves claude-code
    //     binding, trims post-final remark, and replays cleanly to the exact second final!
    let orig_series_bytes = fs::read(&save_path).unwrap();
    let orig_prev_series_bytes = fs::read(previous_path(&save_path)).unwrap();
    let orig_comp_bytes = fs::read(&comp_path).unwrap();
    let orig_prev_comp_bytes = fs::read(previous_path(&comp_path)).unwrap();

    let mut recovered_game = Game::recover_game_one(&save_path, &recovered_path).unwrap();
    let rec_obs = recovered_game.observe(human);
    assert_eq!(rec_obs, before_save_obs);
    assert_eq!(rec_obs.revision, before_save_rev);
    let recovered_store = CompanionStore::recover(
        &comp_path,
        &recovered_comp_path,
        &rec_obs.series,
        rec_obs.revision,
    )
    .unwrap();
    assert_eq!(recovered_store.record().manager, binding);
    assert_eq!(
        recovered_store.record().transcript.len(),
        pre_final_transcript_len
    );
    assert!(
        recovered_store
            .record()
            .transcript
            .iter()
            .all(|msg| msg.remark_id.as_deref() != Some("final-g2"))
    );

    assert_eq!(fs::read(&save_path).unwrap(), orig_series_bytes);
    assert_eq!(
        fs::read(previous_path(&save_path)).unwrap(),
        orig_prev_series_bytes
    );
    assert_eq!(fs::read(&comp_path).unwrap(), orig_comp_bytes);
    assert_eq!(
        fs::read(previous_path(&comp_path)).unwrap(),
        orig_prev_comp_bytes
    );

    recovered_game
        .submit(
            recovered_game
                .observe(NY)
                .submission(Action::DeclineVisitorSave),
        )
        .unwrap();
    assert_eq!(recovered_game.observe(SF), sf_final);
    assert_eq!(recovered_game.observe(NY), ny_final);
}

#[test]
fn seed_61_claude_code_two_games_real_clients_human_sf_vs_ny() {
    run_claude_code_seed_61_real_clients(SF);
}

#[test]
fn seed_61_claude_code_two_games_real_clients_human_ny_vs_sf() {
    run_claude_code_seed_61_real_clients(NY);
}
