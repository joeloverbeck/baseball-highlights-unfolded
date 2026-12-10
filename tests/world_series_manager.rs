//! Deterministic full World Series traces through the manager wire (#300).
//!
//! The human seat submits to the saved series. The opposing manager answers through the
//! same choice and talk hosts the live providers use. Each trace checks the rules'
//! invariants rather than its own output: Home alternates, each club's wins equal the games
//! it won, there is one Buy Round fewer than the games played, and nothing follows the
//! deciding game. Each also checks series-over refusals, reopening, previous-boundary
//! recovery and byte equality against a no-chat control run.

mod support {
    pub mod world_series;
}

use baseball_highlights_unfolded::{
    Action, Event, Game, Observation, OnDeckDestination, Refusal, Seat, Submission,
    manager::{
        ChoiceHost, ChoiceView, CompanionStore, ManagerBinding, PublicSnapshot, Table, TalkHost,
        companion_path,
    },
};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Instant};
use support::world_series::{
    EARLY_END, ELEVEN_GAMES, NY, REQUIRED_WINS, SF, Step, Stop, Trace, next_choice, play_direct,
    stage,
};
use unfolded_record_replacement::previous_path;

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

fn club_wire(seat: Seat) -> &'static str {
    match seat {
        SF => "san_francisco",
        NY => "new_york",
    }
}

fn first(answers: Vec<(usize, Value)>) -> Value {
    answers
        .into_iter()
        .find(|(id, _)| *id == 1)
        .map(|(_, value)| value)
        .expect("the request must be answered")
}

/// The human seat, the opposing manager's choice and talk hosts, and the trace so far.
struct Wire {
    table: TestTable,
    human: Seat,
    opponent: Seat,
    choice: ChoiceHost<usize>,
    player: String,
    talk: TalkHost<usize>,
    session: String,
    steps: Vec<Step>,
}

impl Wire {
    fn open(game: Game, human: Seat, store: CompanionStore) -> Self {
        let opponent = human.opponent();
        let mut wire = Self {
            table: TestTable { game },
            human,
            opponent,
            choice: ChoiceHost::new(opponent),
            player: String::new(),
            talk: TalkHost::new(store),
            session: String::new(),
            steps: Vec::new(),
        };
        wire.join(None);
        wire
    }

    fn join(&mut self, player: Option<&str>) {
        let mut request = json!({ "op": "join", "club": club_wire(self.opponent) });
        if let Some(player) = player {
            request["player"] = json!(player);
        }
        let joined = self.send_choice(request);
        assert_eq!(joined["status"], "joined", "{joined}");
        self.player = joined["player"].as_str().unwrap().to_owned();
        let talk = self.send_talk(json!({ "op": "join" }));
        assert_eq!(talk["status"], "joined", "{talk}");
        self.session = talk["session"].as_str().unwrap().to_owned();
    }

    fn send_choice(&mut self, request: Value) -> Value {
        first(
            self.choice
                .receive(&mut self.table, 1, &request.to_string(), Instant::now()),
        )
    }

    fn send_talk(&mut self, request: Value) -> Value {
        let public = PublicSnapshot::from_game(&self.table.game);
        first(
            self.talk
                .receive(&public, 1, &request.to_string(), Instant::now()),
        )
    }

    fn game(&self) -> &Game {
        &self.table.game
    }

    /// The human asks in the Press Box and the opposing manager replies.
    fn exchange(&mut self, text: &str, reply: &str) {
        let revision = self.game().revision();
        let public = PublicSnapshot::from_game(self.game());
        let (exchange, _) = self.talk.human_say(&public, text, Instant::now()).unwrap();
        let replied = self.send_talk(json!({
            "op": "reply",
            "session": &self.session,
            "exchange_id": exchange,
            "text": reply,
        }));
        assert_eq!(replied["status"], "replied", "{replied}");
        assert_eq!(
            self.game().revision(),
            revision,
            "talk never moves baseball"
        );
    }

    fn remark(&mut self, id: &str, text: &str) {
        let revision = self.game().revision();
        let remarked = self.send_talk(json!({
            "op": "remark",
            "session": &self.session,
            "remark_id": id,
            "text": text,
        }));
        assert_eq!(remarked["status"], "remarked", "{remarked}");
        assert_eq!(
            self.game().revision(),
            revision,
            "talk never moves baseball"
        );
    }

