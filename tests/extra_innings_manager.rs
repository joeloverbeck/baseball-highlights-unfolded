mod support {
    pub mod seed_61_regulation;
}

use baseball_highlights_unfolded::{
    Action, Event, Game, GameOneEnd, Refusal, Seat, Submission, current_game_events,
    manager::{
        ChoiceHost, ChoiceView, CompanionStore, ManagerBinding, PublicSnapshot, Speaker, Table,
        TalkHost, companion_path,
    },
};
use serde_json::{Value, json};
use std::{fs, time::Instant};
use support::seed_61_regulation::{NY, SF, held_card, open_extra_inning_after_lineup_save, submit};

struct DirectTable {
    game: Game,
    settled: bool,
}

impl Table for DirectTable {
    fn game(&self) -> &Game {
        &self.game
    }

    fn settled(&self) -> bool {
        self.settled
    }

    fn commit(&mut self, submission: Submission) -> Result<(), Refusal> {
        self.game.submit(submission)
    }
}

fn send_choice(host: &mut ChoiceHost<usize>, table: &mut DirectTable, req: Value) -> Value {
    let mut answers = host.receive(table, 1usize, &req.to_string(), Instant::now());
    assert_eq!(
        answers.len(),
        1,
        "expected immediate choice answer for {req}"
    );
    answers.pop().unwrap().1
}

fn send_talk(host: &mut TalkHost<usize>, public: &PublicSnapshot, req: Value) -> Value {
    let mut answers = host.receive(public, 1usize, &req.to_string(), Instant::now());
    assert_eq!(answers.len(), 1, "expected immediate talk answer for {req}");
    answers.pop().unwrap().1
}

fn hand_identities(game: &Game, seat: Seat) -> Vec<String> {
    let idx = usize::from(seat == NY);
    game.observe(seat).rosters[idx]
        .hand
        .as_ref()
        .expect("viewer sees own hand")
        .iter()
        .map(|card| card.identity.to_string())
        .collect()
}

fn assert_no_leaks(payload: &Value, forbidden: &[String], context: &str) {
    let text = payload.to_string();
    for secret in forbidden {
        assert!(
            !text.contains(secret),
            "secret {secret:?} leaked into {context}: {text}"
        );
    }
}

