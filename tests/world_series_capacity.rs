//! Capacity and write-time witness for the longest World Series (#304).
//!
//! Modelled on Arkham's terminal-defeat save capacity test: the actual eleven-game trace
//! plays through legal scripted choices to its terminal position, and every write, reopen
//! and answer a manager role reads on the way (Choice and Talk) is measured against its
//! limit. The script is a storage witness, not a strategy oracle.
//!
//! Press Box traffic (assumption): the live two-game Claude Code record in #287 held about
//! one exchange a game, and the owner's checkpoint talked through a whole game. This
//! witness talks far more than either: in every game the human sends eight prompts that
//! the manager answers and the manager makes two remarks, every message at the
//! 600-character maximum. That is 198 messages over eleven games.
//!
//! Run with `-- --nocapture` to print the measurements recorded on #304.

mod support {
    // This witness uses the eleven-game trace only.
    #[allow(dead_code)]
    pub mod world_series;
}

use baseball_highlights_unfolded::{
    Event, Game, Observation, Refusal, Seat, Submission,
    manager::{
        ChoiceHost, ChoiceView, CompanionStore, LONGEST_MESSAGE, ManagerBinding, PublicSnapshot,
        PublicTable, RECENT_TALK, Table, TalkHost, companion_path,
    },
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};
use support::world_series::{ELEVEN_GAMES, NY, SF, Stop, next_choice, play_direct, stage};
use unfolded_record_replacement::previous_path;

/// The series save's record bound (`SeriesFormat::LIMIT` in `src/series.rs`).
const SAVE_LIMIT: u64 = 256 * 1024;
/// The Press Box record's bound (`CompanionFormat::LIMIT` in `src/manager/talk.rs`).
const RECORD_LIMIT: u64 = 256 * 1024;
/// Claude Code shows a command's output inline up to about 30,000 characters. Past that
/// the manager gets a 2,000-character preview and a file it must read, every turn. Every
/// Choice and Talk answer keeps a quarter of it free, as the records keep of theirs.
const ANSWER_LIMIT: usize = 30_000;
/// No write budget exists in the repository. The desktop commits a choice on its frame,
/// and the shared save write replays both the candidate and the previous record, so a
/// write must stay well inside the one second that keeps a manager's flow unbroken. The
/// bound holds in the unoptimised test build, where replay is slowest; the release
/// measurement is recorded on #304.
const WRITE_BOUND: Duration = Duration::from_secs(1);

const PROMPTS_PER_GAME: usize = 8;
const REMARKS_PER_GAME: usize = 2;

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

/// A plain sentence padded to the longest message the Press Box takes.
fn longest_message(speaker: &str, game: u8, index: usize) -> String {
    let mut text = format!("{speaker} on Game {game}, message {index}: ");
    while text.len() < LONGEST_MESSAGE {
        text.push_str("the Lineup held and the Dugout came through late. ");
    }
    text.truncate(LONGEST_MESSAGE);
    text
}

/// The widest answer line seen for each role command, in characters.
#[derive(Default)]
struct Widest(BTreeMap<String, usize>);

impl Widest {
    /// Records every answer and returns the one to `reply`, if it came.
    fn take(&mut self, role: &str, answers: Vec<(usize, Value)>, reply: usize) -> Option<Value> {
        let mut found = None;
        for (id, answer) in answers {
            let status = answer["status"].as_str().unwrap_or("?").to_owned();
            let width = answer.to_string().chars().count();
            let widest = self.0.entry(format!("{role} {status}")).or_default();
            *widest = (*widest).max(width);
            if id == reply {
                found = Some(answer);
            }
        }
        found
    }

    fn max(&self) -> usize {
        self.0.values().copied().max().unwrap()
    }
}

const ANSWER: usize = 1;
const WAIT: usize = 2;

