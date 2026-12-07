mod support {
    pub mod seed_61_regulation;
}

use baseball_highlights_unfolded::{
    Event, Game, Refusal, Submission, current_game_events,
    manager::{
        ChoiceHost, ChoiceView, CompanionStore, ManagerBinding, PublicSnapshot, Speaker, Table,
        TalkHost, companion_path,
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{Mutex, MutexGuard},
    time::Instant,
};

fn exec_install_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
use support::seed_61_regulation::{
    NY, SF, held_card, open_extra_inning_ny_sealed, open_extra_inning_sf_sealed,
    open_regulation_ny_to_act, open_regulation_sf_to_act, submit,
};

#[test]
fn choice_and_public_views_enforce_club_privacy_and_sealed_commitments() {
    let dir = tempfile::tempdir().unwrap();
    let reg_path = dir.path().join("seed-61-reg.json");
    let (game, sf_on_deck) = open_regulation_sf_to_act(&reg_path);

    let sf_obs = game.observe(SF);
    let ny_obs = game.observe(NY);
    let sf_hand_ids: Vec<String> = sf_obs.rosters[0]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .map(|c| c.identity.to_string())
        .collect();
    let ny_hand_ids: Vec<String> = ny_obs.rosters[1]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .map(|c| c.identity.to_string())
        .collect();
    let sf_on_deck_id = sf_on_deck.identity.to_string();
    assert_eq!(sf_on_deck_id, "ST-011");

    // SF choice view sees SF hand + SF on_deck + printed text + legal options, NEVER NY private cards.
    let sf_choice = ChoiceView::for_game(&game, SF);
    let sf_wire = serde_json::to_string(&sf_choice).unwrap();
    assert_eq!(
        sf_wire.matches("\"rosters\":").count(),
        1,
        "ChoiceView must serialize exactly one rosters field"
    );
    let sf_json: Value = serde_json::to_value(&sf_choice).unwrap();
    let sf_text = sf_json.to_string();
    assert_eq!(sf_json["seat"], "san_francisco");
    assert_eq!(sf_json["series"], sf_obs.series);
    assert_eq!(sf_json["revision"], sf_obs.revision);
    assert!(sf_json["rosters"][0]["hand"].as_array().unwrap().len() == sf_hand_ids.len());
    assert_eq!(
        sf_json["rosters"][0]["on_deck"]["card"]["identity"],
        "ST-011"
    );
    assert_eq!(sf_json["rosters"][0]["on_deck"]["name"], "Veteran Natural");
    assert!(
        sf_json["rosters"][0]["on_deck"]["immediate_action"]
            .as_str()
            .unwrap()
            .contains("Clutch")
    );
    assert!(sf_json["rosters"][1].get("hand").is_none());
    assert!(sf_json["rosters"][1].get("on_deck").is_none());
    assert!(
        sf_json["options"]
            .as_array()
            .unwrap()
            .iter()
            .any(|opt| { opt["id"].as_str() == Some("play-ST-005") })
    );
    for hidden_ny in &ny_hand_ids {
        assert!(
            !sf_text.contains(hidden_ny),
            "NY private hand card {hidden_ny} leaked into SF ChoiceView: {sf_text}"
        );
    }
    assert!(sf_json.get("transcript").is_none());
    assert!(sf_json.get("chat").is_none());
    assert!(sf_json.get("private_seed").is_none());
    assert!(sf_json["rosters"][0]["lineup"].is_u64());
    assert!(sf_json["free_agent_deck"].is_u64());

    // NY choice view sees NY hand + printed text, NEVER SF hand or SF private On Deck ST-011.
    let ny_choice = ChoiceView::for_game(&game, NY);
    let ny_json: Value = serde_json::to_value(&ny_choice).unwrap();
    let ny_text = ny_json.to_string();
    assert_eq!(ny_json["seat"], "new_york");
    assert!(ny_json["rosters"][0].get("hand").is_none());
    assert!(ny_json["rosters"][0].get("on_deck").is_none());
    assert!(ny_json["rosters"][1]["hand"].as_array().unwrap().len() == ny_hand_ids.len());
    assert!(ny_json["rosters"][1].get("on_deck").is_none());
    assert!(
        !ny_text.contains(&sf_on_deck_id),
        "SF On Deck ST-011 leaked into NY ChoiceView"
    );
    for hidden_sf in &sf_hand_ids {
        assert!(
            !ny_text.contains(hidden_sf),
            "SF private hand card {hidden_sf} leaked into NY ChoiceView: {ny_text}"
        );
    }
    assert!(ny_json["options"].as_array().unwrap().is_empty());

    // Public snapshot for conversation authority has NO hand, NO on_deck, NO legal options for EITHER club.
    let public = PublicSnapshot::from_game(&game);
    let pub_json: Value = serde_json::to_value(&public).unwrap();
    let pub_text = pub_json.to_string();
    assert_eq!(pub_json["series"], sf_obs.series);
    assert_eq!(pub_json["revision"], sf_obs.revision);
    assert!(pub_json["rosters"][0].get("hand").is_none());
    assert!(pub_json["rosters"][0].get("on_deck").is_none());
    assert!(pub_json["rosters"][1].get("hand").is_none());
    assert!(pub_json["rosters"][1].get("on_deck").is_none());
    assert!(pub_json.get("options").is_none());
    assert!(pub_json.get("decision").is_none());
    assert!(pub_json.get("private_seed").is_none());
    assert!(
        !pub_text.contains(&sf_on_deck_id),
        "SF On Deck leaked into PublicSnapshot"
    );
    for hidden in sf_hand_ids.iter().chain(ny_hand_ids.iter()) {
        assert!(
            !pub_text.contains(hidden),
            "private hand card {hidden} leaked into PublicSnapshot: {pub_text}"
        );
    }

    // Extra-inning sealed commitment privacy (both sealing orders before joint reveal):
    // 1) SF seals first -> extra_commitments [true, false]; SF's sealed card stays absent
    //    from NY ChoiceView, PublicSnapshot, field.extra_pair, and current-game events.
    let extra_sf_path = dir.path().join("seed-61-extra-sf.json");
    let (extra_sf_game, sf_sealed, sf_current_events_before_seal) =
        open_extra_inning_sf_sealed(&extra_sf_path);
    let sf_view_sf_sealed = ChoiceView::for_game(&extra_sf_game, SF);
    let ny_view_sf_sealed = ChoiceView::for_game(&extra_sf_game, NY);
    let pub_view_sf_sealed = PublicSnapshot::from_game(&extra_sf_game);
    assert!(
        sf_view_sf_sealed.rosters[0]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .any(|p| p.card == sf_sealed),
        "SF's own sealed card remains visible only in SF's private hand until joint reveal"
    );
    assert!(
        sf_view_sf_sealed.options.is_empty(),
        "SF has no pending extra choice after sealing"
    );
    assert!(sf_view_sf_sealed.rosters[1].hand.is_none());
    assert!(sf_view_sf_sealed.rosters[1].on_deck.is_none());
    assert!(
        !ny_view_sf_sealed.options.is_empty(),
        "NY still has legal extra choices before sealing"
    );
    let ny_extra_choice = serde_json::to_value(&ny_view_sf_sealed).unwrap();
    let extra_public = serde_json::to_value(&pub_view_sf_sealed).unwrap();
    assert_eq!(
        ny_extra_choice["extra_commitments"],
        serde_json::json!([true, false])
    );
    assert!(ny_extra_choice["field"]["extra_pair"].is_null());
    assert!(
        !ny_extra_choice["field"]
            .to_string()
            .contains(&sf_sealed.identity.to_string())
            && !ny_extra_choice["rosters"][0]
                .to_string()
                .contains(&sf_sealed.identity.to_string()),
        "SF sealed card {} leaked into NY field or SF roster view",
        sf_sealed.identity
    );
    assert_eq!(ny_extra_choice["rosters"][0].get("hand"), None);
    assert_eq!(ny_extra_choice["rosters"][0].get("on_deck"), None);
    assert_eq!(
        current_game_events(&ny_view_sf_sealed.public.events).len(),
        sf_current_events_before_seal,
        "sealing SF extra card must not add a revealing current-game event to NY ChoiceView"
    );
    assert_eq!(
        extra_public["extra_commitments"],
        serde_json::json!([true, false])
    );
    assert!(extra_public["field"]["extra_pair"].is_null());
    assert!(
        !extra_public["field"]
            .to_string()
            .contains(&sf_sealed.identity.to_string()),
        "SF sealed card {} leaked into PublicSnapshot field",
        sf_sealed.identity
    );
    assert!(extra_public["rosters"][0].get("hand").is_none());
    assert!(extra_public["rosters"][1].get("hand").is_none());
    assert_eq!(
        current_game_events(&pub_view_sf_sealed.public.events).len(),
        sf_current_events_before_seal,
        "sealing SF extra card must not add a revealing current-game event to PublicSnapshot"
    );
    assert!(
        !current_game_events(&pub_view_sf_sealed.public.events)
            .iter()
            .any(|event| matches!(event, Event::ExtraPairRevealed { .. })),
        "current-game events must not contain ExtraPairRevealed before both clubs seal"
    );

    // 2) NY seals first -> extra_commitments [false, true]; NY's sealed card stays absent
    //    from SF ChoiceView, PublicSnapshot, field.extra_pair, and current-game events.
    let extra_ny_path = dir.path().join("seed-61-extra-ny.json");
    let (extra_ny_game, ny_sealed, ny_current_events_before_seal) =
        open_extra_inning_ny_sealed(&extra_ny_path);
    let sf_view_ny_sealed = ChoiceView::for_game(&extra_ny_game, SF);
    let ny_view_ny_sealed = ChoiceView::for_game(&extra_ny_game, NY);
    let pub_view_ny_sealed = PublicSnapshot::from_game(&extra_ny_game);
    assert!(
        ny_view_ny_sealed.rosters[1]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .any(|p| p.card == ny_sealed),
        "NY's own sealed card remains visible only in NY's private hand until joint reveal"
    );
    assert!(
        ny_view_ny_sealed.options.is_empty(),
        "NY has no pending extra choice after sealing"
    );
    assert!(ny_view_ny_sealed.rosters[0].hand.is_none());
    assert!(ny_view_ny_sealed.rosters[0].on_deck.is_none());
    assert!(
        !sf_view_ny_sealed.options.is_empty(),
        "SF still has legal extra choices before sealing"
    );
    let sf_extra_choice = serde_json::to_value(&sf_view_ny_sealed).unwrap();
    let extra_public_ny = serde_json::to_value(&pub_view_ny_sealed).unwrap();
    assert_eq!(
        sf_extra_choice["extra_commitments"],
        serde_json::json!([false, true])
    );
    assert!(sf_extra_choice["field"]["extra_pair"].is_null());
    assert!(
        !sf_extra_choice["field"]
            .to_string()
            .contains(&ny_sealed.identity.to_string())
            && !sf_extra_choice["rosters"][1]
                .to_string()
                .contains(&ny_sealed.identity.to_string()),
        "NY sealed card {} leaked into SF field or NY roster view",
        ny_sealed.identity
    );
    assert_eq!(sf_extra_choice["rosters"][1].get("hand"), None);
    assert_eq!(sf_extra_choice["rosters"][1].get("on_deck"), None);
    assert_eq!(
        current_game_events(&sf_view_ny_sealed.public.events).len(),
        ny_current_events_before_seal,
        "sealing NY extra card must not add a revealing current-game event to SF ChoiceView"
    );
    assert_eq!(
        extra_public_ny["extra_commitments"],
        serde_json::json!([false, true])
    );
    assert!(extra_public_ny["field"]["extra_pair"].is_null());
    assert!(
        !extra_public_ny["field"]
            .to_string()
            .contains(&ny_sealed.identity.to_string()),
        "NY sealed card {} leaked into PublicSnapshot field",
        ny_sealed.identity
    );
    assert!(extra_public_ny["rosters"][0].get("hand").is_none());
    assert!(extra_public_ny["rosters"][1].get("hand").is_none());
    assert_eq!(
        current_game_events(&pub_view_ny_sealed.public.events).len(),
        ny_current_events_before_seal,
        "sealing NY extra card must not add a revealing current-game event to PublicSnapshot"
    );
    assert!(
        !current_game_events(&pub_view_ny_sealed.public.events)
            .iter()
            .any(|event| matches!(event, Event::ExtraPairRevealed { .. })),
        "current-game events must not contain ExtraPairRevealed before both clubs seal"
    );
}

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
    assert_eq!(answers.len(), 1, "expected immediate answer for {req}");
    answers.pop().unwrap().1
}

