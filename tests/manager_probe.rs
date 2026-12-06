mod support {
    pub mod seed_61_regulation;
}

use baseball_highlights_unfolded::{
    Game, Refusal, Submission,
    manager::{
        ChoiceHost, ChoiceView, CompanionStore, ManagerBinding, PublicSnapshot, Speaker, Table,
        TalkHost, companion_path,
    },
};
use serde_json::{Value, json};
use std::{fs, time::Instant};
use support::seed_61_regulation::{
    NY, SF, held_card, open_extra_inning_sf_sealed, open_regulation_ny_to_act,
    open_regulation_sf_to_act, submit,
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

    // Extra-inning sealed commitment privacy: SF sealed card is absent from NY ChoiceView and PublicSnapshot.
    let extra_path = dir.path().join("seed-61-extra.json");
    let (extra_game, _sf_sealed, events_before_seal) = open_extra_inning_sf_sealed(&extra_path);
    let ny_extra_choice = serde_json::to_value(ChoiceView::for_game(&extra_game, NY)).unwrap();
    let extra_public = serde_json::to_value(PublicSnapshot::from_game(&extra_game)).unwrap();
    assert_eq!(
        ny_extra_choice["extra_commitments"],
        serde_json::json!([true, false])
    );
    assert!(ny_extra_choice["field"]["extra_pair"].is_null());
    assert_eq!(ny_extra_choice["rosters"][0].get("hand"), None);
    assert_eq!(ny_extra_choice["rosters"][0].get("on_deck"), None);
    assert_eq!(
        ny_extra_choice["events"].as_array().unwrap().len(),
        events_before_seal,
        "sealing SF extra card must not add a revealing event to NY ChoiceView"
    );
    assert_eq!(
        extra_public["extra_commitments"],
        serde_json::json!([true, false])
    );
    assert!(extra_public["field"]["extra_pair"].is_null());
    assert!(extra_public["rosters"][0].get("hand").is_none());
    assert!(extra_public["rosters"][1].get("hand").is_none());
    assert_eq!(
        extra_public["events"].as_array().unwrap().len(),
        events_before_seal,
        "sealing SF extra card must not add a revealing event to PublicSnapshot"
    );
    assert!(
        !extra_public["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "extra_pair_revealed"),
        "extra_pair_revealed must not appear before both clubs seal"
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
        let rev = joined["revision"].as_u64().unwrap();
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
            json!({ "op": "choose", "player": "no-such-session", "revision": rev, "id": opponent_play_id }),
        );
        assert_eq!(unseated_choose["status"], "refused");

        // Stale revision is refused without mutating the game.
        let stale = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "revision": rev - 1, "id": opponent_play_id }),
        );
        assert_eq!(stale["status"], "refused");
        assert_eq!(table.game.revision(), rev);

        // Illegal option ID is refused without mutating the game.
        let illegal = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "revision": rev, "id": "play-FA-104" }),
        );
        assert_eq!(illegal["status"], "refused");
        assert_eq!(table.game.revision(), rev);

        // Legal opponent choice commits via Game::submit and advances revision & turn.
        let chosen = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "revision": rev, "id": opponent_play_id }),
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
            json!({ "op": "choose", "player": &player, "revision": rev, "id": opponent_play_id }),
        );
        assert_eq!(repeated["status"], "refused");

        // Wrong-seat action at the new revision (now human's turn) is refused.
        let wrong_seat = send_choice(
            &mut host,
            &mut table,
            json!({ "op": "choose", "player": &player, "revision": rev + 1, "id": opponent_play_id }),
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