/// Both clubs' choice hosts (either may be the opposing manager), and the Press Box.
///
/// Every command each role can send is answered on the wire and measured: Choice `join`,
/// `observe` and `choose` (Codex's `--wait`, so a choice with no next decision is told the
/// next one), and Talk `join`, `observe`, `wait`, `reply` and `remark`.
struct Wire {
    table: TestTable,
    choice: [ChoiceHost<usize>; 2],
    players: [String; 2],
    talk: TalkHost<usize>,
    session: String,
    widest: Widest,
}

impl Wire {
    fn open(game: Game, store: CompanionStore) -> Self {
        let mut wire = Self {
            table: TestTable { game },
            choice: [ChoiceHost::new(SF), ChoiceHost::new(NY)],
            players: Default::default(),
            talk: TalkHost::new(store),
            session: String::new(),
            widest: Widest::default(),
        };
        for (index, seat) in [SF, NY].into_iter().enumerate() {
            let joined = wire.send_choice(index, json!({ "op": "join", "club": club_wire(seat) }));
            assert_eq!(joined["status"], "joined", "{joined}");
            wire.players[index] = joined["player"].as_str().unwrap().to_owned();
        }
        let joined = wire.send_talk(json!({ "op": "join" }), ANSWER).unwrap();
        assert_eq!(joined["status"], "joined", "{joined}");
        wire.session = joined["session"].as_str().unwrap().to_owned();
        wire
    }

    fn send_choice(&mut self, index: usize, request: Value) -> Value {
        let answers = self.choice[index].receive(
            &mut self.table,
            ANSWER,
            &request.to_string(),
            Instant::now(),
        );
        self.widest
            .take("choice", answers, ANSWER)
            .expect("the request is answered")
    }

    /// Wakes either club's held wait once the table has moved.
    fn poll_choice(&mut self) {
        for index in 0..2 {
            let answers = self.choice[index].poll(&self.table, Instant::now());
            self.widest.take("choice", answers, ANSWER);
        }
    }

    fn send_talk(&mut self, request: Value, reply: usize) -> Option<Value> {
        let public = PublicSnapshot::from_game(&self.table.game);
        let answers = self
            .talk
            .receive(&public, reply, &request.to_string(), Instant::now());
        self.widest.take("talk", answers, reply)
    }

    /// Both clubs observe, and the Press Box manager observes.
    fn observe_all(&mut self) {
        for index in 0..2 {
            let player = self.players[index].clone();
            let observed = self.send_choice(index, json!({ "op": "observe", "player": player }));
            assert_eq!(observed["status"], "observed", "{observed}");
        }
        let session = self.session.clone();
        let observed = self
            .send_talk(json!({ "op": "observe", "session": session }), ANSWER)
            .unwrap();
        assert_eq!(observed["status"], "observed", "{observed}");
    }

    /// The scripted club chooses through its own host; returns how long the write took.
    fn choose(&mut self, seat: Seat, id: &str) -> Duration {
        let index = usize::from(seat == NY);
        let observation = self.table.game.observe(seat);
        let request = json!({
            "op": "choose",
            "player": &self.players[index],
            "series": observation.series,
            "revision": observation.revision,
            "id": id,
            "wait": true,
        });
        let start = Instant::now();
        let answers = self.choice[index].receive(
            &mut self.table,
            ANSWER,
            &request.to_string(),
            Instant::now(),
        );
        let elapsed = start.elapsed();
        for (_, answer) in &answers {
            assert!(
                ["chosen", "decision", "ended"].contains(&answer["status"].as_str().unwrap()),
                "{id} for {seat:?}: {answer}"
            );
        }
        self.widest.take("choice", answers, ANSWER);
        self.poll_choice();
        elapsed
    }