    /// Makes the script's next choice: the human submits to the series, and the opposing
    /// manager chooses through its choice host.
    fn choose(&mut self, script: u64) {
        let (seat, option) =
            next_choice(self.game(), script).expect("a manager must choose before the end");
        self.steps.push(Step::new(self.game(), seat, &option));
        if seat == self.human {
            let submission = self.game().observe(seat).submission(option.action);
            self.table
                .game
                .submit(submission)
                .unwrap_or_else(|error| panic!("human {} refused: {error}", option.id));
            return;
        }
        let observed = self.send_choice(json!({ "op": "observe", "player": &self.player }));
        assert_eq!(observed["status"], "observed", "{observed}");
        let offered: Vec<&str> = observed["view"]["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|option| option["id"].as_str().unwrap())
            .collect();
        let expected = ChoiceView::for_game(self.game(), seat).options;
        let expected: Vec<&str> = expected.iter().map(|option| option.id.as_str()).collect();
        assert_eq!(
            offered, expected,
            "the choice host offers the legal options"
        );
        let series = observed["series"].as_str().unwrap().to_owned();
        let revision = observed["revision"].as_u64().unwrap();
        let chosen = self.send_choice(json!({
            "op": "choose",
            "player": &self.player,
            "series": series,
            "revision": revision,
            "id": &option.id,
        }));
        assert_eq!(chosen["status"], "chosen", "{} {chosen}", option.id);
    }

    /// Closes the table and reopens the save, the companion record and both host channels.
    fn reopen(&mut self, path: &Path, comp_path: &Path, binding: &ManagerBinding) {
        let before = [SF, NY].map(|seat| self.game().observe(seat));
        let transcript = self.talk.record().transcript.clone();
        self.table.game = Game::open_game_one(path, None).unwrap();
        assert_eq!([SF, NY].map(|seat| self.game().observe(seat)), before);
        let store = CompanionStore::open(comp_path, &before[0].series, binding.clone()).unwrap();
        self.talk = TalkHost::new(store);
        assert_eq!(self.talk.record().transcript, transcript);
        self.choice = ChoiceHost::new(self.opponent);
        let player = self.player.clone();
        self.join(Some(&player));
    }
}

fn wins_in(results: &[baseball_highlights_unfolded::GameResult]) -> [u8; 2] {
    let mut wins = [0; 2];
    for result in results {
        wins[usize::from(result.winner == NY)] += 1;
    }
    wins
}

/// The Expert series invariants fixed by the rules, checked against the trace.
fn assert_rules_invariants(end: &Observation, steps: &[Step]) {
    let results = &end.results;
    let games = results.len();
    assert!(
        (6..=11).contains(&games),
        "first to six wins in up to eleven"
    );
    for (index, result) in results.iter().enumerate() {
        assert_eq!(
            usize::from(result.game),
            index + 1,
            "results in series order"
        );
    }

    // Home alternates, starting from Game 1's Home as dealt.
    let starts: Vec<Seat> = end
        .events
        .iter()
        .filter_map(|event| match event {
            Event::GameStarted { home } => Some(*home),
            _ => None,
        })
        .collect();
    assert_eq!(starts.len(), games, "every started game has a result");
    for (result, home) in results.iter().zip(&starts) {
        assert_eq!(result.home, *home, "Game {} records its Home", result.game);
    }
    for pair in results.windows(2) {
        assert_eq!(
            pair[1].home,
            pair[0].home.opponent(),
            "Game {}'s Home is Game {}'s Visitor",
            pair[1].game,
            pair[0].game
        );
    }

    // Each game's winner scored more runs, and each club's wins count the games it won.
    for result in results {
        let [sf, ny] = result.runs;
        assert_ne!(sf, ny, "every mini-game has a winner");
        assert_eq!(result.winner, if sf > ny { SF } else { NY });
    }
    let wins = wins_in(results);
    let standing = end.standing.expect("a finished series keeps its standing");
    assert_eq!(standing.wins, wins, "standing wins equal the games won");
    assert_eq!(usize::from(standing.game), games);
    let winner = results.last().unwrap().winner;
    assert_eq!(wins[usize::from(winner == NY)], REQUIRED_WINS);
    assert!(wins[usize::from(winner == SF)] < REQUIRED_WINS);
    assert!(
        wins_in(&results[..games - 1])
            .iter()
            .all(|&won| won < REQUIRED_WINS),
        "the series ends at the first sixth win"
    );
    assert_eq!(end.series_winner, Some(winner));
    assert!(end.series_over);
    assert_eq!(end.final_runs, Some(results.last().unwrap().runs));

    // One Buy Round fewer than games played, each after a non-deciding game.
    let buy_rounds = end
        .events
        .iter()
        .filter(|event| matches!(event, Event::OrderChosen { .. }))
        .count();
    assert_eq!(buy_rounds, games - 1);
    assert_eq!(
        steps
            .iter()
            .filter(|step| step.id == "open-buy-round")
            .count(),
        games - 1
    );

    // After each non-deciding game: On Deck placement, the Buy Round, then the next game
    // started by the entitled manager.
    let finals: Vec<usize> = end
        .events
        .iter()
        .enumerate()
        .filter(|(_, event)| matches!(event, Event::GameFinished { .. }))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(finals.len(), games);
    let mut cursor = 0;
    for game in 1..games {
        let game = u8::try_from(game).unwrap();
        // Skip the steps of game `game` itself.
        while steps[cursor].id != "open-buy-round" && !steps[cursor].id.starts_with("place-on-deck")
        {
            cursor += 1;
        }
        while steps[cursor].id.starts_with("place-on-deck") {
            assert_eq!(
                steps[cursor].game,
                Some(game),
                "On Deck placement follows the final"
            );
            cursor += 1;
        }
        assert_eq!(steps[cursor].id, "open-buy-round");
        assert_eq!(steps[cursor].seat, results[usize::from(game) - 1].winner);
        cursor += 1;
        assert!(steps[cursor].id.starts_with("choose-order-"));
        let start = cursor
            + steps[cursor..]
                .iter()
                .position(|step| step.id == "start-game")
                .expect("the next game starts");
        let buying = &steps[cursor + 1..start];
        assert_eq!(buying.iter().filter(|step| step.id == "pass").count(), 2);
        assert!(buying.iter().all(|step| {
            step.id == "pass" || step.id.starts_with("sign-") || step.id.starts_with("demote-")
        }));
        let next = &steps[start];
        assert_eq!(next.next_game, Some(game + 1), "Start Game {}", game + 1);
        assert_eq!(
            next.seat,
            results[usize::from(game) - 1].home,
            "the next game's Visitor (this game's Home) starts it"
        );
        cursor = start + 1;
    }
    // Nothing follows the deciding game.
    let deciding_start = steps
        .iter()
        .rposition(|step| step.id == "start-game")
        .map_or(0, |index| index + 1);
    assert!(
        steps[deciding_start..]
            .iter()
            .all(|step| step.game == Some(u8::try_from(games).unwrap())
                && step.id != "open-buy-round"
                && !step.id.starts_with("place-on-deck")),
        "no post-final decision follows the deciding game"
    );
}

fn assert_series_over_refusals(game: &mut Game, path: &Path, end: &Observation) {
    let bytes = fs::read(path).unwrap();
    let winner = end.series_winner.unwrap();
    let wins = end.standing.unwrap().wins;
    for seat in [SF, NY] {
        let observation = game.observe(seat);
        assert_eq!(observation.decision, None, "{seat:?} has no decision");
        assert_eq!(observation.acting_manager, None);
        assert!(
            ChoiceView::from_observation(observation.clone())
                .options
                .is_empty()
        );
        for action in [
            Action::StartGame,
            Action::OpenBuyRound,
            Action::KeepSix,
            Action::Pass,
            Action::PlaceOnDeck {
                destination: OnDeckDestination::Dugout,
            },
            Action::DeclineVisitorSave,
        ] {
            for revision in [observation.revision, observation.revision - 1] {
                let mut submission = observation.submission(action);
                submission.revision = revision;
                let refusal = game.submit(submission).unwrap_err();
                assert_eq!(refusal, Refusal::SeriesOver { winner, wins });
                assert!(
                    refusal.to_string().contains("World Series is over"),
                    "{refusal}"
                );
            }
        }
    }
    assert_eq!(
        fs::read(path).unwrap(),
        bytes,
        "refusals leave the save alone"
    );
}

fn run_trace(trace: Trace, human: Seat) -> Vec<Observation> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("series.json");
    let control_path = dir.path().join("control.json");
    let recovered_path = dir.path().join("recovered.json");
    let comp_path = companion_path(&path);
    drop(Game::open_game_one(&path, Some(trace.seed)).unwrap());
    fs::copy(&path, &control_path).unwrap();