#[test]
fn choice_host_claims_commits_wakes_and_refuses_for_both_club_assignments() {
    for (human, opponent, opponent_play_id, human_reply_serial) in
        [(SF, NY, "play-ST-052", 3u8), (NY, SF, "play-ST-005", 52u8)]
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("choice-host.json");
        let (game, _sf_on_deck) = if opponent == NY {
            open_regulation_ny_to_act(&path)
        } else {
            open_regulation_sf_to_act(&path)
        };
        let mut table = DirectTable {
            game,
            settled: true,
        };
        let mut host: ChoiceHost<usize> = ChoiceHost::new(opponent);

        // Claiming the human club is refused.
        let human_claim = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "join", "club": human }),
        );
        assert_eq!(human_claim["status"], "refused");

        // Claiming the opposing club succeeds.
        let joined = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "join", "club": opponent }),
        );
        assert_eq!(joined["status"], "joined", "join failed: {joined}");
        let player = joined["player"].as_str().unwrap().to_owned();
        let series = joined["series"].as_str().unwrap().to_owned();
        let rev = joined["revision"].as_u64().unwrap();
        let bytes_before_refusals = fs::read(&path).unwrap();
        assert_eq!(
            joined["view"]["seat"],
            serde_json::to_value(opponent).unwrap()
        );

        // Second session cannot claim the already-held opposing club.
        let second_claim = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "join", "club": opponent }),
        );
        assert_eq!(second_claim["status"], "refused");

        // Unseated identity is refused on observe and choose.
        let unseated_obs = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "observe", "player": "no-such-session" }),
        );
        assert_eq!(unseated_obs["status"], "refused");
        let unseated_choose = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": "no-such-session", "series": &series, "revision": rev, "id": opponent_play_id }),
        );
        assert_eq!(unseated_choose["status"], "refused");

        // Missing series field is refused without mutating game or series.json.
        let missing_series = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "revision": rev, "id": opponent_play_id }),
        );
        assert_eq!(missing_series["status"], "refused");
        assert_eq!(table.game.revision(), rev);

        // Mismatched series is refused explicitly as WrongSeries without mutating game or series.json.
        let wrong_series = send_choice(
            &mut host,
            &mut table,
            json!({
                "op": "choose",
                "player": &player,
                "series": "00000000000000000000000000000000",
                "revision": rev,
                "id": opponent_play_id
            }),
        );
        assert_eq!(wrong_series["status"], "refused");
        assert_eq!(
            wrong_series["error"].as_str(),
            Some(Refusal::WrongSeries.to_string().as_str())
        );
        assert_eq!(table.game.revision(), rev);
        assert_eq!(fs::read(&path).unwrap(), bytes_before_refusals);

        // Mismatched series with an unrelated revision is still refused as WrongSeries.
        let wrong_series_other_rev = send_choice(
            &mut host,
            &mut table,
            json!({
                "op": "choose",
                "player": &player,
                "series": "00000000000000000000000000000000",
                "revision": rev + 99,
                "id": opponent_play_id
            }),
        );
        assert_eq!(wrong_series_other_rev["status"], "refused");
        assert_eq!(
            wrong_series_other_rev["error"].as_str(),
            Some(Refusal::WrongSeries.to_string().as_str())
        );
        assert_eq!(table.game.revision(), rev);

        // Stale revision is refused without mutating the game.
        let stale = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "series": &series, "revision": rev - 1, "id": opponent_play_id }),
        );
        assert_eq!(stale["status"], "refused");
        assert_eq!(table.game.revision(), rev);

        // Illegal option ID is refused without mutating the game.
        let illegal = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "series": &series, "revision": rev, "id": "play-FA-104" }),
        );
        assert_eq!(illegal["status"], "refused");
        assert_eq!(table.game.revision(), rev);
        assert_eq!(fs::read(&path).unwrap(), bytes_before_refusals);

        // Legal opponent choice commits via Game::submit and advances revision & turn.
        let chosen = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "series": &series, "revision": rev, "id": opponent_play_id }),
        );
        assert_eq!(chosen["status"], "chosen", "legal choose failed: {chosen}");
        assert_eq!(chosen["revision"], rev + 1);
        assert_eq!(table.game.revision(), rev + 1);
        assert_eq!(
            chosen["view"]["acting_manager"],
            serde_json::to_value(human).unwrap()
        );

        // Reopen from disk to prove the exact same Game::submit commit landed on series.json.
        let reopened = Game::open_game_one(&path, Some(61)).unwrap();
        assert_eq!(reopened.revision(), rev + 1);

        // Repeated submission at old revision is refused as stale.
        let repeated = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "series": &series, "revision": rev, "id": opponent_play_id }),
        );
        assert_eq!(repeated["status"], "refused");

        // Wrong-seat action at the new revision (now human's turn) is refused.
        let wrong_seat = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "series": &series, "revision": rev + 1, "id": opponent_play_id }),
        );
        assert_eq!(wrong_seat["status"], "refused");

        // Wait holds while human thinks, then wakes once human commits their turn.
        let held = host.receive(
            &mut table,
            99usize,
            &json!({ "op": "wait", "player": &player }).to_string(),
            Instant::now(),
        );
        assert!(held.is_empty(), "wait should hold while human decides");

        let human_card = held_card(&table.game, human, human_reply_serial);
        submit(
            &mut table.game,
            human,
            baseball_highlights_unfolded::Action::PlayCard { card: human_card },
        );
        let woken = host.poll(&table, Instant::now());
        assert_eq!(
            woken.len(),
            1,
            "wait must wake once it is opponent's turn again"
        );
        assert_eq!(woken[0].0, 99usize);
        assert_eq!(woken[0].1["status"], "decision");
        assert_eq!(woken[0].1["revision"], rev + 2);
        assert_eq!(
            woken[0].1["view"]["acting_manager"],
            serde_json::to_value(opponent).unwrap()
        );

        // Leave ends the session; subsequent requests with its identity are refused.
        let left = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "leave", "player": &player }),
        );
        assert_eq!(left["status"], "left");
        let after_leave = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "observe", "player": &player }),
        );
        assert_eq!(after_leave["status"], "refused");
    }
}

fn send_talk(host: &mut TalkHost<usize>, public: &PublicSnapshot, req: Value) -> Value {
    let mut answers = host.receive(public, 1usize, &req.to_string(), Instant::now());
    assert_eq!(answers.len(), 1, "expected immediate talk answer for {req}");
    answers.pop().unwrap().1
}