    /// One game's Press Box traffic; returns the slowest record write.
    fn talk_through(&mut self, game: u8) -> Duration {
        let mut slowest = Duration::ZERO;
        for index in 0..PROMPTS_PER_GAME {
            // The manager waits for the human, as both role instructions tell it to.
            let session = self.session.clone();
            let held = self.send_talk(json!({ "op": "wait", "session": session }), WAIT);
            assert!(held.is_none(), "the wait is held: {held:?}");
            let public = PublicSnapshot::from_game(&self.table.game);
            let start = Instant::now();
            let (exchange, woken) = self
                .talk
                .human_say(
                    &public,
                    &longest_message("Human", game, index),
                    Instant::now(),
                )
                .unwrap();
            slowest = slowest.max(start.elapsed());
            let woken = self
                .widest
                .take("talk", woken, WAIT)
                .expect("the wait wakes");
            assert_eq!(woken["status"], "exchange", "{woken}");
            let start = Instant::now();
            let replied = self
                .send_talk(
                    json!({
                        "op": "reply",
                        "session": &self.session,
                        "exchange_id": exchange,
                        "text": longest_message("Manager", game, index),
                    }),
                    ANSWER,
                )
                .unwrap();
            slowest = slowest.max(start.elapsed());
            assert_eq!(replied["status"], "replied", "{replied}");
        }
        for index in 0..REMARKS_PER_GAME {
            let start = Instant::now();
            let remarked = self
                .send_talk(
                    json!({
                        "op": "remark",
                        "session": &self.session,
                        "remark_id": format!("game-{game}-{index}"),
                        "text": longest_message("Remark", game, index),
                    }),
                    ANSWER,
                )
                .unwrap();
            slowest = slowest.max(start.elapsed());
            assert_eq!(remarked["status"], "remarked", "{remarked}");
        }
        slowest
    }
}

/// Reopens the save and the Press Box record at the current position, as a returning
/// player would, and seats both roles again on fresh hosts, as a reopened table does.
/// Returns how long the save took to admit by replay.
fn reopen(wire: &mut Wire, path: &Path, comp_path: &Path, binding: &ManagerBinding) -> Duration {
    let before = [SF, NY].map(|seat| wire.table.game.observe(seat));
    let start = Instant::now();
    let reopened = Game::open_game_one(path, None).expect("the save reopens");
    let elapsed = start.elapsed();
    assert_eq!([SF, NY].map(|seat| reopened.observe(seat)), before);
    let store = CompanionStore::open(comp_path, &before[0].series, binding.clone())
        .expect("the Press Box record reopens");
    assert_eq!(store.record(), wire.talk.record());
    wire.table.game = reopened;
    wire.talk = TalkHost::new(store);
    let joined = wire
        .send_talk(json!({ "op": "join" }), ANSWER)
        .expect("the Press Box manager rejoins");
    assert_eq!(joined["status"], "joined", "{joined}");
    wire.session = joined["session"].as_str().unwrap().to_owned();
    if !before[0].series_over {
        wire.choice = [ChoiceHost::new(SF), ChoiceHost::new(NY)];
        for (index, seat) in [SF, NY].into_iter().enumerate() {
            let player = wire.players[index].clone();
            let joined = wire.send_choice(
                index,
                json!({ "op": "join", "club": club_wire(seat), "player": player }),
            );
            assert_eq!(joined["status"], "joined", "{joined}");
            wire.players[index] = joined["player"].as_str().unwrap().to_owned();
        }
    }
    elapsed
}

#[derive(Default, Debug)]
struct GameMeasure {
    slowest_write: Duration,
    slowest_talk_write: Duration,
}