    let game = Game::open_game_one(&path, None).unwrap();
    let series = game.observe(human).series;
    let binding = ManagerBinding {
        club: human.opponent(),
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };
    let store = CompanionStore::open(&comp_path, &series, binding.clone()).unwrap();
    let mut wire = Wire::open(game, human, store);

    let mut greeted = 0;
    let mut remarked = 0;
    let mut reopened = false;
    while !Stop::End.reached(&wire.game().observe(SF)) {
        let view = wire.game().observe(human);
        let game = view.standing.map_or(0, |standing| standing.game);
        if (Stop::Started { game }).reached(&view) && greeted < game {
            greeted = game;
            wire.exchange(
                &format!("Game {game}. Who hosts tonight?"),
                "Check the scoreboard: the Visitor bats first.",
            );
        }
        if (Stop::Final { game }).reached(&view) && remarked < game {
            remarked = game;
            wire.remark(&format!("final-{game}"), "Good game. On to the next one.");
        }
        if !reopened && (Stop::BetweenGames { after: 5 }).reached(&view) {
            reopened = true;
            wire.reopen(&path, &comp_path, &binding);
        }
        wire.choose(trace.script);
    }
    assert!(reopened, "the trace reopens mid-series");

    let end = [SF, NY].map(|seat| wire.game().observe(seat));
    assert_rules_invariants(&end[0], &wire.steps);
    assert_eq!(
        end[0].results, end[1].results,
        "both seats read the same results"
    );