#[test]
fn talk_host_isolates_public_conversation_persists_independently_and_preserves_series_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let with_chat_path = dir.path().join("series-with-chat.json");
    let without_chat_path = dir.path().join("series-without-chat.json");

    // Start both paths from the exact same committed Seed 61 regulation save bytes (SF to act,
    // holding private On Deck ST-011 and private hand).
    let (mut game_with_chat, _sf_on_deck) = open_regulation_sf_to_act(&with_chat_path);
    fs::copy(&with_chat_path, &without_chat_path).unwrap();
    let mut game_without_chat = Game::open_game_one(&without_chat_path, Some(61)).unwrap();
    assert_eq!(
        fs::read(&with_chat_path).unwrap(),
        fs::read(&without_chat_path).unwrap()
    );

    let series_id = game_with_chat.observe(SF).series;
    let initial_rev = game_with_chat.revision();
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "deterministic-probe".into(),
    };
    let comp_path = companion_path(&with_chat_path);
    let store = CompanionStore::open(&comp_path, &series_id, binding.clone()).unwrap();
    let mut talk: TalkHost<usize> = TalkHost::new(store);
    let public = PublicSnapshot::from_game(&game_with_chat);

    // Join public talk session and inspect view privacy.
    let joined = send_talk(&mut talk, &public, json!({ "op": "join" }));
    assert_eq!(joined["status"], "joined");
    let session_1 = joined["session"].as_str().unwrap().to_owned();
    let joined_text = joined.to_string();
    assert!(
        !joined_text.contains("ST-011"),
        "SF On Deck leaked into talk join view"
    );
    assert!(
        !joined_text.contains(&with_chat_path.display().to_string()),
        "save path leaked into talk join view"
    );
    assert!(joined["view"]["game"]["rosters"][0].get("hand").is_none());
    assert!(joined["view"]["game"]["rosters"][1].get("hand").is_none());
    assert!(joined["view"]["game"].get("options").is_none());

    // Talk authority refuses any choose / action attempt without leaking paths or private data.
    let choose_refused = send_talk(
        &mut talk,
        &public,
        json!({ "op": "choose", "player": &session_1, "revision": initial_rev, "id": "play-ST-005" }),
    );
    assert_eq!(choose_refused["status"], "refused");
    assert_eq!(choose_refused["reason"], "unsupported_operation");
    assert!(!choose_refused.to_string().contains("ST-011"));
    assert!(
        !choose_refused
            .to_string()
            .contains(&with_chat_path.display().to_string())
    );
    assert_eq!(game_with_chat.revision(), initial_rev);

    // Talk client waits for an exchange.
    let held = talk.receive(
        &public,
        10usize,
        &json!({ "op": "wait", "session": &session_1 }).to_string(),
        Instant::now(),
    );
    assert!(held.is_empty());

    // Human sends move-like text at a pending human choice -> wakes talk wait, NEVER alters game.
    let (ex1, woken) = talk
        .human_say(&public, "Play ST-052 and Sign FA-104", Instant::now())
        .unwrap();
    assert_eq!(ex1, 1);
    assert_eq!(woken.len(), 1);
    assert_eq!(woken[0].0, 10usize);
    assert_eq!(woken[0].1["status"], "exchange");
    assert_eq!(woken[0].1["exchange"]["exchange_id"], 1);
    assert_eq!(game_with_chat.revision(), initial_rev);
    assert_eq!(
        fs::read(&with_chat_path).unwrap(),
        fs::read(&without_chat_path).unwrap(),
        "human chat must not alter series.json bytes"
    );

    // Human commits their real baseball choice BEFORE the opposing manager's reply arrives.
    let sf_card = held_card(&game_with_chat, SF, 5);
    submit(
        &mut game_with_chat,
        SF,
        baseball_highlights_unfolded::Action::PlayCard { card: sf_card },
    );
    submit(
        &mut game_without_chat,
        SF,
        baseball_highlights_unfolded::Action::PlayCard { card: sf_card },
    );
    assert_eq!(game_with_chat.revision(), initial_rev + 1);
    let public_after_play = PublicSnapshot::from_game(&game_with_chat);

    // Opposing manager delivers reply for exchange 1 once.
    let reply_1 = send_talk(
        &mut talk,
        &public_after_play,
        json!({ "op": "reply", "session": &session_1, "exchange_id": ex1, "text": "Talk is cheap, see you on the diamond." }),
    );
    assert_eq!(reply_1["status"], "replied");
    assert_eq!(reply_1["exchange_id"], ex1);
    assert_eq!(reply_1["delivered_while_muted"], false);

    // Duplicate reply for the same exchange ID is rejected.
    let dup = send_talk(
        &mut talk,
        &public_after_play,
        json!({ "op": "reply", "session": &session_1, "exchange_id": ex1, "text": "Duplicate reply" }),
    );
    assert_eq!(dup["status"], "refused");
    assert_eq!(dup["reason"], "duplicate_exchange");

    // New talk connection supersedes session_1; late reply from session_1 is disregarded.
    let joined_2 = send_talk(&mut talk, &public_after_play, json!({ "op": "join" }));
    assert_eq!(joined_2["status"], "joined");
    let session_2 = joined_2["session"].as_str().unwrap().to_owned();
    assert_ne!(session_1, session_2);

    let (ex2, _) = talk
        .human_say(
            &public_after_play,
            "Nice fastball coming up?",
            Instant::now(),
        )
        .unwrap();
    let late = send_talk(
        &mut talk,
        &public_after_play,
        json!({ "op": "reply", "session": &session_1, "exchange_id": ex2, "text": "Stale connection reply" }),
    );
    assert_eq!(late["status"], "refused");
    assert_eq!(late["reason"], "superseded_connection");
    assert_eq!(talk.record().pending_exchanges.len(), 1);

    // Mute ON before pre-existing exchange #2 reply arrives.
    let mute_woken = talk
        .set_muted(&public_after_play, true, Instant::now())
        .unwrap();
    assert!(mute_woken.is_empty());
    assert!(talk.record().muted);

    // Pre-existing reply arrives while muted: recorded once with delivered_while_muted=true,
    // kept out of visible_messages while muted, and duplicate still refused.
    let muted_reply = send_talk(
        &mut talk,
        &public_after_play,
        json!({ "op": "reply", "session": &session_2, "exchange_id": ex2, "text": "Wait and see." }),
    );
    assert_eq!(muted_reply["status"], "replied");
    assert_eq!(muted_reply["delivered_while_muted"], true);
    assert!(talk.record().muted);
    assert!(
        !talk
            .visible_transcript()
            .iter()
            .any(|msg| msg.text == "Wait and see."),
        "reply arriving while muted must stay suppressed from live feed while muted"
    );

    // While muted, wait holds and a new human message does NOT wake it until unmuted.
    let held_muted = talk.receive(
        &public_after_play,
        20usize,
        &json!({ "op": "wait", "session": &session_2 }).to_string(),
        Instant::now(),
    );
    assert!(held_muted.is_empty());
    let (ex3, woken_while_muted) = talk
        .human_say(
            &public_after_play,
            "Still quiet in the booth?",
            Instant::now(),
        )
        .unwrap();
    assert_eq!(ex3, 3);
    assert!(
        woken_while_muted.is_empty(),
        "wait must NOT wake while muted"
    );

    // Unmuting wakes the held talk wait immediately for exchange #3.
    let woken_on_unmute = talk
        .set_muted(&public_after_play, false, Instant::now())
        .unwrap();
    assert_eq!(woken_on_unmute.len(), 1);
    assert_eq!(woken_on_unmute[0].0, 20usize);
    assert_eq!(woken_on_unmute[0].1["status"], "exchange");
    assert_eq!(woken_on_unmute[0].1["exchange"]["exchange_id"], ex3);

    // Close talk host, reopen both series.json and companion record, verify full return state!
    let _ = talk.close("Table closing");
    drop(talk);

    let reopened_game = Game::open_game_one(&with_chat_path, Some(61)).unwrap();
    assert_eq!(reopened_game.revision(), initial_rev + 1);
    let reopened_store = CompanionStore::open(&comp_path, &series_id, binding.clone()).unwrap();
    let mut reopened_talk: TalkHost<usize> = TalkHost::new(reopened_store);
    assert_eq!(reopened_talk.record().manager, binding);
    assert!(!reopened_talk.record().muted);
    assert_eq!(reopened_talk.record().transcript.len(), 5);
    assert_eq!(reopened_talk.record().transcript[0].speaker, Speaker::Human);
    assert_eq!(
        reopened_talk.record().transcript[1].speaker,
        Speaker::Manager
    );
    assert_eq!(reopened_talk.record().pending_exchanges.len(), 1);
    assert_eq!(reopened_talk.record().pending_exchanges[0].exchange_id, ex3);

    // Muted=true also persists cleanly across reopen, and a mismatched series ID is refused.
    reopened_talk
        .set_muted(&public_after_play, true, Instant::now())
        .unwrap();
    drop(reopened_talk);
    let reopened_muted = CompanionStore::open(&comp_path, &series_id, binding.clone()).unwrap();
    assert!(reopened_muted.record().muted);
    let wrong_series = CompanionStore::open(
        &comp_path,
        "00000000000000000000000000000000",
        binding.clone(),
    );
    assert!(
        wrong_series.is_err(),
        "companion record must refuse a mismatched series identity"
    );

    // Exact byte-for-byte series.json parity: chat and refusals NEVER touched series.json!
    assert_eq!(
        fs::read(&with_chat_path).unwrap(),
        fs::read(&without_chat_path).unwrap(),
        "series.json bytes WITH chat exchange must be byte-for-byte identical to WITHOUT chat"
    );
}

#[test]
fn talk_host_rewakes_interrupted_wait_and_separates_clean_leave_from_superseded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("talk-wait-leave.json");
    let (game, _sf_on_deck) = open_regulation_sf_to_act(&path);
    let series_id = game.observe(SF).series;
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "deterministic-probe".into(),
    };
    let store = CompanionStore::open(companion_path(&path), &series_id, binding).unwrap();
    let mut talk: TalkHost<usize> = TalkHost::new(store);
    let public = PublicSnapshot::from_game(&game);

    // 1. Interrupted wait on the same talk session re-wakes on the next wait until read via observe/reply.
    let joined_1 = send_talk(&mut talk, &public, json!({ "op": "join" }));
    let s1 = joined_1["session"].as_str().unwrap().to_owned();
    let (ex1, _) = talk
        .human_say(&public, "Ready for the first pitch?", Instant::now())
        .unwrap();
    assert_eq!(ex1, 1);

    // First wait wakes with ex1 (again: false).
    let wake_1 = talk.receive(
        &public,
        1usize,
        &json!({ "op": "wait", "session": &s1 }).to_string(),
        Instant::now(),
    );
    assert_eq!(wake_1.len(), 1);
    assert_eq!(wake_1[0].1["status"], "exchange");
    assert_eq!(wake_1[0].1["again"], false);
    assert_eq!(wake_1[0].1["exchange"]["exchange_id"], ex1);

    // Client never called observe/reply (wait answer lost/interrupted): next wait on SAME session re-wakes!
    let wake_again = talk.receive(
        &public,
        2usize,
        &json!({ "op": "wait", "session": &s1 }).to_string(),
        Instant::now(),
    );
    assert_eq!(wake_again.len(), 1);
    assert_eq!(wake_again[0].1["status"], "exchange");
    assert_eq!(wake_again[0].1["again"], true);
    assert_eq!(wake_again[0].1["exchange"]["exchange_id"], ex1);

    // Once the session calls observe (reading the pending exchange), wait holds instead of spuriously re-waking.
    let observed = send_talk(
        &mut talk,
        &public,
        json!({ "op": "observe", "session": &s1 }),
    );
    assert_eq!(observed["status"], "observed");
    let held_after_observe = talk.receive(
        &public,
        3usize,
        &json!({ "op": "wait", "session": &s1 }).to_string(),
        Instant::now(),
    );
    assert!(
        held_after_observe.is_empty(),
        "wait must not spuriously re-wake after observe already read ex1"
    );

    // A new human prompt wakes that held wait with again: false.
    let (ex2, woken_ex2) = talk
        .human_say(&public, "Second pitch incoming.", Instant::now())
        .unwrap();
    assert_eq!(ex2, 2);
    assert_eq!(woken_ex2.len(), 1);
    assert_eq!(woken_ex2[0].0, 3usize);
    assert_eq!(woken_ex2[0].1["status"], "exchange");
    assert_eq!(woken_ex2[0].1["again"], false);
    assert_eq!(woken_ex2[0].1["exchange"]["exchange_id"], ex2);

    // Replying to both exchanges leaves no pending exchange, so wait holds cleanly.
    let r1 = send_talk(
        &mut talk,
        &public,
        json!({ "op": "reply", "session": &s1, "exchange_id": ex1, "text": "Always ready." }),
    );
    assert_eq!(r1["status"], "replied");
    let r2 = send_talk(
        &mut talk,
        &public,
        json!({ "op": "reply", "session": &s1, "exchange_id": ex2, "text": "Bring it on." }),
    );
    assert_eq!(r2["status"], "replied");
    let held_after_reply = talk.receive(
        &public,
        4usize,
        &json!({ "op": "wait", "session": &s1 }).to_string(),
        Instant::now(),
    );
    assert!(
        held_after_reply.is_empty(),
        "wait must hold once all pending exchanges have been replied to"
    );

    // 2. Clean leave retires the session without marking it superseded -> later requests are "unseated".
    let leave_answers = talk.receive(
        &public,
        5usize,
        &json!({ "op": "leave", "session": &s1 }).to_string(),
        Instant::now(),
    );
    assert_eq!(leave_answers.len(), 2);
    assert_eq!(leave_answers[0].0, 4usize);
    assert_eq!(leave_answers[0].1["status"], "ended");
    assert_eq!(leave_answers[1].0, 5usize);
    assert_eq!(leave_answers[1].1["status"], "left");

    let after_clean_leave = send_talk(
        &mut talk,
        &public,
        json!({ "op": "observe", "session": &s1 }),
    );
    assert_eq!(after_clean_leave["status"], "refused");
    assert_eq!(after_clean_leave["reason"], "unseated");

    // 3. Replacing an active session with a newer join marks the old identity superseded -> "superseded_connection".
    let joined_2 = send_talk(&mut talk, &public, json!({ "op": "join" }));
    let s2 = joined_2["session"].as_str().unwrap().to_owned();
    let held_s2 = talk.receive(
        &public,
        6usize,
        &json!({ "op": "wait", "session": &s2 }).to_string(),
        Instant::now(),
    );
    assert!(held_s2.is_empty());

    let join_3_answers = talk.receive(
        &public,
        7usize,
        &json!({ "op": "join" }).to_string(),
        Instant::now(),
    );
    assert_eq!(join_3_answers.len(), 2);
    assert_eq!(join_3_answers[0].0, 6usize);
    assert_eq!(join_3_answers[0].1["status"], "superseded");
    assert_eq!(join_3_answers[1].0, 7usize);
    assert_eq!(join_3_answers[1].1["status"], "joined");
    let s3 = join_3_answers[1].1["session"].as_str().unwrap().to_owned();

    let after_supersede = send_talk(
        &mut talk,
        &public,
        json!({ "op": "observe", "session": &s2 }),
    );
    assert_eq!(after_supersede["status"], "refused");
    assert_eq!(after_supersede["reason"], "superseded_connection");

    // 4. Clean close also retires s3 without marking it superseded -> "unseated".
    let _ = talk.close("Table closing");
    let after_close = send_talk(
        &mut talk,
        &public,
        json!({ "op": "observe", "session": &s3 }),
    );
    assert_eq!(after_close["status"], "refused");
    assert_eq!(after_close["reason"], "unseated");
}