/// The longest series stays within its save, Press Box record and role answer limits,
/// and every write stays prompt, from Game 1 through the Game 11 final and the end.
#[test]
fn eleven_game_series_with_heavy_press_box_traffic_stays_within_limits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("series.json");
    let comp_path = companion_path(&path);
    let game = Game::open_game_one(&path, Some(ELEVEN_GAMES.seed)).unwrap();
    let series = game.observe(SF).series;
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "claude-code".into(),
    };
    let store = CompanionStore::open(&comp_path, &series, binding.clone()).unwrap();
    let mut wire = Wire::open(game, store);

    let mut games: Vec<GameMeasure> = Vec::new();
    let mut reopens = Vec::new();
    let mut talked = 0;
    let mut decisions = 0;
    loop {
        let view = wire.table.game.observe(SF);
        let game = view.standing.map_or(1, |standing| standing.game);
        if games.len() < usize::from(game) {
            games.resize_with(usize::from(game), GameMeasure::default);
        }
        // Every role is served a view at every position until the series ends.
        if !view.series_over {
            wire.observe_all();
        }
        if (Stop::Final { game }).reached(&view) && talked < game {
            talked = game;
            let slowest = wire.talk_through(game);
            let measure = &mut games[usize::from(game) - 1];
            measure.slowest_talk_write = measure.slowest_talk_write.max(slowest);
            reopens.push(reopen(&mut wire, &path, &comp_path, &binding));
        }
        // The deciding game's final is the end of the series.
        if Stop::End.reached(&view) {
            break;
        }
        let (seat, option) =
            next_choice(&wire.table.game, ELEVEN_GAMES.script).expect("a choice before the end");
        let elapsed = wire.choose(seat, &option.id);
        decisions += 1;
        let measure = &mut games[usize::from(game) - 1];
        measure.slowest_write = measure.slowest_write.max(elapsed);
    }

    let end = wire.table.game.observe(SF);
    assert_eq!(end.results.len(), 11, "the witness reaches Game 11");
    assert!(end.series_over, "the Game 11 final ends the series");
    assert_eq!(
        wire.talk.record().transcript.len(),
        11 * (2 * PROMPTS_PER_GAME + REMARKS_PER_GAME)
    );
    reopens.push(reopen(&mut wire, &path, &comp_path, &binding));
    let save = fs::metadata(&path).unwrap().len();
    let previous = fs::metadata(previous_path(&path)).unwrap().len();
    let record = fs::metadata(&comp_path).unwrap().len();
    let session = wire.session.clone();
    let observed = wire
        .send_talk(json!({ "op": "observe", "session": session }), ANSWER)
        .unwrap();
    assert_eq!(observed["status"], "observed", "{observed}");

    let slowest_write = games.iter().map(|game| game.slowest_write).max().unwrap();
    let slowest_talk = games
        .iter()
        .map(|game| game.slowest_talk_write)
        .max()
        .unwrap();
    let slowest_reopen = *reopens.iter().max().unwrap();
    eprintln!("decisions: {decisions}");
    eprintln!(
        "series save at the Game 11 final: {save} bytes, previous record {previous} (limit {SAVE_LIMIT})"
    );
    eprintln!("Press Box record at the Game 11 final: {record} bytes (limit {RECORD_LIMIT})");
    eprintln!(
        "widest answer by role and status (limit {ANSWER_LIMIT}, held to {}):",
        ANSWER_LIMIT * 3 / 4
    );
    for (command, widest) in &wire.widest.0 {
        eprintln!("  {command}: {widest} characters");
    }
    eprintln!(
        "slowest save write {slowest_write:?}, Press Box write {slowest_talk:?}, reopen {slowest_reopen:?} (bound {WRITE_BOUND:?})"
    );
    for (index, game) in games.iter().enumerate() {
        eprintln!("  Game {:>2}: {game:?}", index + 1);
    }

    // Each record keeps a quarter of its bound free at the longest series.
    assert!(
        save.max(previous) <= SAVE_LIMIT * 3 / 4,
        "series save {save} bytes"
    );
    assert!(
        record <= RECORD_LIMIT * 3 / 4,
        "Press Box record {record} bytes"
    );
    // So does every answer a role reads, Choice and Talk alike.
    for status in [
        "choice joined",
        "choice observed",
        "choice chosen",
        "choice decision",
    ] {
        assert!(wire.widest.0.contains_key(status), "{status} is measured");
    }
    for status in [
        "talk joined",
        "talk observed",
        "talk exchange",
        "talk replied",
        "talk remarked",
    ] {
        assert!(wire.widest.0.contains_key(status), "{status} is measured");
    }
    assert!(
        wire.widest.max() <= ANSWER_LIMIT * 3 / 4,
        "widest answer {} characters",
        wire.widest.max()
    );
    for (what, slowest) in [
        ("save write", slowest_write),
        ("Press Box write", slowest_talk),
        ("reopen", slowest_reopen),
    ] {
        assert!(slowest < WRITE_BOUND, "slowest {what} took {slowest:?}");
    }
}