    // The opposing manager's Choice seat has ended, and talk continues.
    let observed = wire.send_choice(json!({ "op": "observe", "player": &wire.player }));
    assert_eq!(observed["status"], "ended", "{observed}");
    assert_eq!(observed["series_over"], true, "{observed}");
    wire.remark("series-end", "Congratulations on a fine World Series.");
    wire.exchange("Good series?", "A long one. Thanks for the games.");

    // Later baseball submissions are refused; the choice wire changes nothing either.
    let bytes = fs::read(&path).unwrap();
    let refused = wire.send_choice(json!({
        "op": "choose",
        "player": &wire.player,
        "series": &series,
        "revision": end[0].revision,
        "id": "start-game",
    }));
    assert_eq!(refused["status"], "refused", "{refused}");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_series_over_refusals(&mut wire.table.game, &path, &end[0]);

    // Reopening lands on the final position.
    let reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!([SF, NY].map(|seat| reopened.observe(seat)), end);

    // A no-chat control run of the same script writes the same bytes.
    let mut control = Game::open_game_one(&control_path, None).unwrap();
    play_direct(&mut control, trace.script, Stop::End);
    assert_eq!(fs::read(&control_path).unwrap(), fs::read(&path).unwrap());

    // Recovery from the previous boundary admits it by exact replay and lands on the same
    // final position: the deciding choice also made the final the previous record, so
    // recovery cannot reopen play.
    let transcript = wire.talk.record().transcript.clone();
    let archives: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".archived-"))
        .collect();
    assert!(
        archives.is_empty(),
        "no restart archive is left: {archives:?}"
    );
    assert_eq!(
        fs::read(previous_path(&path)).unwrap(),
        fs::read(&path).unwrap(),
        "the previous record is the final too"
    );
    let mut recovered = Game::recover_game_one(&path, &recovered_path).unwrap();
    assert_eq!([SF, NY].map(|seat| recovered.observe(seat)), end);
    let recovered_store = CompanionStore::recover(
        &comp_path,
        &companion_path(&recovered_path),
        &series,
        end[0].revision,
    )
    .unwrap();
    assert_eq!(recovered_store.record().transcript, transcript);
    assert_series_over_refusals(&mut recovered, &recovered_path, &end[0]);

    // So does a damaged active save: its previous record is the final.
    let damaged = dir.path().join("damaged.json");
    fs::copy(&path, &damaged).unwrap();
    fs::copy(previous_path(&path), previous_path(&damaged)).unwrap();
    fs::write(&damaged, b"not a save").unwrap();
    assert!(Game::open_game_one(&damaged, None).is_err());
    let restored = Game::recover_game_one(&damaged, dir.path().join("restored.json")).unwrap();
    assert_eq!([SF, NY].map(|seat| restored.observe(seat)), end);
    end.into()
}