#[test]
fn choice_host_choose_wait_standing_and_reconnect_after_restart() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("choose-wait.json");
    let (game, _sf_on_deck) = open_regulation_ny_to_act(&path);
    let mut table = DirectTable {
        game,
        settled: true,
    };
    let mut host: ChoiceHost<usize> = ChoiceHost::new(NY);
    let t0 = Instant::now();

    let joined = host.receive(
        &mut table,
        1,
        &json!({ "op": "join", "club": "new_york", "session": "codex:thread-alpha" }).to_string(),
        t0,
    );
    assert_eq!(joined.len(), 1);
    assert_eq!(joined[0].1["status"], "joined");
    let player = joined[0].1["player"].as_str().unwrap().to_owned();
    let series = joined[0].1["series"].as_str().unwrap().to_owned();
    let rev0 = joined[0].1["revision"].as_u64().unwrap();

    // 1. Refused choose with wait: true returns immediately without holding.
    let refused_wait = host.receive(
        &mut table,
        2,
        &json!({
            "op": "choose",
            "player": &player,
            "series": &series,
            "revision": rev0,
            "id": "play-ST-999",
            "wait": true,
            "timeout_seconds": 30
        })
        .to_string(),
        t0,
    );
    assert_eq!(refused_wait.len(), 1);
    assert_eq!(refused_wait[0].0, 2);
    assert_eq!(refused_wait[0].1["status"], "refused");

    // 2. Legal choose with wait: true when turn passes to SF -> applied immediately, reply held!
    let held_wait = host.receive(
        &mut table,
        3,
        &json!({
            "op": "choose",
            "player": &player,
            "series": &series,
            "revision": rev0,
            "id": "play-ST-052",
            "wait": true,
            "timeout_seconds": 30
        })
        .to_string(),
        t0,
    );
    assert!(
        held_wait.is_empty(),
        "choose with wait:true must hold when turn passes to opponent: {held_wait:?}"
    );
    assert_eq!(table.game.revision(), rev0 + 1);
    assert_eq!(table.game.observe(SF).acting_manager, Some(SF));

    // When human SF plays ST-003, NY gets Turn 2 decision -> wait 3 wakes with choice standing "applied"!
    let sf_card = held_card(&table.game, SF, 3);
    submit(
        &mut table.game,
        SF,
        baseball_highlights_unfolded::Action::PlayCard { card: sf_card },
    );
    let woken = host.poll(&table, t0 + Duration::from_secs(2));
    assert_eq!(woken.len(), 1);
    assert_eq!(woken[0].0, 3);
    assert_eq!(woken[0].1["status"], "decision");
    assert_eq!(woken[0].1["revision"], rev0 + 2);
    assert_eq!(woken[0].1["choice"]["id"], "play-ST-052");
    assert_eq!(woken[0].1["choice"]["standing"], "applied");
    assert!(woken[0].1["choice"]["label"].as_str().is_some());

    // 3. Unsettled table + choose with wait: true -> held choice + held wait; settles to applied, then elapses on timeout!
    table.settled = false;
    let rev2 = table.game.revision();
    let held_on_unsettled = host.receive(
        &mut table,
        4,
        &json!({
            "op": "choose",
            "player": &player,
            "series": &series,
            "revision": rev2,
            "id": "play-ST-047",
            "wait": true,
            "timeout_seconds": 5
        })
        .to_string(),
        t0 + Duration::from_secs(3),
    );
    assert!(held_on_unsettled.is_empty());
    assert!(host.has_held_choice());
    assert_eq!(table.game.revision(), rev2);

    // Table settles -> held choice commits, turn passes to SF, wait 4 remains held with standing "applied".
    table.settled = true;
    let after_settle = host.settle(&mut table, t0 + Duration::from_secs(4));
    assert!(after_settle.is_empty());
    assert!(!host.has_held_choice());
    assert_eq!(table.game.revision(), rev2 + 1);

    // Timeout elapses -> wait 4 wakes with status "elapsed" and choice standing "applied".
    let elapsed = host.poll(&table, t0 + Duration::from_secs(9));
    assert_eq!(elapsed.len(), 1);
    assert_eq!(elapsed[0].0, 4);
    assert_eq!(elapsed[0].1["status"], "elapsed");
    assert_eq!(elapsed[0].1["choice"]["id"], "play-ST-047");
    assert_eq!(elapsed[0].1["choice"]["standing"], "applied");

    // 4. Held choice that becomes stale before settling -> settles as released and wakes wait with standing "released"!
    while table.game.observe(SF).decision.is_some() {
        let sf_action = ChoiceView::for_game(&table.game, SF).options[0].action;
        submit(&mut table.game, SF, sf_action);
    }
    let rev4 = table.game.revision();
    let ny_opt = ChoiceView::for_game(&table.game, NY).options[0].id.clone();
    table.settled = false;
    let held_stale = host.receive(
        &mut table,
        5,
        &json!({
            "op": "choose",
            "player": &player,
            "series": &series,
            "revision": rev4,
            "id": &ny_opt,
            "wait": true
        })
        .to_string(),
        t0 + Duration::from_secs(10),
    );
    assert!(held_stale.is_empty());
    assert!(host.has_held_choice());
    // Suppose another commit moved revision forward while unsettled (e.g. a legal table action):
    // We simulate via Game::submit directly for NY so rev4 advances before settle.
    let ny_obs = table.game.observe(NY);
    let first_action = ChoiceView::for_game(&table.game, NY).options[0].action;
    table.game.submit(ny_obs.submission(first_action)).unwrap();
    table.settled = true;
    let released = host.settle(&mut table, t0 + Duration::from_secs(11));
    assert_eq!(released.len(), 1);
    assert_eq!(released[0].0, 5);
    assert_eq!(released[0].1["status"], "released");
    assert_eq!(released[0].1["choice"]["id"], ny_opt);
    assert_eq!(released[0].1["choice"]["standing"], "released");

    // 5. Restart table from same save: reconnecting with prior player + CODEX_THREAD_ID succeeds without duplicating!
    let rev_before_restart = table.game.revision();
    let reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.revision(), rev_before_restart);
    let mut restarted_table = DirectTable {
        game: reopened,
        settled: true,
    };
    let mut restarted_host: ChoiceHost<usize> = ChoiceHost::new(NY);
    let rejoined = restarted_host.receive(
        &mut restarted_table,
        6,
        &json!({
            "op": "join",
            "club": "new_york",
            "player": &player,
            "session": "codex:thread-alpha"
        })
        .to_string(),
        t0 + Duration::from_secs(12),
    );
    assert_eq!(rejoined.len(), 1);
    assert_eq!(rejoined[0].1["status"], "joined");
    assert_eq!(rejoined[0].1["revision"], rev_before_restart);
    assert_eq!(restarted_table.game.revision(), rev_before_restart);

    // 6. Immediate follow-up decision for the SAME club (e.g. buy round Sign -> Demote): choose with wait:true answers immediately!
    let buy_path = dir.path().join("buy-choose-wait.json");
    let mut buy_game = Game::open(&buy_path).unwrap();
    // Choose NY to buy first so NY has Sign -> Demote consecutive decisions.
    let sf_obs = buy_game.observe(SF);
    buy_game
        .submit(sf_obs.submission(baseball_highlights_unfolded::Action::ChooseOrder { first: NY }))
        .unwrap();
    let mut buy_table = DirectTable {
        game: buy_game,
        settled: true,
    };
    let mut buy_host: ChoiceHost<usize> = ChoiceHost::new(NY);
    let buy_joined = send_choice(
        &mut buy_host,
        &mut buy_table,
        json!({ "op": "join", "club": "new_york" }),
    );
    let buy_player = buy_joined["player"].as_str().unwrap().to_owned();
    let buy_series = buy_joined["series"].as_str().unwrap().to_owned();
    let buy_rev = buy_joined["revision"].as_u64().unwrap();
    let sign_id = buy_joined["view"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|opt| {
            let id = opt["id"].as_str()?;
            id.starts_with("sign-").then(|| id.to_owned())
        })
        .expect("NY can sign a free agent");
    let immediate = buy_host.receive(
        &mut buy_table,
        7,
        &json!({
            "op": "choose",
            "player": &buy_player,
            "series": &buy_series,
            "revision": buy_rev,
            "id": &sign_id,
            "wait": true,
            "timeout_seconds": 30
        })
        .to_string(),
        t0,
    );
    assert_eq!(
        immediate.len(),
        1,
        "choose with wait:true must answer immediately when same club has another decision (Demote)"
    );
    assert_eq!(immediate[0].0, 7);
    assert_eq!(immediate[0].1["status"], "chosen");
    assert!(
        !immediate[0].1["view"]["options"]
            .as_array()
            .unwrap()
            .is_empty(),
        "immediate answer must carry the follow-up Demote options"
    );
}