/// What each role's view keeps of the series: every game's result and the standing, the
/// live field, and the play-by-play of the current game led in by the last game's final
/// and Buy Round. The Choice view is checked for both clubs, then the Talk view.
fn assert_role_views_bound(game: &Game, played: usize) {
    let views = [SF, NY]
        .map(|seat| (game.observe(seat), ChoiceView::for_game(game, seat).public))
        .into_iter()
        .chain([(game.observe(SF), PublicSnapshot::from_game(game).public)]);
    for (observation, view) in views {
        assert_view_bound(observation, &view, played);
    }
}

fn assert_view_bound(observation: Observation, view: &PublicTable, played: usize) {
    assert_eq!(view.results, observation.results, "every result");
    assert_eq!(view.results.len(), played);
    assert_eq!(view.standing, observation.standing, "the standing");
    // The live field: diamonds, play and threats. The per-step runner record is the
    // desktop's; its steps are the events', and their diamonds lead to these.
    let field = view.field.as_ref();
    let live = observation.field.as_ref();
    assert_eq!(
        field.map(|field| field.diamonds),
        live.map(|live| live.diamonds)
    );
    assert_eq!(field.map(|field| field.play), live.map(|live| live.play));
    assert_eq!(
        field.map(|field| &field.threatened),
        live.map(|live| &live.threatened)
    );
    assert!(field.is_none_or(|field| field.resolutions.is_empty()));
    let events = &view.events;
    assert!(
        observation.events.ends_with(events),
        "the view sends the latest events"
    );
    let started: Vec<Seat> = events
        .iter()
        .filter_map(|event| match event {
            Event::GameStarted { home } => Some(*home),
            _ => None,
        })
        .collect();
    let current = view.standing.unwrap();
    assert_eq!(started, [current.home], "one game's play-by-play");
    let finals: Vec<(Seat, [u16; 2])> = events
        .iter()
        .filter_map(|event| match event {
            Event::GameFinished { winner, runs } => Some((*winner, *runs)),
            _ => None,
        })
        .collect();
    let game_number = usize::from(current.game);
    if game_number == 1 {
        assert_eq!(events, &observation.events, "Game 1 has no lead-in");
        return;
    }
    let last = &observation.results[game_number - 2];
    assert_eq!(
        events.first(),
        Some(&Event::GameFinished {
            winner: last.winner,
            runs: last.runs
        }),
        "the lead-in starts at Game {}'s final",
        last.game
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::OrderChosen { .. })),
        "the lead-in carries the Buy Round"
    );
    let current_finals = finals.len() - 1;
    assert_eq!(
        current_finals,
        played + 1 - game_number,
        "the current game's final once it is played"
    );
}

#[test]
fn role_views_send_the_current_game_with_every_result_and_the_standing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("series.json");
    let mut game = stage(&path, ELEVEN_GAMES, Stop::Started { game: 1 });
    assert_role_views_bound(&game, 0);
    play_direct(&mut game, ELEVEN_GAMES.script, Stop::Final { game: 1 });
    assert_role_views_bound(&game, 1);
    play_direct(
        &mut game,
        ELEVEN_GAMES.script,
        Stop::BetweenGames { after: 7 },
    );
    assert_role_views_bound(&game, 7);
    // Game 8 goes to extra innings: the longest runner record of the series.
    play_direct(&mut game, ELEVEN_GAMES.script, Stop::Final { game: 8 });
    let steps = game.observe(SF).field.map(|field| field.resolutions.len());
    assert!(steps.is_some_and(|steps| steps > 9), "{steps:?}");
    assert_role_views_bound(&game, 8);
    play_direct(&mut game, ELEVEN_GAMES.script, Stop::Started { game: 11 });
    assert_role_views_bound(&game, 10);
    assert_eq!(game.observe(SF).standing.unwrap().wins, [5, 5]);
}