fn assert_eleven_games(end: &[Observation]) {
    let results = &end[0].results;
    assert_eq!(results.len(), 11, "the trace reaches Game 11");
    assert_eq!(wins_in(&results[..10]), [5, 5], "Game 11 starts at 5-5");
    assert_eq!(wins_in(&results[..7]), [3, 4], "NY leads 4-3 after Game 7");
}

fn assert_early_end(end: &[Observation]) {
    assert_eq!(end[0].results.len(), 8, "the trace ends in Game 8");
    assert_eq!(end[0].series_winner, Some(SF));
    assert_eq!(end[0].standing.unwrap().wins, [6, 2]);
}

#[test]
fn eleven_game_series_with_human_sf() {
    assert_eleven_games(&run_trace(ELEVEN_GAMES, SF));
}

#[test]
fn eleven_game_series_with_human_ny() {
    assert_eleven_games(&run_trace(ELEVEN_GAMES, NY));
}

#[test]
fn early_series_end_with_human_sf() {
    assert_early_end(&run_trace(EARLY_END, SF));
}

#[test]
fn early_series_end_with_human_ny() {
    assert_early_end(&run_trace(EARLY_END, NY));
}

/// Later tests stage saves at named positions and resume the same series from them.
#[test]
fn staged_saves_resume_the_eleven_game_series() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("staged.json");
    drop(stage(&path, ELEVEN_GAMES, Stop::BetweenGames { after: 7 }));

    let mut game = Game::open_game_one(&path, None).unwrap();
    let between = game.observe(NY);
    let next = between.next_game.expect("between Games 7 and 8");
    assert_eq!(next.standing.game, 8);
    assert_eq!(next.standing.wins, [3, 4], "NY leads 4-3");
    assert_eq!(next.standing.home, between.results[6].home.opponent());

    play_direct(&mut game, ELEVEN_GAMES.script, Stop::Final { game: 10 });
    let final_ten = game.observe(SF);
    assert_eq!(
        final_ten.standing.unwrap().wins,
        [5, 5],
        "Game 10 final tied 5-5"
    );
    assert!(!final_ten.series_over);

    play_direct(&mut game, ELEVEN_GAMES.script, Stop::Started { game: 11 });
    let deciding = game.observe(SF);
    assert_eq!(deciding.standing.unwrap().game, 11);
    assert_eq!(deciding.opening_setup, Some([true, true]));

    play_direct(&mut game, ELEVEN_GAMES.script, Stop::End);
    assert_eq!(game.observe(SF).results.len(), 11);
    assert_eq!(game.observe(SF).series_winner, Some(NY));
}

#[test]
fn both_role_instructions_describe_the_series_to_six_wins() {
    for instructions in [
        include_str!("../docs/manager-choice-instructions.md"),
        include_str!("../docs/manager-talk-instructions.md"),
    ] {
        assert!(instructions.contains("first club to six wins"));
        assert!(instructions.contains("Buy Round follows each game but the last"));
    }
}

/// Every answer with this reply handle, in the order the hosts gave them.
fn answers_to(answers: &[(usize, Value)], reply: usize) -> Vec<Value> {
    answers
        .iter()
        .filter(|(id, _)| *id == reply)
        .map(|(_, value)| value.clone())
        .collect()
}

/// The Choice role's answer once the series is over: its seat ended, naming the result.
fn assert_series_over(answer: &Value, reason: &str) {
    assert_eq!(answer["status"], "ended", "{answer}");
    assert_eq!(answer["reason"], reason, "{answer}");
    assert_eq!(answer["series_over"], true, "{answer}");
}

/// A choice submitted through the Choice wire after the end: refused, naming the result.
fn assert_choice_refused(answer: &Value, reason: &str) {
    assert_eq!(answer["status"], "refused", "{answer}");
    assert_eq!(answer["error"], reason, "{answer}");
    assert_eq!(answer["series_over"], true, "{answer}");
}