#[test]
fn talk_host_reply_wait_and_human_talk_protocol_isolation() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("talk-wait.json");
    let (game, _sf_on_deck) = open_regulation_sf_to_act(&save_path);
    let public = PublicSnapshot::from_game(&game);
    let comp_path = companion_path(&save_path);
    let store = CompanionStore::open(
        &comp_path,
        &public.public.series,
        ManagerBinding {
            club: NY,
            name: "Casey Stengel".into(),
            provider: "codex".into(),
        },
    )
    .unwrap();
    let mut talk: TalkHost<usize> = TalkHost::new(store);
    let t0 = Instant::now();

    // 1. talk.sock refuses every human-only operation as unsupported_operation.
    for forbidden in [
        json!({ "op": "status" }),
        json!({ "op": "transcript" }),
        json!({ "op": "say", "text": "Hello" }),
        json!({ "op": "wait_reply", "exchange_id": 1 }),
        json!({ "op": "mute" }),
        json!({ "op": "unmute" }),
    ] {
        let answers = talk.receive(&public, 1, &forbidden.to_string(), t0);
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].1["status"], "refused");
        assert_eq!(answers[0].1["reason"], "unsupported_operation");
    }

    // 2. human-talk status before agent joins shows talk_connected = false.
    let st0 = talk.receive_human(&public, 10, &json!({ "op": "status" }).to_string(), t0);
    assert_eq!(st0.len(), 1);
    assert_eq!(st0[0].1["status"], "ok");
    assert_eq!(st0[0].1["talk_connected"], false);
    assert_eq!(st0[0].1["muted"], false);
    assert_eq!(st0[0].1["transcript_len"], 0);

    // 3. Agent joins with optional session_id; human status shows talk_connected = true.
    let joined = talk.receive(
        &public,
        2,
        &json!({ "op": "join", "session_id": "codex:talk-thread-1" }).to_string(),
        t0,
    );
    assert_eq!(joined.len(), 1);
    assert_eq!(joined[0].1["status"], "joined");
    let session = joined[0].1["session"].as_str().unwrap().to_owned();

    let st1 = talk.receive_human(&public, 11, &json!({ "op": "status" }).to_string(), t0);
    assert_eq!(st1[0].1["talk_connected"], true);

    // 4. Human says two messages via human-talk -> ex1, ex2; human starts wait_reply on ex1.
    let say1 = talk.receive_human(
        &public,
        12,
        &json!({ "op": "say", "text": "Ready for the first pitch?" }).to_string(),
        t0,
    );
    assert_eq!(say1.len(), 1);
    assert_eq!(say1[0].0, 12);
    assert_eq!(say1[0].1["status"], "sent");
    let ex1 = say1[0].1["exchange_id"].as_u64().unwrap();

    let say2 = talk.receive_human(
        &public,
        13,
        &json!({ "op": "say", "text": "And watch out for our leadoff hitter." }).to_string(),
        t0,
    );
    let ex2 = say2[0].1["exchange_id"].as_u64().unwrap();

    let wait_h1 = talk.receive_human(
        &public,
        14,
        &json!({ "op": "wait_reply", "exchange_id": ex1, "timeout_seconds": 10 }).to_string(),
        t0,
    );
    assert!(wait_h1.is_empty(), "wait_reply must hold until replied");

    // 5. Agent replies to ex1 with wait: true -> because ex2 is STILL unread and unmuted,
    //    reply returns IMMEDIATELY (not held) AND wakes wait_h1 with the reply!
    let r1 = talk.receive(
        &public,
        3,
        &json!({
            "op": "reply",
            "session": &session,
            "exchange_id": ex1,
            "text": "Always ready in the Bronx.",
            "wait": true,
            "timeout_seconds": 15
        })
        .to_string(),
        t0 + Duration::from_secs(1),
    );
    assert_eq!(
        r1.len(),
        2,
        "expected agent immediate reply + human wait_reply wake: {r1:?}"
    );
    let agent_r1 = r1.iter().find(|(id, _)| *id == 3).unwrap();
    let human_w1 = r1.iter().find(|(id, _)| *id == 14).unwrap();
    assert_eq!(agent_r1.1["status"], "replied");
    assert_eq!(agent_r1.1["exchange_id"], ex1);
    assert_eq!(human_w1.1["status"], "replied");
    assert_eq!(human_w1.1["exchange_id"], ex1);
    assert_eq!(human_w1.1["reply"]["text"], "Always ready in the Bronx.");

    // 6. Calling wait_reply for already-answered ex1 returns immediately!
    let wait_already = talk.receive_human(
        &public,
        15,
        &json!({ "op": "wait_reply", "exchange_id": ex1 }).to_string(),
        t0 + Duration::from_secs(2),
    );
    assert_eq!(wait_already.len(), 1);
    assert_eq!(wait_already[0].1["status"], "replied");
    assert_eq!(
        wait_already[0].1["reply"]["text"],
        "Always ready in the Bronx."
    );

    // 7. Agent replies to ex2 with wait: true -> no more unread pending exchanges, so agent wait HOLDS!
    let r2 = talk.receive(
        &public,
        4,
        &json!({
            "op": "reply",
            "session": &session,
            "exchange_id": ex2,
            "text": "We have seen plenty of leadoff hitters.",
            "wait": true,
            "timeout_seconds": 10
        })
        .to_string(),
        t0 + Duration::from_secs(3),
    );
    assert!(
        r2.is_empty(),
        "reply with wait:true must hold when no other unread pending exchange exists: {r2:?}"
    );

    // 8. Human sends ex3 via human-talk -> immediately wakes agent's held reply--wait (id 4) with exchange ex3 and prior reply info!
    let say3 = talk.receive_human(
        &public,
        16,
        &json!({ "op": "say", "text": "Nice inning!" }).to_string(),
        t0 + Duration::from_secs(4),
    );
    assert_eq!(
        say3.len(),
        2,
        "say must answer human AND wake held agent wait: {say3:?}"
    );
    let human_say3 = say3.iter().find(|(id, _)| *id == 16).unwrap();
    let agent_wake3 = say3.iter().find(|(id, _)| *id == 4).unwrap();
    let ex3 = human_say3.1["exchange_id"].as_u64().unwrap();
    assert_eq!(human_say3.1["status"], "sent");
    assert_eq!(agent_wake3.1["status"], "exchange");
    assert_eq!(agent_wake3.1["exchange"]["exchange_id"], ex3);
    assert_eq!(agent_wake3.1["replied"]["exchange_id"], ex2);

    // 9. Human starts wait_reply on ex3 with 3s timeout -> elapses cleanly when agent doesn't reply in time.
    let wait_h3 = talk.receive_human(
        &public,
        17,
        &json!({ "op": "wait_reply", "exchange_id": ex3, "timeout_seconds": 3 }).to_string(),
        t0 + Duration::from_secs(5),
    );
    assert!(wait_h3.is_empty());
    let elapsed_h3 = talk.poll(&public, t0 + Duration::from_secs(9));
    assert_eq!(elapsed_h3.len(), 1);
    assert_eq!(elapsed_h3[0].0, 17);
    assert_eq!(elapsed_h3[0].1["status"], "elapsed");
    assert_eq!(elapsed_h3[0].1["exchange_id"], ex3);

    // 10. Human mutes and unmutes via human-talk; transcript shows visible_transcript!
    let muted = talk.receive_human(
        &public,
        18,
        &json!({ "op": "mute" }).to_string(),
        t0 + Duration::from_secs(10),
    );
    assert_eq!(muted[0].1["status"], "ok");
    assert_eq!(muted[0].1["muted"], true);

    let transcript = talk.receive_human(
        &public,
        19,
        &json!({ "op": "transcript" }).to_string(),
        t0 + Duration::from_secs(10),
    );
    assert_eq!(transcript[0].1["status"], "ok");
    assert_eq!(transcript[0].1["muted"], true);
    assert_eq!(transcript[0].1["transcript"].as_array().unwrap().len(), 5);
    assert_eq!(
        transcript[0].1["visible_transcript"]
            .as_array()
            .unwrap()
            .len(),
        5
    );

    let unmuted = talk.receive_human(
        &public,
        20,
        &json!({ "op": "unmute" }).to_string(),
        t0 + Duration::from_secs(11),
    );
    assert_eq!(unmuted[0].1["status"], "ok");
    assert_eq!(unmuted[0].1["muted"], false);
}

#[test]
fn manager_folders_install_isolates_roles_embeds_codex_wait_and_refuses_foreign_files() {
    use baseball_highlights_unfolded::manager::ManagerFolders;
    use unfolded_agent_players::folder::CODEX_WAIT;

    let _exec_guard = exec_install_lock();
    let dir = tempfile::tempdir().unwrap();
    let fake_choice_bin = dir.path().join("built-choice");
    let fake_talk_bin = dir.path().join("built-talk");
    fs::write(&fake_choice_bin, b"#!/bin/sh\necho choice\n").unwrap();
    fs::write(&fake_talk_bin, b"#!/bin/sh\necho talk\n").unwrap();

    let root = dir.path().join("manager-root");
    let folders = ManagerFolders::at(&root);
    folders.install(&fake_choice_bin, &fake_talk_bin).unwrap();

    // Installed binaries exist in separate bin directories with nothing else beside them.
    assert_eq!(
        folders.choice_client(),
        root.join("choice/bin/baseball-manager-choice")
    );
    assert_eq!(
        folders.talk_client(),
        root.join("talk/bin/baseball-manager-talk")
    );
    assert!(folders.choice_client().is_file());
    assert!(folders.talk_client().is_file());
    assert_eq!(
        fs::read_dir(root.join("choice/bin")).unwrap().count(),
        1,
        "choice/bin must hold only baseball-manager-choice"
    );
    assert_eq!(
        fs::read_dir(root.join("talk/bin")).unwrap().count(),
        1,
        "talk/bin must hold only baseball-manager-talk"
    );

    // Choice Codex folder embeds CODEX_WAIT + exact choice client path, and NEVER mentions talk!
    let choice_agents = fs::read_to_string(folders.choice_codex().join("AGENTS.md")).unwrap();
    let choice_rules =
        fs::read_to_string(folders.choice_codex().join(".codex/rules/player.rules")).unwrap();
    let choice_config =
        fs::read_to_string(folders.choice_codex().join(".codex/config.toml")).unwrap();
    assert!(choice_agents.contains(CODEX_WAIT));
    assert!(choice_agents.contains(&folders.choice_client().display().to_string()));
    assert!(choice_rules.contains(&folders.choice_client().display().to_string()));
    assert!(choice_config.contains("background_terminal_max_timeout = 7200000"));
    for forbidden in [
        "baseball-manager-talk",
        "talk.sock",
        "human-talk.sock",
        "baseball-table-talk",
    ] {
        assert!(
            !choice_agents.contains(forbidden) && !choice_rules.contains(forbidden),
            "choice folder must never mention {forbidden}"
        );
    }

    // Talk Codex folder embeds CODEX_WAIT + exact talk client path, and NEVER mentions choice!
    let talk_agents = fs::read_to_string(folders.talk_codex().join("AGENTS.md")).unwrap();
    let talk_rules =
        fs::read_to_string(folders.talk_codex().join(".codex/rules/player.rules")).unwrap();
    let talk_config = fs::read_to_string(folders.talk_codex().join(".codex/config.toml")).unwrap();
    assert!(talk_agents.contains(CODEX_WAIT));
    assert!(talk_agents.contains(&folders.talk_client().display().to_string()));
    assert!(talk_rules.contains(&folders.talk_client().display().to_string()));
    assert!(talk_config.contains("background_terminal_max_timeout = 7200000"));
    for forbidden in [
        "baseball-manager-choice",
        "choice.sock",
        "human-talk.sock",
        "baseball-table-talk",
    ] {
        assert!(
            !talk_agents.contains(forbidden) && !talk_rules.contains(forbidden),
            "talk folder must never mention {forbidden}"
        );
    }

    // Reinstalling over existing clean folders (even with notes/plan.md) succeeds idempotently.
    fs::create_dir_all(folders.choice_codex().join("notes")).unwrap();
    fs::write(folders.choice_codex().join("notes/plan.md"), "my plan\n").unwrap();
    folders.install(&fake_choice_bin, &fake_talk_bin).unwrap();

    // Foreign file outside notes/ is refused!
    fs::write(
        folders.choice_codex().join("AGENTS.override.md"),
        "override\n",
    )
    .unwrap();
    let err = folders
        .install(&fake_choice_bin, &fake_talk_bin)
        .unwrap_err();
    assert!(
        err.contains("AGENTS.override.md"),
        "expected foreign-file refusal naming AGENTS.override.md, got: {err}"
    );

    // Foreign file in `talk` on a fresh root MUST fail BEFORE writing `choice` (no partial install).
    for (subdir, filename) in [
        ("talk/codex", "AGENTS.override.md"),
        ("talk/claude-code", "extra.txt"),
    ] {
        let partial_root = dir.path().join(format!("partial-{filename}"));
        let foreign_dir = partial_root.join(subdir);
        fs::create_dir_all(&foreign_dir).unwrap();
        fs::write(foreign_dir.join(filename), "foreign\n").unwrap();
        let partial_folders = ManagerFolders::at(&partial_root);
        let err = partial_folders
            .install(&fake_choice_bin, &fake_talk_bin)
            .unwrap_err();
        assert!(
            err.contains(filename),
            "expected foreign-file refusal naming {filename}, got: {err}"
        );
        assert!(
            !partial_folders.choice_dir().exists(),
            "foreign file in {subdir} must not leave choice/ partially written"
        );
    }
}

#[test]
fn choice_host_released_notice_does_not_overwrite_choice_with_newer_applied_choice() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("released-not-overwritten.json");
    let (game, _sf_on_deck) = open_regulation_ny_to_act(&path);
    let mut table = DirectTable {
        game,
        settled: false,
    };
    let mut host: ChoiceHost<usize> = ChoiceHost::new(NY);
    let t0 = Instant::now();

    let joined = send_choice(
        &mut host,
        &mut table,
        json!({ "op": "join", "club": "new_york" }),
    );
    let player = joined["player"].as_str().unwrap().to_owned();
    let series = joined["series"].as_str().unwrap().to_owned();
    let rev0 = joined["revision"].as_u64().unwrap();
    let ny_opts_0 = ChoiceView::for_game(&table.game, NY).options;
    let c1_id = ny_opts_0[0].id.clone();
    let c1_label = ny_opts_0[0].label.clone();

    // 1. Hold choice C1 without waiting (wait: false).
    let held = send_choice(
        &mut host,
        &mut table,
        json!({
            "op": "choose",
            "player": &player,
            "series": &series,
            "revision": rev0,
            "id": &c1_id,
            "wait": false
        }),
    );
    assert_eq!(held["status"], "held");
    assert!(host.has_held_choice());

    // 2. Revision moves forward while unsettled, then table settles -> C1 is released unread.
    let ny_obs = table.game.observe(NY);
    table
        .game
        .submit(ny_obs.submission(ny_opts_0[0].action))
        .unwrap();
    table.settled = true;
    let settled_answers = host.settle(&mut table, t0 + Duration::from_secs(1));
    assert!(
        settled_answers.is_empty(),
        "no waiter is active when C1 is released, so C1 stays queued as an unread release"
    );

    // 3. Human plays so NY gets a fresh decision at rev2, then NY chooses a different C2 with wait: true.
    while table.game.observe(SF).decision.is_some() {
        let sf_action = ChoiceView::for_game(&table.game, SF).options[0].action;
        submit(&mut table.game, SF, sf_action);
    }
    let rev2 = table.game.revision();
    let ny_opts_2 = ChoiceView::for_game(&table.game, NY).options;
    let c2_opt = ny_opts_2
        .iter()
        .find(|opt| opt.id != c1_id)
        .unwrap_or(&ny_opts_2[0]);
    let c2_id = c2_opt.id.clone();
    assert_ne!(
        c2_id, c1_id,
        "need a distinct second choice ID for regression test"
    );

    let answers = host.receive(
        &mut table,
        77,
        &json!({
            "op": "choose",
            "player": &player,
            "series": &series,
            "revision": rev2,
            "id": &c2_id,
            "wait": true,
            "timeout_seconds": 10
        })
        .to_string(),
        t0 + Duration::from_secs(2),
    );
    assert_eq!(
        answers.len(),
        1,
        "unread release of C1 must wake the follow-up wait immediately: {answers:?}"
    );
    assert_eq!(answers[0].0, 77);
    let notice = &answers[0].1;
    assert_eq!(notice["status"], "released");
    assert_eq!(notice["label"], c1_label);
    assert_eq!(notice["choice"]["id"], c1_id);
    assert_eq!(notice["choice"]["label"], c1_label);
    assert_eq!(notice["choice"]["standing"], "released");
    assert_ne!(
        notice["choice"]["id"], c2_id,
        "released payload must not overwrite choice with newer applied choice {c2_id}"
    );
}