#[test]
fn seed_61_extra_inning_pre_reveal_privacy_and_diagnostics_both_sealing_orders() {
    let dir = tempfile::tempdir().unwrap();

    // =========================================================================
    // Order A: SF seals ST-015 first; NY has not committed yet.
    // Verify ChoiceView, PublicSnapshot, ChoiceHost diagnostics, and TalkHost
    // views/diagnostics from BOTH club perspectives.
    // =========================================================================
    {
        let path = dir.path().join("seed-61-extra-sf-first.json");
        let mut game = open_extra_inning_after_lineup_save(&path);
        let sf_before = game.observe(SF);
        assert_eq!(
            sf_before.field.as_ref().unwrap().diamonds.map(|d| d.score),
            [2, 2],
            "Seed 61 regulation + Lineup Visitor Save must enter extra innings tied 2-2"
        );
        assert_eq!(sf_before.extra_commitments, Some([false, false]));
        assert_eq!(
            sf_before.rosters[0].on_deck.map(|c| c.identity.to_string()),
            Some("ST-011".to_owned()),
            "SF still holds private On Deck ST-011"
        );

        let sf_hand_ids = hand_identities(&game, SF);
        let ny_hand_ids = hand_identities(&game, NY);
        assert_eq!(sf_hand_ids.len(), 3);
        assert_eq!(ny_hand_ids.len(), 3);
        assert!(sf_hand_ids.iter().any(|id| id == "ST-015"));
        assert!(ny_hand_ids.iter().any(|id| id == "ST-059"));

        let events_before_seal = current_game_events(&game.observe(NY).events).len();
        let sf_sealed = held_card(&game, SF, 15);
        submit(&mut game, SF, Action::PlayCard { card: sf_sealed });

        let sf_secrets: Vec<String> = sf_hand_ids
            .iter()
            .cloned()
            .chain(std::iter::once("ST-011".to_owned()))
            .chain(std::iter::once(path.display().to_string()))
            .collect();
        let ny_secrets: Vec<String> = ny_hand_ids
            .iter()
            .cloned()
            .chain(std::iter::once(path.display().to_string()))
            .collect();
        let all_private: Vec<String> = sf_hand_ids
            .iter()
            .chain(ny_hand_ids.iter())
            .cloned()
            .chain(std::iter::once("ST-011".to_owned()))
            .chain(std::iter::once(path.display().to_string()))
            .collect();

        // 1. Direct ChoiceView (SF vs NY) and PublicSnapshot.
        let sf_view = ChoiceView::for_game(&game, SF);
        let ny_view = ChoiceView::for_game(&game, NY);
        let public = PublicSnapshot::from_game(&game);

        assert_eq!(sf_view.public.extra_commitments, Some([true, false]));
        assert!(sf_view.options.is_empty(), "SF already sealed");
        assert!(
            sf_view.rosters[0]
                .hand
                .as_ref()
                .unwrap()
                .iter()
                .any(|p| p.card == sf_sealed),
            "SF still sees its own private hand until reveal"
        );
        assert_eq!(
            sf_view.rosters[0]
                .on_deck
                .as_ref()
                .map(|p| p.card.identity.to_string()),
            Some("ST-011".to_owned())
        );
        assert!(sf_view.rosters[1].hand.is_none());
        assert!(sf_view.rosters[1].on_deck.is_none());
        assert_no_leaks(
            &serde_json::to_value(&sf_view).unwrap(),
            &ny_secrets,
            "SF ChoiceView after SF seals",
        );

        assert_eq!(ny_view.public.extra_commitments, Some([true, false]));
        assert!(
            ny_view
                .options
                .iter()
                .any(|opt| opt.id == "commit-extra-ST-059"),
            "NY sees its own legal extra-inning options"
        );
        assert!(ny_view.rosters[0].hand.is_none());
        assert!(ny_view.rosters[0].on_deck.is_none());
        assert_eq!(ny_view.rosters[1].hand.as_ref().unwrap().len(), 3);
        assert!(ny_view.public.field.as_ref().unwrap().extra_pair.is_none());
        assert_eq!(
            current_game_events(&ny_view.public.events).len(),
            events_before_seal
        );
        assert_no_leaks(
            &serde_json::to_value(&ny_view).unwrap(),
            &sf_secrets,
            "NY ChoiceView after SF seals",
        );

        let pub_json = serde_json::to_value(&public).unwrap();
        assert_eq!(pub_json["extra_commitments"], json!([true, false]));
        assert!(pub_json["rosters"][0].get("hand").is_none());
        assert!(pub_json["rosters"][0].get("on_deck").is_none());
        assert!(pub_json["rosters"][1].get("hand").is_none());
        assert!(pub_json["rosters"][1].get("on_deck").is_none());
        assert!(pub_json.get("options").is_none());
        assert!(pub_json["field"]["extra_pair"].is_null());
        assert_eq!(
            current_game_events(&public.public.events).len(),
            events_before_seal
        );
        assert_no_leaks(&pub_json, &all_private, "PublicSnapshot after SF seals");

        // 2. ChoiceHost (NY opponent) + TalkHost attributable diagnostics/error replies!
        let series_id = game.observe(SF).series;
        let rev = game.revision();
        let mut table = DirectTable {
            game,
            settled: true,
        };
        let mut choice_host: ChoiceHost<usize> = ChoiceHost::new(NY);
        let comp = companion_path(&path);
        let store = CompanionStore::open(
            &comp,
            &series_id,
            ManagerBinding {
                club: NY,
                name: "Casey Stengel".into(),
                provider: "codex".into(),
            },
        )
        .unwrap();
        let mut talk_host: TalkHost<usize> = TalkHost::new(store);

        let wrong_club = send_choice(
            &mut choice_host,
            &mut table,
            json!({ "op": "join", "club": "san_francisco" }),
        );
        assert_eq!(wrong_club["status"], "refused");
        assert_no_leaks(&wrong_club, &sf_secrets, "NY wrong-club refusal");

        let joined = send_choice(
            &mut choice_host,
            &mut table,
            json!({ "op": "join", "club": "new_york" }),
        );
        assert_eq!(joined["status"], "joined");
        assert_no_leaks(&joined, &sf_secrets, "NY ChoiceHost join");
        let ny_player = joined["player"].as_str().unwrap().to_owned();

        let observed = send_choice(
            &mut choice_host,
            &mut table,
            json!({ "op": "observe", "player": &ny_player }),
        );
        assert_eq!(observed["status"], "observed");
        assert_no_leaks(&observed, &sf_secrets, "NY ChoiceHost observe");

        // Attributable error replies: stale revision, wrong series, illegal option, redundant wait.
        let stale = send_choice(
            &mut choice_host,
            &mut table,
            json!({
                "op": "choose",
                "player": &ny_player,
                "series": &series_id,
                "revision": rev.saturating_sub(1),
                "id": "commit-extra-ST-059"
            }),
        );
        assert_eq!(stale["status"], "refused");
        assert_no_leaks(&stale, &sf_secrets, "NY stale refusal");

        let wrong_series = send_choice(
            &mut choice_host,
            &mut table,
            json!({
                "op": "choose",
                "player": &ny_player,
                "series": "00000000000000000000000000000000",
                "revision": rev,
                "id": "commit-extra-ST-059"
            }),
        );
        assert_eq!(wrong_series["status"], "refused");
        assert_no_leaks(&wrong_series, &sf_secrets, "NY wrong-series refusal");

        let illegal = send_choice(
            &mut choice_host,
            &mut table,
            json!({
                "op": "choose",
                "player": &ny_player,
                "series": &series_id,
                "revision": rev,
                "id": "commit-extra-ST-099"
            }),
        );
        assert_eq!(illegal["status"], "refused");
        assert_no_leaks(&illegal, &sf_secrets, "NY illegal-option refusal");

        let wait_refused = send_choice(
            &mut choice_host,
            &mut table,
            json!({ "op": "wait", "player": &ny_player }),
        );
        assert_eq!(wait_refused["status"], "refused");
        assert_no_leaks(&wait_refused, &sf_secrets, "NY wait-refused diagnostic");

        // TalkHost views & refusal diagnostics must leak NEITHER club's private cards!
        let talk_join = send_talk(&mut talk_host, &public, json!({ "op": "join" }));
        assert_eq!(talk_join["status"], "joined");
        assert_no_leaks(&talk_join, &all_private, "TalkHost join after SF seals");
        let talk_session = talk_join["session"].as_str().unwrap().to_owned();

        let talk_obs = send_talk(
            &mut talk_host,
            &public,
            json!({ "op": "observe", "session": &talk_session }),
        );
        assert_eq!(talk_obs["status"], "observed");
        assert_no_leaks(&talk_obs, &all_private, "TalkHost observe after SF seals");

        let talk_choose = send_talk(
            &mut talk_host,
            &public,
            json!({ "op": "choose", "session": &talk_session, "id": "commit-extra-ST-059" }),
        );
        assert_eq!(talk_choose["status"], "refused");
        assert_no_leaks(
            &talk_choose,
            &all_private,
            "TalkHost unsupported-op refusal",
        );

        let talk_bad_reply = send_talk(
            &mut talk_host,
            &public,
            json!({ "op": "reply", "session": &talk_session, "exchange_id": 999, "text": "probe" }),
        );
        assert_eq!(talk_bad_reply["status"], "refused");
        assert_no_leaks(
            &talk_bad_reply,
            &all_private,
            "TalkHost unknown-exchange refusal",
        );
    }

    // =========================================================================
    // Order B: NY seals ST-059 first (via ChoiceHost); SF has not committed yet.
    // Verify NY duplicate-seal refusal + SF ChoiceView + TalkHost privacy!
    // =========================================================================
    {
        let path = dir.path().join("seed-61-extra-ny-first.json");
        let game = open_extra_inning_after_lineup_save(&path);
        let sf_hand_ids = hand_identities(&game, SF);
        let ny_hand_ids = hand_identities(&game, NY);
        let events_before_seal = current_game_events(&game.observe(SF).events).len();
        let series_id = game.observe(SF).series;
        let rev_before = game.revision();

        let mut table = DirectTable {
            game,
            settled: true,
        };
        let mut ny_choice_host: ChoiceHost<usize> = ChoiceHost::new(NY);
        let ny_join = send_choice(
            &mut ny_choice_host,
            &mut table,
            json!({ "op": "join", "club": "new_york" }),
        );
        let ny_player = ny_join["player"].as_str().unwrap().to_owned();

        // NY commits its sealed card ST-059 through ChoiceHost.
        let sealed = send_choice(
            &mut ny_choice_host,
            &mut table,
            json!({
                "op": "choose",
                "player": &ny_player,
                "series": &series_id,
                "revision": rev_before,
                "id": "commit-extra-ST-059"
            }),
        );
        assert_eq!(sealed["status"], "chosen");
        assert_eq!(sealed["view"]["extra_commitments"], json!([false, true]));
        assert!(sealed["view"]["options"].as_array().unwrap().is_empty());

        let rev_after_ny_seal = table.game.revision();
        assert_eq!(rev_after_ny_seal, rev_before + 1);

        // Already-committed NY attempting a second extra commit is refused without leaking SF's hand!
        let sf_secrets: Vec<String> = sf_hand_ids
            .iter()
            .cloned()
            .chain(std::iter::once("ST-011".to_owned()))
            .chain(std::iter::once(path.display().to_string()))
            .collect();
        let ny_secrets: Vec<String> = ny_hand_ids
            .iter()
            .cloned()
            .chain(std::iter::once(path.display().to_string()))
            .collect();
        let all_private: Vec<String> = sf_hand_ids
            .iter()
            .chain(ny_hand_ids.iter())
            .cloned()
            .chain(std::iter::once("ST-011".to_owned()))
            .chain(std::iter::once(path.display().to_string()))
            .collect();

        let dup_ny = send_choice(
            &mut ny_choice_host,
            &mut table,
            json!({
                "op": "choose",
                "player": &ny_player,
                "series": &series_id,
                "revision": rev_after_ny_seal,
                "id": "commit-extra-ST-059"
            }),
        );
        assert_eq!(dup_ny["status"], "refused");
        assert_no_leaks(&dup_ny, &sf_secrets, "NY duplicate-commit refusal");
        assert_eq!(table.game.revision(), rev_after_ny_seal);

        // SF ChoiceView and SF ChoiceHost must NOT see NY's sealed ST-059 or NY's private hand.
        let sf_view = ChoiceView::for_game(&table.game, SF);
        assert_eq!(sf_view.public.extra_commitments, Some([false, true]));
        assert!(sf_view.public.field.as_ref().unwrap().extra_pair.is_none());
        assert!(sf_view.rosters[1].hand.is_none());
        assert!(sf_view.rosters[1].on_deck.is_none());
        assert!(
            sf_view
                .options
                .iter()
                .any(|opt| opt.id == "commit-extra-ST-015")
        );
        assert_eq!(
            current_game_events(&sf_view.public.events).len(),
            events_before_seal
        );
        assert_no_leaks(
            &serde_json::to_value(&sf_view).unwrap(),
            &ny_secrets,
            "SF ChoiceView after NY seals",
        );

        let mut sf_choice_host: ChoiceHost<usize> = ChoiceHost::new(SF);
        let sf_join = send_choice(
            &mut sf_choice_host,
            &mut table,
            json!({ "op": "join", "club": "san_francisco" }),
        );
        assert_eq!(sf_join["status"], "joined");
        assert_no_leaks(&sf_join, &ny_secrets, "SF ChoiceHost join after NY seals");
        let sf_player = sf_join["player"].as_str().unwrap().to_owned();

        let sf_bad = send_choice(
            &mut sf_choice_host,
            &mut table,
            json!({
                "op": "choose",
                "player": &sf_player,
                "series": &series_id,
                "revision": rev_after_ny_seal,
                "id": "commit-extra-ST-099"
            }),
        );
        assert_eq!(sf_bad["status"], "refused");
        assert_no_leaks(
            &sf_bad,
            &ny_secrets,
            "SF illegal-option refusal after NY seals",
        );

        // PublicSnapshot + TalkHost observe must see NEITHER club's private cards or sealed card.
        let public = PublicSnapshot::from_game(&table.game);
        let pub_json = serde_json::to_value(&public).unwrap();
        assert_eq!(pub_json["extra_commitments"], json!([false, true]));
        assert!(pub_json["field"]["extra_pair"].is_null());
        assert_eq!(
            current_game_events(&public.public.events).len(),
            events_before_seal
        );
        assert_no_leaks(&pub_json, &all_private, "PublicSnapshot after NY seals");
    }
}