/// Every Choice-wire request by the opposing manager answers that the series is over,
/// and none of them changes the save.
fn assert_choice_wire_over(wire: &mut Wire, path: &Path, player: &str, reason: &str) {
    let bytes = fs::read(path).unwrap();
    let series = wire.game().observe(wire.human).series;
    let revision = wire.game().revision();
    let club = club_wire(wire.opponent);
    for request in [
        json!({ "op": "join", "club": club }),
        json!({ "op": "join", "club": club, "player": player }),
        json!({ "op": "join", "club": club_wire(wire.human) }),
        json!({ "op": "observe", "player": player }),
        json!({ "op": "wait", "player": player }),
        json!({ "op": "leave", "player": player }),
    ] {
        assert_series_over(&wire.send_choice(request), reason);
    }
    for id in ["start-game", "open-buy-round", "pass", "keep-six"] {
        for revision in [revision, revision - 1] {
            let refused = wire.send_choice(json!({
                "op": "choose",
                "player": player,
                "series": &series,
                "revision": revision,
                "id": id,
                "wait": true,
            }));
            assert_choice_refused(&refused, reason);
        }
    }
    assert!(
        !wire.choice.choice_connected(),
        "no session holds the opposing club after the end"
    );
    assert_eq!(fs::read(path).unwrap(), bytes, "the series is unchanged");
}

/// The Public Talk role stays in the Press Box: its view carries the result, and it can
/// still remark and reply.
fn assert_talk_after_end(wire: &mut Wire, winner: &str, wins: [u8; 2], tag: &str) {
    let observed = wire.send_talk(json!({ "op": "observe", "session": &wire.session }));
    assert_eq!(observed["status"], "observed", "{observed}");
    assert_eq!(observed["view"]["game"]["series_over"], true, "{observed}");
    assert_eq!(observed["view"]["game"]["series_winner"], winner);
    assert_eq!(observed["view"]["game"]["standing"]["wins"], json!(wins));
    wire.remark(&format!("goodbye-{tag}"), "Thanks for the series. Goodbye.");
    wire.exchange("Good series?", "A long one. Thanks for the games.");
}

