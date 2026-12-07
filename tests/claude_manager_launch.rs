//! End-to-end integration tests for launching, playing, conversing, interrupting,
//! and reopening a Claude Code-managed match through the real client binaries (#284).

mod support {
    pub mod manager_server;
    pub mod seed_61_regulation;
}

use baseball_highlights_unfolded::{
    Action, Game, Seat,
    manager::{CompanionStore, ManagerBinding, ManagerFolders, companion_path},
};
use serde_json::Value;
use std::{fs, path::Path};
use support::{
    manager_server::{
        ManagerServer, exec_install_lock, run_json_cli, seat_cli_flag, spawn_talk_wait,
    },
    seed_61_regulation::{NY, SF, held_card, open_regulation_ny_to_act, open_regulation_sf_to_act},
};

fn seat_index(seat: Seat) -> usize {
    match seat {
        Seat::SanFrancisco => 0,
        Seat::NewYork => 1,
    }
}

#[test]
fn claude_code_match_spaced_paths_clients_authority_reopen_and_idempotent_retry() {
    let built_choice = Path::new(env!("CARGO_BIN_EXE_baseball-manager-choice"));
    let built_talk = Path::new(env!("CARGO_BIN_EXE_baseball-manager-talk"));
    let table_talk_bin = Path::new(env!("CARGO_BIN_EXE_baseball-table-talk"));

    for (human, opponent, opponent_play_id, human_reply_serial) in
        [(SF, NY, "play-ST-052", 3u8), (NY, SF, "play-ST-005", 52u8)]
    {
        let dir = tempfile::tempdir().unwrap();
        let save_dir = dir.path().join("my saves");
        let sock_dir = dir.path().join("my socks");
        let mgr_dir = dir.path().join("mgr");
        fs::create_dir_all(&save_dir).unwrap();
        let save_path = save_dir.join("game 1.json");

        let (initial_game, sf_on_deck) = if opponent == NY {
            open_regulation_ny_to_act(&save_path)
        } else {
            open_regulation_sf_to_act(&save_path)
        };
        let initial_obs_human = initial_game.observe(human);
        let human_hand_ids: Vec<String> = initial_obs_human.rosters[seat_index(human)]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .map(|c| c.identity.to_string())
            .collect();
        let sf_on_deck_id = sf_on_deck.identity.to_string();
        let expected_series = initial_obs_human.series.clone();
        drop(initial_game);

        // Install real client binaries into isolated role folders and scope the spaced custom save.
        let _exec_guard = exec_install_lock();
        let folders = ManagerFolders::at(&mgr_dir);
        folders.install(built_choice, built_talk).unwrap();
        folders.scope_save_path(&save_path).unwrap();

        // Confirm both Claude Code role folders deny reading the spaced custom save dir AND sibling role.
        for (role_dir, sibling_dir) in [
            (folders.choice_claude_code(), folders.talk_dir()),
            (folders.talk_claude_code(), folders.choice_dir()),
        ] {
            let settings: Value =
                serde_json::from_slice(&fs::read(role_dir.join(".claude/settings.json")).unwrap())
                    .unwrap();
            let deny: Vec<&str> = settings["permissions"]["deny"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            assert!(
                deny.contains(&format!("Read(/{}/**)", save_dir.display()).as_str()),
                "expected spaced custom save deny in {}: {deny:#?}",
                role_dir.display()
            );
            assert!(
                deny.contains(&format!("Read(/{}/**)", sibling_dir.display()).as_str()),
                "expected sibling role deny in {}: {deny:#?}",
                role_dir.display()
            );
        }

        let binding = ManagerBinding {
            club: opponent,
            name: "Billy Martin".into(),
            provider: "claude-code".into(),
        };
        let server = ManagerServer::start(&save_path, human, binding.clone(), &sock_dir).unwrap();
        let cs = server.choice_socket().to_str().unwrap().to_owned();
        let ts = server.talk_socket().to_str().unwrap().to_owned();
        let hs = server.human_talk_socket().to_str().unwrap().to_owned();
        let installed_choice = folders.choice_client();
        let installed_talk = folders.talk_client();

        // 1. Choice role joins with CLAUDE_CODE_SESSION_ID; sees own club only, never human hand.
        let (code, joined_choice) = run_json_cli(
            &installed_choice,
            &["--socket", &cs, "join", seat_cli_flag(opponent)],
            Some(("CLAUDE_CODE_SESSION_ID", "claude-choice-1")),
        );
        assert_eq!(code, 0, "choice join failed: {joined_choice}");
        assert_eq!(joined_choice["status"], "joined");
        let player = joined_choice["player"].as_str().unwrap().to_owned();
        let series = joined_choice["series"].as_str().unwrap().to_owned();
        let rev0 = joined_choice["revision"].as_u64().unwrap();
        assert_eq!(series, expected_series);
        assert!(
            joined_choice["view"]["rosters"][seat_index(opponent)]["hand"].is_array(),
            "opponent choice view must include its own private hand"
        );
        assert!(
            joined_choice["view"]["rosters"][seat_index(human)]
                .get("hand")
                .is_none(),
            "opponent choice view must hide human private hand"
        );
        let choice_text = joined_choice.to_string();
        for hidden in &human_hand_ids {
            assert!(
                !choice_text.contains(hidden),
                "human private hand card {hidden} leaked into choice view"
            );
        }

        // Choice commits one legal play in the foreground (no --wait, matching Claude Code guide).
        let rev0_s = rev0.to_string();
        let (code, chosen) = run_json_cli(
            &installed_choice,
            &[
                "--socket",
                &cs,
                "choose",
                &player,
                &series,
                &rev0_s,
                opponent_play_id,
            ],
            None,
        );
        assert_eq!(code, 0, "opponent choose failed: {chosen}");
        assert_eq!(chosen["status"], "chosen");
        assert_eq!(chosen["revision"], rev0 + 1);

        // Retrying the exact same committed move is refused and applies only once.
        let (code, dup_choice) = run_json_cli(
            &installed_choice,
            &[
                "--socket",
                &cs,
                "choose",
                &player,
                &series,
                &rev0_s,
                opponent_play_id,
            ],
            None,
        );
        assert_eq!(code, 1, "retrying committed move must be refused");
        assert_eq!(dup_choice["status"], "refused");
        assert_eq!(
            Game::open_game_one(&save_path, None).unwrap().revision(),
            rev0 + 1
        );

        // 2. Public Talk role joins with CLAUDE_CODE_SESSION_ID; sees public state only, zero authority.
        let (code, joined_talk) = run_json_cli(
            &installed_talk,
            &["--socket", &ts, "join"],
            Some(("CLAUDE_CODE_SESSION_ID", "claude-talk-1")),
        );
        assert_eq!(code, 0, "talk join failed: {joined_talk}");
        assert_eq!(joined_talk["status"], "joined");
        assert_eq!(joined_talk["view"]["manager"]["provider"], "claude-code");
        assert_eq!(joined_talk["view"]["manager"]["name"], "Billy Martin");
        assert!(
            joined_talk["view"]["game"]["rosters"][0]
                .get("hand")
                .is_none()
        );
        assert!(
            joined_talk["view"]["game"]["rosters"][1]
                .get("hand")
                .is_none()
        );
        assert!(joined_talk["view"]["game"].get("options").is_none());
        assert!(
            !joined_talk.to_string().contains(&sf_on_deck_id),
            "SF private On Deck leaked into Public Talk view"
        );
        let talk_session = joined_talk["session"].as_str().unwrap().to_owned();

        // Background wait wakes when human sends a message via baseball-table-talk.
        let wait_thread = spawn_talk_wait(&installed_talk, &ts, &talk_session, 8);
        let (code, sent1) = run_json_cli(
            table_talk_bin,
            &["--socket", &hs, "say", "--", "Bold opening call, skip!"],
            None,
        );
        assert_eq!(code, 0, "table-talk say failed: {sent1}");
        let ex1 = sent1["exchange_id"].as_u64().unwrap();
        let ex1_s = ex1.to_string();

        let (code, woke_talk) = wait_thread.join().unwrap();
        assert_eq!(code, 0, "talk wait did not wake: {woke_talk}");
        assert_eq!(woke_talk["status"], "exchange");
        assert_eq!(woke_talk["exchange"]["exchange_id"], ex1);

        // Talk replies once (foreground, no --wait, matching Claude Code guide).
        let (code, replied1) = run_json_cli(
            &installed_talk,
            &[
                "--socket",
                &ts,
                "reply",
                &talk_session,
                "--exchange",
                &ex1_s,
                "--",
                "Playing the percentages from pitch one.",
            ],
            None,
        );
        assert_eq!(code, 0, "talk reply failed: {replied1}");
        assert_eq!(replied1["status"], "replied");

        let (code, human_got) = run_json_cli(
            table_talk_bin,
            &["--socket", &hs, "wait-reply", &ex1_s, "--timeout", "5"],
            None,
        );
        assert_eq!(code, 0, "table-talk wait-reply failed: {human_got}");
        assert_eq!(
            human_got["reply"]["text"],
            "Playing the percentages from pitch one."
        );

        // Retrying the answered exchange is refused and never duplicates the reply.
        let (code, dup_reply) = run_json_cli(
            &installed_talk,
            &[
                "--socket",
                &ts,
                "reply",
                &talk_session,
                "--exchange",
                &ex1_s,
                "--",
                "Duplicate reply attempt.",
            ],
            None,
        );
        assert_eq!(code, 1, "duplicate exchange reply must be refused");
        assert_eq!(dup_reply["reason"], "duplicate_exchange");

        // 3. Advance to a pending opponent decision + pending human exchange, then interrupt!
        let snapshot_before_human_play = Game::open_game_one(&save_path, None).unwrap();
        let human_card = held_card(&snapshot_before_human_play, human, human_reply_serial);
        drop(snapshot_before_human_play);
        let rev_pending = server
            .commit_human(Action::PlayCard { card: human_card })
            .unwrap();
        assert_eq!(rev_pending, rev0 + 2);

        let (code, sent2) = run_json_cli(
            table_talk_bin,
            &[
                "--socket",
                &hs,
                "say",
                "--",
                "Still thinking after the break?",
            ],
            None,
        );
        assert_eq!(code, 0);
        let ex2 = sent2["exchange_id"].as_u64().unwrap();
        let ex2_s = ex2.to_string();

        // Snapshot roster and pending choice before shutdown.
        let game_before_interrupt = Game::open_game_one(&save_path, None).unwrap();
        let obs_opp_before = game_before_interrupt.observe(opponent);
        let expected_hand_before = obs_opp_before.rosters[seat_index(opponent)].hand.clone();
        assert!(obs_opp_before.decision.is_some());
        drop(game_before_interrupt);

        server.shutdown();

        // 4. Conflicting Codex reopen is refused without altering any file; Claude reopen restores everything.
        let save_bytes = fs::read(&save_path).unwrap();
        let comp_path = companion_path(&save_path);
        let comp_bytes = fs::read(&comp_path).unwrap();
        let wrong_provider_err = ManagerServer::start(
            &save_path,
            human,
            ManagerBinding {
                club: opponent,
                name: "Billy Martin".into(),
                provider: "codex".into(),
            },
            &sock_dir,
        )
        .err()
        .expect("conflicting codex reopen of claude-code save must fail");
        assert!(wrong_provider_err.contains("claude-code"));
        assert_eq!(fs::read(&save_path).unwrap(), save_bytes);
        assert_eq!(fs::read(&comp_path).unwrap(), comp_bytes);

        let server2 = ManagerServer::start(&save_path, human, binding.clone(), &sock_dir).unwrap();
        let cs2 = server2.choice_socket().to_str().unwrap().to_owned();
        let ts2 = server2.talk_socket().to_str().unwrap().to_owned();
        let hs2 = server2.human_talk_socket().to_str().unwrap().to_owned();

        // Confirm stored companion record preserved provider, manager, club, and transcript.
        let inspected = CompanionStore::inspect(&comp_path).unwrap().unwrap();
        assert_eq!(inspected.manager, binding);
        assert_eq!(inspected.transcript.len(), 3); // ex1 prompt + ex1 reply + ex2 prompt

        // Choice rejoins with saved --player and CLAUDE_CODE_SESSION_ID; sees exact pending decision & roster.
        let (code, rejoined_choice) = run_json_cli(
            &installed_choice,
            &[
                "--socket",
                &cs2,
                "join",
                seat_cli_flag(opponent),
                "--player",
                &player,
            ],
            Some(("CLAUDE_CODE_SESSION_ID", "claude-choice-1")),
        );
        assert_eq!(code, 0, "choice rejoin failed: {rejoined_choice}");
        assert_eq!(rejoined_choice["revision"], rev_pending);
        assert!(
            !rejoined_choice["view"]["options"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let reopened_game = Game::open_game_one(&save_path, None).unwrap();
        assert_eq!(
            reopened_game.observe(opponent).rosters[seat_index(opponent)].hand,
            expected_hand_before
        );
        drop(reopened_game);

        // Retrying the earlier committed move after reopen is still refused (applied only once).
        let (code, retry_old_move) = run_json_cli(
            &installed_choice,
            &[
                "--socket",
                &cs2,
                "choose",
                &player,
                &series,
                &rev0_s,
                opponent_play_id,
            ],
            None,
        );
        assert_eq!(code, 1);
        assert_eq!(retry_old_move["status"], "refused");

        // Talk rejoins; sees persisted transcript + pending exchange ex2; retrying ex1 is refused.
        let (code, rejoined_talk) = run_json_cli(
            &installed_talk,
            &["--socket", &ts2, "join"],
            Some(("CLAUDE_CODE_SESSION_ID", "claude-talk-1")),
        );
        assert_eq!(code, 0, "talk rejoin failed: {rejoined_talk}");
        assert_eq!(rejoined_talk["view"]["manager"]["provider"], "claude-code");
        assert_eq!(
            rejoined_talk["view"]["conversation"]["transcript"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            rejoined_talk["view"]["conversation"]["pending_exchanges"][0]["exchange_id"],
            ex2
        );
        let talk_session2 = rejoined_talk["session"].as_str().unwrap().to_owned();

        let (code, retry_ex1) = run_json_cli(
            &installed_talk,
            &[
                "--socket",
                &ts2,
                "reply",
                &talk_session2,
                "--exchange",
                &ex1_s,
                "--",
                "Should not duplicate ex1 after reopen.",
            ],
            None,
        );
        assert_eq!(code, 1);
        assert_eq!(retry_ex1["reason"], "duplicate_exchange");

        // Complete pending exchange ex2 cleanly after reopen.
        let (code, replied2) = run_json_cli(
            &installed_talk,
            &[
                "--socket",
                &ts2,
                "reply",
                &talk_session2,
                "--exchange",
                &ex2_s,
                "--",
                "Back in the dugout and ready to roll.",
            ],
            None,
        );
        assert_eq!(code, 0, "reply to pending ex2 failed: {replied2}");
        let (code, tr) = run_json_cli(table_talk_bin, &["--socket", &hs2, "transcript"], None);
        assert_eq!(code, 0);
        assert_eq!(tr["transcript"].as_array().unwrap().len(), 4);

        server2.shutdown();
    }
}

#[cfg(feature = "tabletop")]
#[test]
fn real_launcher_prints_verbatim_conflict_commands_and_refuses_invalid_recover_from_before_mutation()
 {
    use std::process::Command;

    let _exec_guard = exec_install_lock();
    let launcher_bin = Path::new(env!("CARGO_BIN_EXE_baseball-highlights-unfolded"));

    for (stored_provider, wrong_provider) in [("claude-code", "codex"), ("codex", "claude-code")] {
        let dir = tempfile::tempdir().unwrap();
        let save_dir = dir.path().join("my saves");
        let dest_dir = dir.path().join("my recovered");
        let sock_dir = dir.path().join("my socks");
        let missing_assets = dir.path().join("missing assets dir");
        fs::create_dir_all(&save_dir).unwrap();
        fs::create_dir_all(&dest_dir).unwrap();

        let save_path = save_dir.join("game 1.json");
        let mut game = Game::open_game_one(&save_path, Some(61)).unwrap();
        let series = game.observe(SF).series;
        let sf_obs = game.observe(SF);
        game.submit(sf_obs.submission(Action::KeepSix)).unwrap();
        drop(game);

        let comp_path = companion_path(&save_path);
        let binding = ManagerBinding {
            club: NY,
            name: "Billy Martin".into(),
            provider: stored_provider.into(),
        };
        let _store = CompanionStore::open(&comp_path, &series, binding).unwrap();

        let snap_save = fs::read(&save_path).unwrap();
        let snap_comp = fs::read(&comp_path).unwrap();

        // 1. Conflicting direct reopen -> prints verbatim Reopen command with resolved exe path.
        let out = Command::new(launcher_bin)
            .args([
                "--assets",
                missing_assets.to_str().unwrap(),
                "--save",
                save_path.to_str().unwrap(),
                "--seat",
                "sf",
                "--opponent",
                wrong_provider,
                "--socket-dir",
                sock_dir.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(stderr.contains("Reopen with:"), "stderr:\n{stderr}");
        assert_eq!(fs::read(&save_path).unwrap(), snap_save);
        assert_eq!(fs::read(&comp_path).unwrap(), snap_comp);

        let reopen_cmd = stderr
            .lines()
            .skip_while(|line| line.trim() != "Reopen with:")
            .nth(1)
            .map(str::trim)
            .unwrap_or_else(|| panic!("missing Reopen with command in:\n{stderr}"));
        assert!(
            !reopen_cmd.starts_with("baseball-highlights-unfolded "),
            "printed command must use resolved launcher path, not bare binary name: {reopen_cmd}"
        );

        // Execute the EXACT verbatim printed Reopen command from /tmp with minimal PATH!
        let sh_reopen = Command::new("/bin/sh")
            .args(["-c", reopen_cmd])
            .current_dir("/tmp")
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        let sh_stderr = String::from_utf8(sh_reopen.stderr).unwrap();
        assert_ne!(
            sh_reopen.status.code(),
            Some(127),
            "verbatim Reopen command must find executable without PATH: {reopen_cmd}\nstderr:\n{sh_stderr}"
        );
        assert!(
            !sh_stderr.contains("Cannot open this series"),
            "verbatim Reopen command must pass provider conflict check:\n{sh_stderr}"
        );
        assert!(
            sh_stderr.contains("missing assets dir"),
            "verbatim Reopen command must parse spaced --assets and advance to asset open:\n{sh_stderr}"
        );

        // 2. Conflicting --recover-from -> prints verbatim Recover command without creating dest.
        let dest_path = dest_dir.join("recovered 1.json");
        let rec_out = Command::new(launcher_bin)
            .args([
                "--assets",
                missing_assets.to_str().unwrap(),
                "--recover-from",
                save_path.to_str().unwrap(),
                "--save",
                dest_path.to_str().unwrap(),
                "--seat",
                "sf",
                "--opponent",
                wrong_provider,
                "--socket-dir",
                sock_dir.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!rec_out.status.success());
        let rec_stderr = String::from_utf8(rec_out.stderr).unwrap();
        assert!(
            rec_stderr.contains("Recover with:"),
            "stderr:\n{rec_stderr}"
        );
        assert!(!dest_path.exists());
        assert_eq!(fs::read(&save_path).unwrap(), snap_save);
        assert_eq!(fs::read(&comp_path).unwrap(), snap_comp);

        let recover_cmd = rec_stderr
            .lines()
            .skip_while(|line| line.trim() != "Recover with:")
            .nth(1)
            .map(str::trim)
            .unwrap_or_else(|| panic!("missing Recover with command in:\n{rec_stderr}"));

        // Execute the EXACT verbatim printed Recover command from /tmp with minimal PATH!
        let sh_recover = Command::new("/bin/sh")
            .args(["-c", recover_cmd])
            .current_dir("/tmp")
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        let sh_rec_stderr = String::from_utf8(sh_recover.stderr).unwrap();
        assert_ne!(
            sh_recover.status.code(),
            Some(127),
            "verbatim Recover command must find executable without PATH: {recover_cmd}\nstderr:\n{sh_rec_stderr}"
        );
        assert!(
            !sh_rec_stderr.contains("Cannot open this series"),
            "verbatim Recover command must pass provider conflict check:\n{sh_rec_stderr}"
        );
        assert!(
            sh_rec_stderr.contains("missing assets dir"),
            "verbatim Recover command must parse spaced --assets and advance to asset open:\n{sh_rec_stderr}"
        );
    }

    // 3. Invalid --recover-from path (inside --manager-dir) with --opponent claude-code fails
    //    during preflight BEFORE installing manager folders or creating --save!
    let dir = tempfile::tempdir().unwrap();
    let mgr_dir = dir.path().join("mgr");
    let bad_orig = mgr_dir.join("choice/claude-code/orig.json");
    let dest_save = dir.path().join("fresh/recovered.json");
    let out = Command::new(launcher_bin)
        .args([
            "--recover-from",
            bad_orig.to_str().unwrap(),
            "--save",
            dest_save.to_str().unwrap(),
            "--seat",
            "sf",
            "--opponent",
            "claude-code",
            "--manager-dir",
            mgr_dir.to_str().unwrap(),
            "--install-manager-folders",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("must not be inside the manager folder"),
        "expected invalid --recover-from preflight refusal, got:\n{stderr}"
    );
    assert!(
        !dest_save.exists(),
        "failed preflight must not create --save"
    );
    assert!(
        !mgr_dir.exists(),
        "failed preflight must not install or mutate --manager-dir"
    );
}