#[test]
fn talk_host_wait_reply_respects_mute_and_delivers_on_unmute() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("talk-mute-wait.json");
    let (game, _sf_on_deck) = open_regulation_sf_to_act(&save_path);
    let public = PublicSnapshot::from_game(&game);
    let store = CompanionStore::open(
        companion_path(&save_path),
        &public.public.series,
        ManagerBinding {
            club: NY,
            name: "Casey Stengel".into(),
            provider: "codex".into(),
        },
    )
    .unwrap();
    let mut talk: TalkHost<usize> = TalkHost::new(store);
    let t0 = Instant::now();

    let joined = send_talk(&mut talk, &public, json!({ "op": "join" }));
    let session = joined["session"].as_str().unwrap().to_owned();

    // Human sends ex1, mutes, and starts waiting for a reply.
    let (ex1, _) = talk.human_say(&public, "Quiet booth check.", t0).unwrap();
    let _ = talk.set_muted(&public, true, t0).unwrap();

    let held_waiter = talk.receive_human(
        &public,
        100,
        &json!({ "op": "wait_reply", "exchange_id": ex1, "timeout_seconds": 10 }).to_string(),
        t0,
    );
    assert!(held_waiter.is_empty());

    // Manager replies while muted -> reply is recorded as delivered_while_muted,
    // and MUST NOT wake wait_reply 100 while muted!
    let rep = talk.receive(
        &public,
        1,
        &json!({
            "op": "reply",
            "session": &session,
            "exchange_id": ex1,
            "text": "Whispered while muted."
        })
        .to_string(),
        t0 + Duration::from_secs(1),
    );
    assert_eq!(
        rep.len(),
        1,
        "reply while muted must answer only the manager, not leak to human wait_reply: {rep:?}"
    );
    assert_eq!(rep[0].0, 1);
    assert_eq!(rep[0].1["status"], "replied");
    assert_eq!(rep[0].1["delivered_while_muted"], true);

    // Polling while still muted keeps waiter 100 held.
    assert!(talk.poll(&public, t0 + Duration::from_secs(2)).is_empty());

    // A new wait_reply for the already-answered delivered_while_muted exchange also holds while muted.
    let held_second = talk.receive_human(
        &public,
        101,
        &json!({ "op": "wait_reply", "exchange_id": ex1, "timeout_seconds": 10 }).to_string(),
        t0 + Duration::from_secs(2),
    );
    assert!(
        held_second.is_empty(),
        "wait_reply while muted must hold even after reply was persisted with delivered_while_muted"
    );

    // A short-timeout wait_reply while muted elapses cleanly instead of leaking the muted reply.
    let held_short = talk.receive_human(
        &public,
        102,
        &json!({ "op": "wait_reply", "exchange_id": ex1, "timeout_seconds": 1 }).to_string(),
        t0 + Duration::from_secs(2),
    );
    assert!(held_short.is_empty());
    let timed_out = talk.poll(&public, t0 + Duration::from_secs(3));
    assert_eq!(timed_out.len(), 1);
    assert_eq!(timed_out[0].0, 102);
    assert_eq!(timed_out[0].1["status"], "elapsed");

    // Unmuting delivers the suppressed reply to BOTH held wait_reply callers (100 and 101)!
    let woken = talk
        .set_muted(&public, false, t0 + Duration::from_secs(4))
        .unwrap();
    assert_eq!(
        woken.len(),
        2,
        "unmuting must deliver held wait_reply waiters: {woken:?}"
    );
    for expected_id in [100usize, 101usize] {
        let (_, ans) = woken
            .iter()
            .find(|(id, _)| *id == expected_id)
            .expect("missing woken human wait_reply");
        assert_eq!(ans["status"], "replied");
        assert_eq!(ans["exchange_id"], ex1);
        assert_eq!(ans["reply"]["text"], "Whispered while muted.");
        assert_eq!(ans["reply"]["delivered_while_muted"], true);
    }

    // After unmuting, a fresh wait_reply delivers immediately.
    let immediate = talk.receive_human(
        &public,
        103,
        &json!({ "op": "wait_reply", "exchange_id": ex1 }).to_string(),
        t0 + Duration::from_secs(5),
    );
    assert_eq!(immediate.len(), 1);
    assert_eq!(immediate[0].1["status"], "replied");
    assert_eq!(immediate[0].1["reply"]["text"], "Whispered while muted.");
}