/// The opposing manager's end of the series through the choice and talk hosts: the seat is
/// ended with the result, every later Choice request says so, Public Talk stays open, and all
/// of it holds again after the finished save is reopened.
fn run_manager_end(trace: Trace, human: Seat, deciding: u8, reason: &str, wins: [u8; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("series.json");
    let probe_path = dir.path().join("probe.json");
    let comp_path = companion_path(&path);
    drop(stage(&path, trace, Stop::Started { game: deciding }));

    // Which seat makes the deciding choice, from a copy played straight to the end.
    fs::copy(&path, &probe_path).unwrap();
    let mut probe = Game::open_game_one(&probe_path, None).unwrap();
    let remaining = play_direct(&mut probe, trace.script, Stop::End);
    let last = remaining.last().unwrap().seat;

    let game = Game::open_game_one(&path, None).unwrap();
    let series = game.observe(human).series;
    let binding = ManagerBinding {
        club: human.opponent(),
        name: "Casey Stengel".into(),
        provider: "codex".into(),
    };
    let store = CompanionStore::open(&comp_path, &series, binding.clone()).unwrap();
    let mut wire = Wire::open(game, human, store);
    for _ in 1..remaining.len() {
        wire.choose(trace.script);
    }
    let player = wire.player.clone();
    let (seat, option) = next_choice(wire.game(), trace.script).unwrap();
    assert_eq!(seat, last);
    const HELD: usize = 2;
    let ended = if seat == human {
        // The opposing manager is waiting when the human makes the deciding choice.
        let held = wire.choice.receive(
            &mut wire.table,
            HELD,
            &json!({ "op": "wait", "player": &player }).to_string(),
            Instant::now(),
        );
        assert!(answers_to(&held, HELD).is_empty(), "the wait is held");
        let submission = wire.game().observe(seat).submission(option.action);
        wire.table.game.submit(submission).unwrap();
        wire.choice.poll(&wire.table, Instant::now())
    } else {
        // The opposing manager makes the deciding choice and waits on it.
        let observed = wire.send_choice(json!({ "op": "observe", "player": &player }));
        wire.choice.receive(
            &mut wire.table,
            HELD,
            &json!({
                "op": "choose",
                "player": &player,
                "series": &series,
                "revision": observed["revision"],
                "id": &option.id,
                "wait": true,
            })
            .to_string(),
            Instant::now(),
        )
    };
    let end = wire.game().observe(human);
    assert!(end.series_over, "the deciding choice ends the series");
    assert_eq!(end.standing.unwrap().wins, wins);
    let held = answers_to(&ended, HELD);
    assert_eq!(held.len(), 1, "{ended:?}");
    assert_series_over(&held[0], reason);
    assert!(!wire.choice.choice_connected(), "the Choice seat ended");

    let winner = club_wire(end.series_winner.unwrap());
    assert_choice_wire_over(&mut wire, &path, &player, reason);
    assert_talk_after_end(&mut wire, winner, wins, "live");

    // Reopening the finished save: the ended list was runtime state, so the table answers
    // series-over from the finished position before any claim handling.
    wire.table.game = Game::open_game_one(&path, None).unwrap();
    let store = CompanionStore::open(&comp_path, &series, binding).unwrap();
    wire.talk = TalkHost::new(store);
    wire.choice = ChoiceHost::new(wire.opponent);
    assert!(
        answers_to(&wire.choice.poll(&wire.table, Instant::now()), 1).is_empty(),
        "nothing waits on a fresh host"
    );
    assert_choice_wire_over(&mut wire, &path, &player, reason);
    let talk = wire.send_talk(json!({ "op": "join" }));
    assert_eq!(talk["status"], "joined", "{talk}");
    assert_eq!(talk["view"]["game"]["series_winner"], winner);
    wire.session = talk["session"].as_str().unwrap().to_owned();
    assert_talk_after_end(&mut wire, winner, wins, "reopened");

    // Explicit recovery lands on the same finished position, never on the deciding choice:
    // the Choice host answers series-over and talk stays open there too.
    let recovered_path = dir.path().join("recovered.json");
    wire.table.game = Game::recover_game_one(&path, &recovered_path).unwrap();
    assert_eq!(wire.game().observe(human), wire_end(&path, human));
    let store = CompanionStore::recover(
        &comp_path,
        &companion_path(&recovered_path),
        &series,
        wire.game().revision(),
    )
    .unwrap();
    wire.talk = TalkHost::new(store);
    wire.choice = ChoiceHost::new(wire.opponent);
    assert_choice_wire_over(&mut wire, &recovered_path, &player, reason);
    let talk = wire.send_talk(json!({ "op": "join" }));
    assert_eq!(talk["status"], "joined", "{talk}");
    wire.session = talk["session"].as_str().unwrap().to_owned();
    assert_talk_after_end(&mut wire, winner, wins, "recovered");
}

/// The finished position `human` reads from the save at `path`.
fn wire_end(path: &Path, human: Seat) -> Observation {
    Game::open_game_one(path, None).unwrap().observe(human)
}

#[test]
fn both_role_instructions_explain_the_series_over_answer() {
    let choice = include_str!("../docs/manager-choice-instructions.md");
    assert!(choice.contains("`series_over: true`"));
    assert!(choice.contains("Leave: stop, and do not rejoin or retry"));
    let talk = include_str!("../docs/manager-talk-instructions.md");
    assert!(talk.contains("`view.game.series_over` is true"));
    assert!(talk.contains("`view.game.series_winner`"));
    assert!(talk.contains("You may say goodbye"));
}

const NY_SIX_FIVE: &str = "The World Series is over. New York won it, 6-5.";
const SF_SIX_TWO: &str = "The World Series is over. San Francisco won it, 6-2.";

#[test]
fn manager_learns_the_eleven_game_series_is_over_with_human_sf() {
    run_manager_end(ELEVEN_GAMES, SF, 11, NY_SIX_FIVE, [5, 6]);
}

#[test]
fn manager_learns_the_eleven_game_series_is_over_with_human_ny() {
    run_manager_end(ELEVEN_GAMES, NY, 11, NY_SIX_FIVE, [5, 6]);
}

#[test]
fn manager_learns_the_early_series_end_with_human_sf() {
    run_manager_end(EARLY_END, SF, 8, SF_SIX_TWO, [6, 2]);
}

#[test]
fn manager_learns_the_early_series_end_with_human_ny() {
    run_manager_end(EARLY_END, NY, 8, SF_SIX_TWO, [6, 2]);
}
