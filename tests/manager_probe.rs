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
use std::{fs, time::Instant};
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