/// The Talk view carries the latest Press Box messages and every pending exchange in full,
/// however long ago it was asked, and says how many earlier messages it leaves out. The
/// Press Box record keeps the whole conversation.
#[test]
fn talk_view_sends_the_latest_talk_with_every_pending_exchange() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("series.json");
    let game = stage(&path, ELEVEN_GAMES, Stop::BetweenGames { after: 7 });
    let public = PublicSnapshot::from_game(&game);
    let binding = ManagerBinding {
        club: NY,
        name: "Casey Stengel".into(),
        provider: "claude-code".into(),
    };
    let store =
        CompanionStore::open(companion_path(&path), &public.public.series, binding).unwrap();
    let mut talk = TalkHost::<usize>::new(store);
    let now = Instant::now();
    let joined = first(talk.receive(&public, 1, r#"{"op":"join"}"#, now));
    let session = joined["session"].as_str().unwrap().to_owned();
    let say =
        |talk: &mut TalkHost<usize>, text: &str| talk.human_say(&public, text, now).unwrap().0;

    // The first question waits unanswered while the conversation runs on past the window.
    let waiting = say(&mut talk, "Who starts Game 8 for you?");
    let exchanges = 12;
    for index in 0..exchanges {
        let exchange = say(&mut talk, &format!("Question {index}?"));
        let reply = json!({
            "op": "reply",
            "session": &session,
            "exchange_id": exchange,
            "text": format!("Answer {index}."),
        });
        let replied = first(talk.receive(&public, 1, &reply.to_string(), now));
        assert_eq!(replied["status"], "replied", "{replied}");
    }
    let observe = json!({ "op": "observe", "session": &session });
    let observed = first(talk.receive(&public, 1, &observe.to_string(), now));
    let conversation = &observed["view"]["conversation"];
    let texts: Vec<&str> = conversation["transcript"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| message["text"].as_str().unwrap())
        .collect();
    let mut expected = vec!["Who starts Game 8 for you?"];
    let latest: Vec<String> = (0..exchanges)
        .flat_map(|index| [format!("Question {index}?"), format!("Answer {index}.")])
        .collect();
    expected.extend(
        latest[latest.len() - RECENT_TALK..]
            .iter()
            .map(String::as_str),
    );
    assert_eq!(texts, expected, "the pending question and the latest talk");
    let total = 1 + 2 * exchanges;
    assert_eq!(
        talk.record().transcript.len(),
        total,
        "the record keeps it all"
    );
    assert_eq!(
        conversation["earlier_messages"],
        total - expected.len(),
        "the view says what it leaves out"
    );
    // Both clubs' cards by name, and never a hidden one.
    for roster in observed["view"]["game"]["rosters"].as_array().unwrap() {
        assert!(roster.get("hand").is_none() && roster.get("on_deck").is_none());
        let named = roster["dugout"].as_array().unwrap();
        assert!(!named.is_empty(), "Game 7's cards are in the Dugout");
        for card in named.iter().chain(roster["in_play"].as_array().unwrap()) {
            let keys: Vec<&str> = card
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(keys, ["card", "name"], "{card}");
        }
    }
    let pending = conversation["pending_exchanges"].as_array().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["exchange_id"], waiting);
    assert_eq!(pending[0]["text"], "Who starts Game 8 for you?");
}

fn first(answers: Vec<(usize, Value)>) -> Value {
    answers
        .into_iter()
        .find(|(id, _)| *id == 1)
        .map(|(_, value)| value)
        .expect("the request must be answered")
}