#[test]
fn three_client_binaries_end_to_end_exit_codes_waits_talk_and_reopen_reconnect() {
    let _exec_guard = exec_install_lock();
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::{UnixListener, UnixStream},
        path::Path,
        process::Command,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::Duration,
    };

    let choice_bin = env!("CARGO_BIN_EXE_baseball-manager-choice");
    let talk_bin = env!("CARGO_BIN_EXE_baseball-manager-talk");
    let table_talk_bin = env!("CARGO_BIN_EXE_baseball-table-talk");

    let dir = tempfile::tempdir().unwrap();
    let missing_sock = dir.path().join("nobody.sock");

    // 1. Exit code 4 (no table listening) and exit code 2 (bad usage) on all three binaries.
    for (bin, args) in [
        (
            choice_bin,
            vec!["--socket", missing_sock.to_str().unwrap(), "join", "ny"],
        ),
        (
            talk_bin,
            vec!["--socket", missing_sock.to_str().unwrap(), "join"],
        ),
        (
            table_talk_bin,
            vec!["--socket", missing_sock.to_str().unwrap(), "status"],
        ),
    ] {
        let out = Command::new(bin).args(&args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(4),
            "expected exit 4 for {bin} on missing socket, stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let bad = Command::new(bin).args(["not-a-command"]).output().unwrap();
        assert_eq!(
            bad.status.code(),
            Some(2),
            "expected exit 2 for {bin} without --socket"
        );
    }

    // Minimal threaded three-socket server wrapping real ChoiceHost + TalkHost + Game.
    #[derive(Clone, Copy)]
    enum Channel {
        Choice,
        Talk,
        HumanTalk,
    }
    enum ServerMsg {
        Request {
            channel: Channel,
            line: String,
            reply: mpsc::Sender<String>,
        },
        HumanPlaySfCard(u8),
        Stop,
    }

    struct MiniServer {
        tx: mpsc::Sender<ServerMsg>,
        stop: Arc<AtomicBool>,
        handles: Vec<thread::JoinHandle<()>>,
    }

    impl MiniServer {
        fn start(
            save_path: &Path,
            choice_sock: &Path,
            talk_sock: &Path,
            human_sock: &Path,
        ) -> Self {
            let game = Game::open_game_one(save_path, None).unwrap();
            let comp = companion_path(save_path);
            let series = game.observe(SF).series;
            let store = CompanionStore::open(
                &comp,
                &series,
                ManagerBinding {
                    club: NY,
                    name: "Casey Stengel".into(),
                    provider: "codex".into(),
                },
            )
            .unwrap();
            let (tx, rx) = mpsc::channel::<ServerMsg>();
            let stop = Arc::new(AtomicBool::new(false));
            let mut handles = Vec::new();

            for (sock, channel) in [
                (choice_sock, Channel::Choice),
                (talk_sock, Channel::Talk),
                (human_sock, Channel::HumanTalk),
            ] {
                let _ = fs::remove_file(sock);
                let listener = UnixListener::bind(sock).unwrap();
                listener.set_nonblocking(true).unwrap();
                let tx_c = tx.clone();
                let stop_c = Arc::clone(&stop);
                handles.push(thread::spawn(move || {
                    while !stop_c.load(Ordering::Relaxed) {
                        match listener.accept() {
                            Ok((stream, _)) => {
                                let tx_conn = tx_c.clone();
                                thread::spawn(move || {
                                    handle_conn(stream, channel, tx_conn);
                                });
                            }
                            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(5));
                            }
                            Err(_) => break,
                        }
                    }
                }));
            }

            let main_handle = thread::spawn(move || {
                let mut table = DirectTable {
                    game,
                    settled: true,
                };
                let mut choice_host: ChoiceHost<mpsc::Sender<String>> = ChoiceHost::new(NY);
                let mut talk_host: TalkHost<mpsc::Sender<String>> = TalkHost::new(store);
                let send_all = |answers: Vec<(mpsc::Sender<String>, Value)>| {
                    for (r, v) in answers {
                        let _ = r.send(v.to_string());
                    }
                };
                loop {
                    match rx.recv_timeout(Duration::from_millis(20)) {
                        Ok(ServerMsg::Request {
                            channel,
                            line,
                            reply,
                        }) => {
                            let now = Instant::now();
                            match channel {
                                Channel::Choice => {
                                    send_all(choice_host.receive(&mut table, reply, &line, now));
                                }
                                Channel::Talk => {
                                    let snap = PublicSnapshot::from_game(&table.game);
                                    send_all(talk_host.receive(&snap, reply, &line, now));
                                }
                                Channel::HumanTalk => {
                                    let snap = PublicSnapshot::from_game(&table.game);
                                    send_all(talk_host.receive_human(&snap, reply, &line, now));
                                }
                            }
                        }
                        Ok(ServerMsg::HumanPlaySfCard(serial)) => {
                            let card = held_card(&table.game, SF, serial);
                            submit(
                                &mut table.game,
                                SF,
                                baseball_highlights_unfolded::Action::PlayCard { card },
                            );
                            let now = Instant::now();
                            send_all(choice_host.poll(&table, now));
                        }
                        Ok(ServerMsg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            send_all(choice_host.close("Server stopped."));
                            send_all(talk_host.close("Server stopped."));
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            let now = Instant::now();
                            send_all(choice_host.settle(&mut table, now));
                            send_all(choice_host.poll(&table, now));
                            let snap = PublicSnapshot::from_game(&table.game);
                            send_all(talk_host.poll(&snap, now));
                        }
                    }
                }
            });
            handles.push(main_handle);
            Self { tx, stop, handles }
        }

        fn shutdown(self) {
            self.stop.store(true, Ordering::Relaxed);
            let _ = self.tx.send(ServerMsg::Stop);
            for h in self.handles {
                let _ = h.join();
            }
        }
    }

    fn handle_conn(stream: UnixStream, channel: Channel, tx: mpsc::Sender<ServerMsg>) {
        stream.set_nonblocking(false).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            let trimmed = line.trim().to_owned();
            line.clear();
            if trimmed.is_empty() {
                continue;
            }
            let (rtx, rrx) = mpsc::channel();
            if tx
                .send(ServerMsg::Request {
                    channel,
                    line: trimmed,
                    reply: rtx,
                })
                .is_err()
            {
                break;
            }
            if let Ok(answer) = rrx.recv_timeout(Duration::from_secs(10)) {
                let _ = writeln!(writer, "{answer}");
                let _ = writer.flush();
            } else {
                break;
            }
        }
    }

    fn run_cli(bin: &str, args: &[&str], env_pair: Option<(&str, &str)>) -> (i32, Value) {
        let mut cmd = Command::new(bin);
        cmd.args(args);
        if let Some((k, v)) = env_pair {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        let code = out.status.code().unwrap_or(-1);
        let stdout = String::from_utf8(out.stdout).unwrap();
        let parsed: Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
            panic!(
                "{bin} {args:?} exit={code} non-JSON stdout={stdout:?} stderr={:?}: {e}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
        (code, parsed)
    }

    let save_path = dir.path().join("e2e-bins.json");
    let (_init_game, _on_deck) = open_regulation_ny_to_act(&save_path);
    let choice_sock = dir.path().join("choice.sock");
    let talk_sock = dir.path().join("talk.sock");
    let human_sock = dir.path().join("human-talk.sock");
    let cs = choice_sock.to_str().unwrap();
    let ts = talk_sock.to_str().unwrap();
    let hs = human_sock.to_str().unwrap();

    let server = MiniServer::start(&save_path, &choice_sock, &talk_sock, &human_sock);

    // 2. Choice binary: refuse human club (exit 1), join NY with CODEX_THREAD_ID (exit 0).
    let (code, refused_sf) = run_cli(choice_bin, &["--socket", cs, "join", "sf"], None);
    assert_eq!(code, 1);
    assert_eq!(refused_sf["status"], "refused");

    let (code, joined) = run_cli(
        choice_bin,
        &["--socket", cs, "join", "ny"],
        Some(("CODEX_THREAD_ID", "live-choice-thread")),
    );
    assert_eq!(code, 0);
    assert_eq!(joined["status"], "joined");
    let player = joined["player"].as_str().unwrap().to_owned();
    let series = joined["series"].as_str().unwrap().to_owned();
    let rev0 = joined["revision"].as_u64().unwrap();
    let rev0_s = rev0.to_string();

    // 3. Choice binary: choose --wait in background thread, then human plays SF card -> exit 0 with decision & choice.standing = applied!
    let cs_owned = cs.to_owned();
    let player_owned = player.clone();
    let series_owned = series.clone();
    let choose_wait_handle = thread::spawn(move || {
        run_cli(
            choice_bin,
            &[
                "--socket",
                &cs_owned,
                "choose",
                &player_owned,
                &series_owned,
                &rev0_s,
                "play-ST-052",
                "--wait",
                "--timeout",
                "8",
            ],
            None,
        )
    });

    thread::sleep(Duration::from_millis(120));
    server.tx.send(ServerMsg::HumanPlaySfCard(3)).unwrap();
    let (code, woken) = choose_wait_handle.join().unwrap();
    assert_eq!(code, 0, "choose --wait failed: {woken}");
    assert_eq!(woken["status"], "decision");
    assert_eq!(woken["choice"]["id"], "play-ST-052");
    assert_eq!(woken["choice"]["standing"], "applied");
    assert_eq!(woken["revision"], rev0 + 2);

    // 4. Talk + Table-Talk binaries: status -> join -> say -> wait -> reply --wait -> wait-reply -> elapsed (exit 3) -> mute/unmute!
    let (code, st0) = run_cli(table_talk_bin, &["--socket", hs, "status"], None);
    assert_eq!(code, 0);
    assert_eq!(st0["talk_connected"], false);

    let (code, t_joined) = run_cli(
        talk_bin,
        &["--socket", ts, "join"],
        Some(("CODEX_THREAD_ID", "live-talk-thread")),
    );
    assert_eq!(code, 0);
    let talk_session = t_joined["session"].as_str().unwrap().to_owned();

    let (code, sent1) = run_cli(
        table_talk_bin,
        &["--socket", hs, "say", "--", "How about that first inning?"],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(sent1["status"], "sent");
    let ex1 = sent1["exchange_id"].as_u64().unwrap();
    let ex1_s = ex1.to_string();

    let (code, woke_talk) = run_cli(
        talk_bin,
        &["--socket", ts, "wait", &talk_session, "--timeout", "5"],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(woke_talk["status"], "exchange");
    assert_eq!(woke_talk["exchange"]["exchange_id"], ex1);

    // Agent replies with --wait --timeout 1 -> records reply AND holds wait until 1s elapses (exit 3)!
    let ts_owned = ts.to_owned();
    let sess_owned = talk_session.clone();
    let ex1_owned = ex1_s.clone();
    let reply_wait_handle = thread::spawn(move || {
        run_cli(
            talk_bin,
            &[
                "--socket",
                &ts_owned,
                "reply",
                &sess_owned,
                "--exchange",
                &ex1_owned,
                "--wait",
                "--timeout",
                "1",
                "--",
                "Tight game so far, skip.",
            ],
            None,
        )
    });

    // Human waits for reply -> gets manager's reply immediately with exit 0!
    let (code, got_reply) = run_cli(
        table_talk_bin,
        &["--socket", hs, "wait-reply", &ex1_s, "--timeout", "5"],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(got_reply["status"], "replied");
    assert_eq!(got_reply["reply"]["text"], "Tight game so far, skip.");

    // Agent's reply --wait --timeout 1 elapses cleanly with exit 3 and confirms prior reply!
    let (code, elapsed_talk) = reply_wait_handle.join().unwrap();
    assert_eq!(
        code, 3,
        "expected exit 3 on elapsed reply --wait: {elapsed_talk}"
    );
    assert_eq!(elapsed_talk["status"], "elapsed");
    assert_eq!(elapsed_talk["replied"]["exchange_id"], ex1);

    // Prose containing --help / -h after `--` MUST be sent as message text, never hijacked by help!
    let (code, sent_help_prose) = run_cli(
        table_talk_bin,
        &["--socket", hs, "say", "--", "--help please"],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(sent_help_prose["status"], "sent");
    let ex_help = sent_help_prose["exchange_id"].as_u64().unwrap();
    let ex_help_s = ex_help.to_string();

    let (code, woke_help) = run_cli(
        talk_bin,
        &["--socket", ts, "wait", &talk_session, "--timeout", "5"],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(woke_help["exchange"]["text"], "--help please");

    let (code, replied_help_prose) = run_cli(
        talk_bin,
        &[
            "--socket",
            ts,
            "reply",
            &talk_session,
            "--exchange",
            &ex_help_s,
            "--",
            "-h test",
        ],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(replied_help_prose["status"], "replied");

    let (code, got_help_reply) = run_cli(
        table_talk_bin,
        &["--socket", hs, "wait-reply", &ex_help_s, "--timeout", "5"],
        None,
    );
    assert_eq!(code, 0);
    assert_eq!(got_help_reply["reply"]["text"], "-h test");

    // Explicit help flags before `--` still print help text and exit 0.
    for (bin, args) in [
        (table_talk_bin, vec!["--socket", hs, "say", "--help"]),
        (talk_bin, vec!["--socket", ts, "reply", "--help"]),
    ] {
        let out = Command::new(bin).args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("Exit status:"),
            "expected help text for {bin} {args:?}"
        );
    }

    // Manager-initiated remark via CLI: `--help`, `--id`, prose with `-h` after `--`, and duplicate `--id` refusal.
    let help_remark = Command::new(talk_bin)
        .args(["--socket", ts, "remark", "--help"])
        .output()
        .unwrap();
    assert_eq!(help_remark.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&help_remark.stdout).contains("remark <SESSION>"),
        "expected remark usage in --help output"
    );

    let (code, remarked) = run_cli(
        talk_bin,
        &[
            "--socket",
            ts,
            "remark",
            &talk_session,
            "--id",
            "opening-cli",
            "--",
            "-h welcome to the ballpark",
        ],
        None,
    );
    assert_eq!(code, 0, "{remarked}");
    assert_eq!(remarked["status"], "remarked");
    assert_eq!(remarked["remark_id"], "opening-cli");

    let (code, dup_remark) = run_cli(
        talk_bin,
        &[
            "--socket",
            ts,
            "remark",
            &talk_session,
            "--id",
            "opening-cli",
            "Repeat",
        ],
        None,
    );
    assert_eq!(code, 1);
    assert_eq!(dup_remark["reason"], "duplicate_remark");

    // Mute + unmute + transcript check.
    let (code, muted) = run_cli(table_talk_bin, &["--socket", hs, "mute"], None);
    assert_eq!(code, 0);
    assert_eq!(muted["muted"], true);
    let (code, unmuted) = run_cli(table_talk_bin, &["--socket", hs, "unmute"], None);
    assert_eq!(code, 0);
    assert_eq!(unmuted["muted"], false);
    let (code, tr) = run_cli(table_talk_bin, &["--socket", hs, "transcript"], None);
    assert_eq!(code, 0);
    assert_eq!(tr["transcript"].as_array().unwrap().len(), 5);

    // 5. Shutdown server (table closes) and reopen from save -> clean reconnect with --player + CODEX_THREAD_ID!
    server.shutdown();
    let server2 = MiniServer::start(&save_path, &choice_sock, &talk_sock, &human_sock);

    let (code, rejoined) = run_cli(
        choice_bin,
        &["--socket", cs, "join", "ny", "--player", &player],
        Some(("CODEX_THREAD_ID", "live-choice-thread")),
    );
    assert_eq!(code, 0);
    assert_eq!(rejoined["status"], "joined");
    assert_eq!(rejoined["revision"], rev0 + 2);

    let (code, tr2) = run_cli(table_talk_bin, &["--socket", hs, "transcript"], None);
    assert_eq!(code, 0);
    assert_eq!(tr2["transcript"].as_array().unwrap().len(), 5);

    let (code, t_rejoined) = run_cli(talk_bin, &["--socket", ts, "join"], None);
    assert_eq!(code, 0);
    let t_sess2 = t_rejoined["session"].as_str().unwrap().to_owned();
    let (code, left_talk) = run_cli(talk_bin, &["--socket", ts, "leave", &t_sess2], None);
    assert_eq!(code, 0);
    assert_eq!(left_talk["status"], "left");

    server2.shutdown();
}

#[test]
fn talk_host_remark_dedup_mute_wait_and_host_connected_status() {
    let dir = tempfile::tempdir().unwrap();
    let save_path = dir.path().join("remark-series.json");
    let (game, _sf_on_deck) = open_regulation_sf_to_act(&save_path);
    let series_bytes_before = fs::read(&save_path).unwrap();
    let rev0 = game.revision();
    let mut table = DirectTable {
        game,
        settled: true,
    };

    let mut choice_host: ChoiceHost<usize> = ChoiceHost::new(NY);
    assert!(
        !choice_host.choice_connected(),
        "choice_connected must be false before opponent joins"
    );
    let now = Instant::now();
    let joined_choice = choice_host.receive(
        &mut table,
        1,
        &json!({ "op": "join", "club": "new_york" }).to_string(),
        now,
    );
    assert_eq!(joined_choice[0].1["status"], "joined");
    let ny_player = joined_choice[0].1["player"].as_str().unwrap().to_owned();
    assert!(
        choice_host.choice_connected(),
        "choice_connected must be true once opponent holds the seat"
    );
    let left_choice = choice_host.receive(
        &mut table,
        2,
        &json!({ "op": "leave", "player": ny_player }).to_string(),
        now,
    );
    assert_eq!(left_choice[0].1["status"], "left");
    assert!(
        !choice_host.choice_connected(),
        "choice_connected must be false after opponent leaves"
    );

    let comp = companion_path(&save_path);
    let series = table.game.observe(SF).series;
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };
    let store = CompanionStore::open(&comp, &series, binding.clone()).unwrap();
    let mut talk_host: TalkHost<usize> = TalkHost::new(store);
    assert!(
        !talk_host.talk_connected(),
        "talk_connected must be false before talk client joins"
    );

    let public = PublicSnapshot::from_game(&table.game);
    let joined = send_talk(&mut talk_host, &public, json!({ "op": "join" }));
    assert_eq!(joined["status"], "joined");
    let session = joined["session"].as_str().unwrap().to_owned();
    assert!(
        talk_host.talk_connected(),
        "talk_connected must be true while session is active"
    );

    // 1. Opening remark without a human exchange_id succeeds, allocates fresh IDs, leaves pending empty.
    let remark1 = send_talk(
        &mut talk_host,
        &public,
        json!({
            "op": "remark",
            "session": &session,
            "remark_id": "opening-g1",
            "text": "Good evening from the NY dugout, let us play ball."
        }),
    );
    assert_eq!(remark1["status"], "remarked", "{remark1}");
    assert_eq!(remark1["message_id"], 1);
    assert_eq!(remark1["exchange_id"], 1);
    assert_eq!(remark1["remark_id"], "opening-g1");
    assert_eq!(remark1["delivered_while_muted"], false);
    assert!(talk_host.record().pending_exchanges.is_empty());
    assert_eq!(talk_host.record().transcript.len(), 1);
    assert_eq!(talk_host.record().transcript[0].speaker, Speaker::Manager);
    assert_eq!(talk_host.record().transcript[0].baseball_revision, rev0);
    assert_eq!(
        fs::read(&save_path).unwrap(),
        series_bytes_before,
        "remark must never touch series.json"
    );

    // 2. Duplicate remark_id refused cleanly; empty remark_id refused as invalid_request.
    let dup = send_talk(
        &mut talk_host,
        &public,
        json!({
            "op": "remark",
            "session": &session,
            "remark_id": "opening-g1",
            "text": "Duplicate opening remark."
        }),
    );
    assert_eq!(dup["status"], "refused");
    assert_eq!(dup["reason"], "duplicate_remark");
    assert_eq!(talk_host.record().transcript.len(), 1);

    let empty_id = send_talk(
        &mut talk_host,
        &public,
        json!({
            "op": "remark",
            "session": &session,
            "remark_id": "   ",
            "text": "Bad id."
        }),
    );
    assert_eq!(empty_id["status"], "refused");
    assert_eq!(empty_id["reason"], "invalid_request");

    // 3. Remark while muted sets delivered_while_muted, hidden until unmuted.
    let _ = talk_host.set_muted(&public, true, now).unwrap();
    let muted_remark = send_talk(
        &mut talk_host,
        &public,
        json!({
            "op": "remark",
            "session": &session,
            "remark_id": "turn1-note",
            "text": "Quiet note while muted."
        }),
    );
    assert_eq!(muted_remark["status"], "remarked");
    assert_eq!(muted_remark["delivered_while_muted"], true);
    assert_eq!(talk_host.visible_transcript().len(), 1);
    let _ = talk_host.set_muted(&public, false, now).unwrap();
    assert_eq!(talk_host.visible_transcript().len(), 2);

    // 4. Remark with wait: true holds until human speaks, then wakes with remarked meta.
    let held = talk_host.receive(
        &public,
        99,
        &json!({
            "op": "remark",
            "session": &session,
            "remark_id": "wait-remark",
            "text": "Ready when you are, skip.",
            "wait": true,
            "timeout_seconds": 30
        })
        .to_string(),
        now,
    );
    assert!(
        held.is_empty(),
        "remark with wait:true should hold when no unread exchange exists"
    );
    let (human_ex, woken) = talk_host
        .human_say(&public, "Appreciate the welcome!", now)
        .unwrap();
    assert_eq!(woken.len(), 1);
    assert_eq!(woken[0].0, 99);
    assert_eq!(woken[0].1["status"], "exchange");
    assert_eq!(woken[0].1["exchange"]["exchange_id"], human_ex);
    assert_eq!(woken[0].1["remarked"]["message_id"], 3);
    assert_eq!(woken[0].1["remarked"]["delivered_while_muted"], false);

    // 5. Reopen companion store preserves seen_remarks so duplicate remark_id stays refused.
    let store2 = CompanionStore::open(&comp, &series, binding).unwrap();
    let mut talk_host2: TalkHost<usize> = TalkHost::new(store2);
    let joined2 = send_talk(&mut talk_host2, &public, json!({ "op": "join" }));
    let session2 = joined2["session"].as_str().unwrap().to_owned();
    let dup_after_reopen = send_talk(
        &mut talk_host2,
        &public,
        json!({
            "op": "remark",
            "session": &session2,
            "remark_id": "opening-g1",
            "text": "Should still be refused after reopen."
        }),
    );
    assert_eq!(dup_after_reopen["status"], "refused");
    assert_eq!(dup_after_reopen["reason"], "duplicate_remark");

    let left_talk = send_talk(
        &mut talk_host2,
        &public,
        json!({ "op": "leave", "session": &session2 }),
    );
    assert_eq!(left_talk["status"], "left");
    assert!(!talk_host2.talk_connected());
}

#[test]
fn companion_store_refuses_conflicting_provider_and_inspects_read_only() {
    for (stored_provider, wrong_provider) in [("claude-code", "codex"), ("codex", "claude-code")] {
        let dir = tempfile::tempdir().unwrap();
        let save_path = dir.path().join(format!("{stored_provider}.json"));
        let (game, _sf_on_deck) = open_regulation_sf_to_act(&save_path);
        let series = game.observe(SF).series;
        let comp = companion_path(&save_path);
        let comp_prev = unfolded_record_replacement::previous_path(&comp);

        assert_eq!(CompanionStore::inspect(&comp).unwrap(), None);
        assert_eq!(CompanionStore::inspect_recoverable(&comp).unwrap(), None);

        let stored_binding = ManagerBinding {
            club: NY,
            name: "Billy Martin".into(),
            provider: stored_provider.into(),
        };
        let store = CompanionStore::open(&comp, &series, stored_binding.clone()).unwrap();
        let mut talk: TalkHost<usize> = TalkHost::new(store);
        let public = PublicSnapshot::from_game(&game);
        let _ = talk
            .human_say(&public, "Opening pitch!", Instant::now())
            .unwrap();
        drop(talk);

        let comp_bytes = fs::read(&comp).unwrap();
        let comp_prev_bytes = fs::read(&comp_prev).unwrap();

        // Read-only inspect returns stored record without altering files.
        let inspected = CompanionStore::inspect(&comp).unwrap().unwrap();
        assert_eq!(inspected.manager, stored_binding);
        assert_eq!(fs::read(&comp).unwrap(), comp_bytes);
        assert_eq!(fs::read(&comp_prev).unwrap(), comp_prev_bytes);

        // Opening with the wrong provider is refused and leaves files byte-for-byte intact.
        let wrong_binding = ManagerBinding {
            club: NY,
            name: "Casey Stengel".into(),
            provider: wrong_provider.into(),
        };
        let err = CompanionStore::open(&comp, &series, wrong_binding)
            .err()
            .expect("mismatched provider must be refused");
        assert!(
            err.contains(stored_provider) && err.contains(wrong_provider),
            "expected error naming both providers, got: {err}"
        );
        assert_eq!(fs::read(&comp).unwrap(), comp_bytes);
        assert_eq!(fs::read(&comp_prev).unwrap(), comp_prev_bytes);

        // inspect_recoverable falls back to .previous when active companion is corrupt.
        fs::write(&comp, b"corrupt").unwrap();
        let recovered_inspect = CompanionStore::inspect_recoverable(&comp).unwrap().unwrap();
        assert_eq!(recovered_inspect.manager, stored_binding);
        assert_eq!(fs::read(&comp_prev).unwrap(), comp_prev_bytes);
    }
}

#[test]
fn manager_folders_install_configures_claude_code_roles_instructions_and_custom_save_denies() {
    use baseball_highlights_unfolded::manager::ManagerFolders;
    use unfolded_agent_players::folder::CODEX_WAIT;

    let _exec_guard = exec_install_lock();
    let dir = tempfile::tempdir().unwrap();
    let fake_choice_bin = dir.path().join("built-choice");
    let fake_talk_bin = dir.path().join("built-talk");
    fs::write(&fake_choice_bin, b"#!/bin/sh\necho choice\n").unwrap();
    fs::write(&fake_talk_bin, b"#!/bin/sh\necho talk\n").unwrap();

    let root = dir.path().join("manager-root");
    let folders = ManagerFolders::at(&root);
    folders.install(&fake_choice_bin, &fake_talk_bin).unwrap();

    let custom_dir = dir.path().join("custom saves dir");
    fs::create_dir_all(&custom_dir).unwrap();
    let custom_save = custom_dir.join("game 1.json");
    folders.scope_save_path(&custom_save).unwrap();

    // Choice Claude Code folder: instructions + permissions + isolation.
    let choice_claude_md =
        fs::read_to_string(folders.choice_claude_code().join("CLAUDE.md")).unwrap();
    let choice_settings: Value = serde_json::from_slice(
        &fs::read(folders.choice_claude_code().join(".claude/settings.json")).unwrap(),
    )
    .unwrap();
    assert!(choice_claude_md.len() <= 32 * 1024);
    assert!(choice_claude_md.contains(CODEX_WAIT));
    assert!(choice_claude_md.contains("How Claude Code waits"));
    assert!(choice_claude_md.contains("run_in_background"));
    assert!(choice_claude_md.contains(&folders.choice_client().display().to_string()));
    for forbidden in [
        "baseball-manager-talk",
        "talk.sock",
        "human-talk.sock",
        "baseball-table-talk",
    ] {
        assert!(
            !choice_claude_md.contains(forbidden),
            "choice CLAUDE.md must never mention {forbidden}"
        );
    }
    assert_eq!(
        choice_settings["permissions"]["allow"],
        json!([format!("Bash({}:*)", folders.choice_client().display())])
    );
    let choice_deny: Vec<&str> = choice_settings["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(choice_deny.contains(&format!("Read(/{}/**)", folders.talk_dir().display()).as_str()));
    assert!(choice_deny.contains(&format!("Read(/{}/**)", custom_dir.display()).as_str()));

    // Talk Claude Code folder: instructions + permissions + isolation.
    let talk_claude_md = fs::read_to_string(folders.talk_claude_code().join("CLAUDE.md")).unwrap();
    let talk_settings: Value = serde_json::from_slice(
        &fs::read(folders.talk_claude_code().join(".claude/settings.json")).unwrap(),
    )
    .unwrap();
    assert!(talk_claude_md.len() <= 32 * 1024);
    assert!(talk_claude_md.contains(CODEX_WAIT));
    assert!(talk_claude_md.contains("How Claude Code waits"));
    assert!(talk_claude_md.contains("run_in_background"));
    assert!(talk_claude_md.contains(&folders.talk_client().display().to_string()));
    for forbidden in [
        "baseball-manager-choice",
        "choice.sock",
        "human-talk.sock",
        "baseball-table-talk",
    ] {
        assert!(
            !talk_claude_md.contains(forbidden),
            "talk CLAUDE.md must never mention {forbidden}"
        );
    }
    assert_eq!(
        talk_settings["permissions"]["allow"],
        json!([format!("Bash({}:*)", folders.talk_client().display())])
    );
    let talk_deny: Vec<&str> = talk_settings["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(talk_deny.contains(&format!("Read(/{}/**)", folders.choice_dir().display()).as_str()));
    assert!(talk_deny.contains(&format!("Read(/{}/**)", custom_dir.display()).as_str()));
}