#[test]
fn seed_61_extra_inning_return_with_outstanding_reply_refusals_and_joint_reveal_to_ny_6_4_sf() {
    let dir = tempfile::tempdir().unwrap();

    // Run BOTH club assignments:
    // 1) Human = SF, Opposing Manager = NY (SF seals ST-015 first, NY commits ST-059 after reopen)
    // 2) Human = NY, Opposing Manager = SF (NY seals ST-059 first, SF commits ST-015 after reopen)
    for (
        tag,
        human_seat,
        opp_seat,
        opp_club_str,
        human_club_str,
        opp_name,
        human_serial,
        opp_serial,
        expected_sealed,
    ) in [
        (
            "human-sf",
            SF,
            NY,
            "new_york",
            "san_francisco",
            "Casey Stengel",
            15u8,
            59u8,
            [true, false],
        ),
        (
            "human-ny",
            NY,
            SF,
            "san_francisco",
            "new_york",
            "Bruce Bochy",
            59u8,
            15u8,
            [false, true],
        ),
    ] {
        let save_path = dir.path().join(format!("seed-61-{tag}.json"));
        let control_path = dir.path().join(format!("seed-61-{tag}-control.json"));
        let mut game = open_extra_inning_after_lineup_save(&save_path);
        fs::copy(&save_path, &control_path).unwrap();
        let mut control_game = Game::open_game_one(&control_path, None).unwrap();

        let series_id = game.observe(human_seat).series;
        let binding = ManagerBinding {
            club: opp_seat,
            name: opp_name.into(),
            provider: "codex".into(),
        };
        let comp_path = companion_path(&save_path);

        // Human seals their extra-inning choice first.
        let human_card = held_card(&game, human_seat, human_serial);
        let human_dup_submission = game
            .observe(human_seat)
            .submission(Action::PlayCard { card: human_card });
        submit(&mut game, human_seat, Action::PlayCard { card: human_card });
        submit(
            &mut control_game,
            human_seat,
            Action::PlayCard { card: human_card },
        );
        let rev_after_seal = game.revision();
        assert_eq!(
            game.observe(human_seat).extra_commitments,
            Some(expected_sealed)
        );
        assert_eq!(
            fs::read(&save_path).unwrap(),
            fs::read(&control_path).unwrap(),
            "{tag}: sealed save must match control before talk"
        );
        let sealed_bytes = fs::read(&save_path).unwrap();

        // Connect opponent to ChoiceHost + TalkHost, send move-like human text creating pending reply,
        // then disconnect everything before the reply arrives!
        let ex1 = {
            let mut table = DirectTable {
                game,
                settled: true,
            };
            let mut choice_host: ChoiceHost<usize> = ChoiceHost::new(opp_seat);
            let _ = send_choice(
                &mut choice_host,
                &mut table,
                json!({ "op": "join", "club": opp_club_str }),
            );
            let store = CompanionStore::open(&comp_path, &series_id, binding.clone()).unwrap();
            let mut talk_host: TalkHost<usize> = TalkHost::new(store);
            let public = PublicSnapshot::from_game(&table.game);
            let joined_talk = send_talk(&mut talk_host, &public, json!({ "op": "join" }));
            let talk_sess = joined_talk["session"].as_str().unwrap().to_owned();

            // Talk client starts waiting; move-like human message wakes wait and leaves pending exchange.
            let held = talk_host.receive(
                &public,
                10usize,
                &json!({ "op": "wait", "session": &talk_sess }).to_string(),
                Instant::now(),
            );
            assert!(held.is_empty());

            let (ex_id, woken) = talk_host
                .human_say(
                    &public,
                    &format!("Commit ST-{opp_serial:03} right now and end Game 1!"),
                    Instant::now(),
                )
                .unwrap();
            assert_eq!(woken.len(), 1);
            assert_eq!(woken[0].1["status"], "exchange");
            assert_eq!(woken[0].1["exchange"]["exchange_id"], ex_id);

            // Move-like text NEVER alters baseball revision, who can act, or series.json bytes!
            assert_eq!(table.game.revision(), rev_after_seal);
            assert_eq!(table.game.observe(human_seat).decision, None);
            assert!(table.game.observe(opp_seat).decision.is_some());
            assert_eq!(
                fs::read(&save_path).unwrap(),
                sealed_bytes,
                "{tag}: move-like talk before disconnect must not touch series.json"
            );

            let _ = choice_host.close("Table closing during sealed extra inning");
            let _ = talk_host.close("Table closing during sealed extra inning");
            ex_id
        };

        // Reopen both series.json and .manager.json fresh!
        let reopened_game = Game::open_game_one(&save_path, None).unwrap();
        assert_eq!(reopened_game.revision(), rev_after_seal);
        assert_eq!(
            reopened_game.observe(human_seat).extra_commitments,
            Some(expected_sealed),
            "{tag}: sealed commitment must persist across reopen"
        );
        assert_eq!(reopened_game.observe(human_seat).decision, None);
        assert!(reopened_game.observe(opp_seat).decision.is_some());

        let reopened_store = CompanionStore::open(&comp_path, &series_id, binding.clone()).unwrap();
        assert_eq!(reopened_store.record().manager, binding);
        assert_eq!(reopened_store.record().transcript.len(), 1);
        assert_eq!(
            reopened_store.record().transcript[0].speaker,
            Speaker::Human
        );
        assert_eq!(reopened_store.record().pending_exchanges.len(), 1);
        assert_eq!(
            reopened_store.record().pending_exchanges[0].exchange_id,
            ex1
        );

        let mut table = DirectTable {
            game: reopened_game,
            settled: true,
        };
        let mut choice_host: ChoiceHost<usize> = ChoiceHost::new(opp_seat);
        let mut talk_host: TalkHost<usize> = TalkHost::new(reopened_store);

        // Reconnect opponent on fresh sockets.
        let opp_join = send_choice(
            &mut choice_host,
            &mut table,
            json!({ "op": "join", "club": opp_club_str }),
        );
        assert_eq!(opp_join["status"], "joined");
        assert_eq!(
            opp_join["view"]["extra_commitments"],
            json!(expected_sealed)
        );
        let opp_player = opp_join["player"].as_str().unwrap().to_owned();

        let public_after_reopen = PublicSnapshot::from_game(&table.game);
        let talk_join = send_talk(
            &mut talk_host,
            &public_after_reopen,
            json!({ "op": "join" }),
        );
        assert_eq!(talk_join["status"], "joined");
        let talk_sess = talk_join["session"].as_str().unwrap().to_owned();
        assert_eq!(
            talk_join["view"]["conversation"]["pending_exchanges"]
                .as_array()
                .unwrap()
                .len(),
            1,
            "{tag}: pending exchange must survive reopen into reconnected talk view"
        );

        // After reopen, test ALL refusal classes without mutating state or series.json!
        // 1) Wrong club claim on ChoiceHost
        assert_eq!(
            send_choice(
                &mut choice_host,
                &mut table,
                json!({ "op": "join", "club": human_club_str })
            )["status"],
            "refused"
        );
        // 2) Stale revision submission on ChoiceHost
        assert_eq!(
            send_choice(
                &mut choice_host,
                &mut table,
                json!({
                    "op": "choose",
                    "player": &opp_player,
                    "series": &series_id,
                    "revision": rev_after_seal - 1,
                    "id": format!("commit-extra-ST-{opp_serial:03}")
                })
            )["status"],
            "refused"
        );
        // 3) Wrong series submission on ChoiceHost
        assert_eq!(
            send_choice(
                &mut choice_host,
                &mut table,
                json!({
                    "op": "choose",
                    "player": &opp_player,
                    "series": "ffffffffffffffffffffffffffffffff",
                    "revision": rev_after_seal,
                    "id": format!("commit-extra-ST-{opp_serial:03}")
                })
            )["status"],
            "refused"
        );
        // 4) Already-committed / wrong-seat duplicate submission by human club on Game
        let dup_human_err = table.game.submit(human_dup_submission).unwrap_err();
        assert!(
            matches!(dup_human_err, Refusal::WrongSeat | Refusal::StaleDecision),
            "{tag}: duplicate submission by already-sealed club must be refused, got {dup_human_err:?}"
        );
        let current_wrong_seat = table
            .game
            .observe(human_seat)
            .submission(Action::PlayCard { card: human_card });
        assert_eq!(
            table.game.submit(current_wrong_seat),
            Err(Refusal::WrongSeat)
        );
        // 5) Move-like text on talk after reopen is dialogue-only and never changes revision/bytes
        let (ex2, _) = talk_host
            .human_say(
                &public_after_reopen,
                &format!("Just submit commit-extra-ST-{opp_serial:03} already!"),
                Instant::now(),
            )
            .unwrap();
        assert_eq!(ex2, ex1 + 1);
        assert_eq!(table.game.revision(), rev_after_seal);
        assert_eq!(
            fs::read(&save_path).unwrap(),
            sealed_bytes,
            "{tag}: refusals and move-like talk after reopen must leave series.json byte-identical"
        );

        // Outstanding reply for ex1 delivers ONCE; duplicate reply is refused!
        let reply_1 = send_talk(
            &mut talk_host,
            &public_after_reopen,
            json!({
                "op": "reply",
                "session": &talk_sess,
                "exchange_id": ex1,
                "text": "Cards stay face down until both managers commit."
            }),
        );
        assert_eq!(reply_1["status"], "replied");
        assert_eq!(reply_1["exchange_id"], ex1);
        let dup_reply = send_talk(
            &mut talk_host,
            &public_after_reopen,
            json!({
                "op": "reply",
                "session": &talk_sess,
                "exchange_id": ex1,
                "text": "Trying to reply twice."
            }),
        );
        assert_eq!(dup_reply["status"], "refused");
        assert_eq!(dup_reply["reason"], "duplicate_exchange");
        assert_eq!(
            fs::read(&save_path).unwrap(),
            sealed_bytes,
            "{tag}: talk reply delivery must leave series.json byte-identical"
        );

        // Second club commits its sealed extra-inning card -> JOINT REVEAL!
        let events_before_reveal = current_game_events(&table.game.observe(SF).events).len();
        let chosen = send_choice(
            &mut choice_host,
            &mut table,
            json!({
                "op": "choose",
                "player": &opp_player,
                "series": &series_id,
                "revision": rev_after_seal,
                "id": format!("commit-extra-ST-{opp_serial:03}")
            }),
        );
        assert_eq!(
            chosen["status"], "chosen",
            "{tag}: second seal failed: {chosen}"
        );

        let final_sf = table.game.observe(SF);
        let final_ny = table.game.observe(NY);
        assert!(final_sf.extra_commitments.is_none());
        assert!(final_ny.extra_commitments.is_none());

        // Reveal happened ONCE, and Home (NY) resolved BEFORE Visitor (SF)!
        let all_game_events = current_game_events(&final_sf.events);
        let reveal_count = all_game_events
            .iter()
            .filter(|ev| matches!(ev, Event::ExtraPairRevealed { .. }))
            .count();
        assert_eq!(
            reveal_count, 1,
            "{tag}: joint reveal must happen exactly once"
        );

        let reveal_slice = &all_game_events[events_before_reveal..];
        assert!(
            matches!(
                reveal_slice.first(),
                Some(Event::ExtraPairRevealed { cards })
                if cards[0].identity.serial() == 15 && cards[1].identity.serial() == 59
            ),
            "{tag}: expected ExtraPairRevealed [ST-015, ST-059], got {reveal_slice:?}"
        );
        let first_ny_hit = reveal_slice
            .iter()
            .position(|ev| matches!(ev, Event::HitResolved { seat: NY, .. }))
            .expect("NY Home hit resolves");
        let first_sf_hit = reveal_slice
            .iter()
            .position(|ev| matches!(ev, Event::HitResolved { seat: SF, .. }))
            .expect("SF Visitor hit resolves");
        assert!(
            first_ny_hit < first_sf_hit,
            "{tag}: Home (NY) must resolve before Visitor (SF): {reveal_slice:?}"
        );

        // Actual Game 1 final Scorebook: NY 6-4 SF, earned Buy Round revenue SF $12, NY $9!
        assert_eq!(final_sf.final_runs, Some([4, 6]));
        assert_eq!(
            final_sf.game_one_end,
            Some(GameOneEnd::Decided { winner: NY })
        );
        assert_eq!(
            final_sf.field.as_ref().unwrap().diamonds.map(|d| d.score),
            [4, 6]
        );
        assert_eq!(final_sf.standing.unwrap().wins, [0, 1]);
        assert_eq!(final_sf.results.len(), 1);
        assert_eq!(final_sf.results[0].winner, NY);
        assert_eq!(final_sf.results[0].runs, [4, 6]);
        assert_eq!(
            final_sf.revenue.each_ref().map(|r| r.total),
            [12, 9],
            "{tag}: earned Buy Round revenue must be SF $12, NY $9"
        );

        // Replaying the identical second seal on the no-chat control yields byte-identical series.json!
        let opp_card = held_card(&control_game, opp_seat, opp_serial);
        submit(
            &mut control_game,
            opp_seat,
            Action::PlayCard { card: opp_card },
        );
        assert_eq!(
            fs::read(&save_path).unwrap(),
            fs::read(&control_path).unwrap(),
            "{tag}: completed Game 1 series.json must remain byte-for-byte identical to no-chat control"
        );

        // Post-reveal stale/duplicate extra-inning submission is refused without mutating series.json!
        let finished_bytes = fs::read(&save_path).unwrap();
        let after_finish_refusal = send_choice(
            &mut choice_host,
            &mut table,
            json!({
                "op": "choose",
                "player": &opp_player,
                "series": &series_id,
                "revision": rev_after_seal,
                "id": format!("commit-extra-ST-{opp_serial:03}")
            }),
        );
        assert_eq!(after_finish_refusal["status"], "refused");
        assert_eq!(fs::read(&save_path).unwrap(), finished_bytes);
    }
}
