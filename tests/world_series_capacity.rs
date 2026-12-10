//! Capacity and write-time witness for the longest World Series (#304).
//!
//! Modelled on Arkham's terminal-defeat save capacity test: the actual eleven-game trace
//! plays through legal scripted choices to its terminal position, and every write, reopen
//! and opposing-manager view on the way is measured against its limit. The script is a
//! storage witness, not a strategy oracle.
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
    Event, Game, Refusal, Seat, Submission,
    manager::{
        ChoiceHost, ChoiceView, CompanionStore, LONGEST_MESSAGE, ManagerBinding, PublicSnapshot,
        Table, TalkHost, companion_path,
    },
};
use serde_json::{Value, json};
use std::{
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
/// the manager gets a 2,000-character preview and a file it must read, every turn.
const CHOICE_VIEW_LIMIT: usize = 30_000;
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

fn first(answers: Vec<(usize, Value)>) -> Value {
    answers
        .into_iter()
        .find(|(id, _)| *id == 1)
        .map(|(_, value)| value)
        .expect("the request must be answered")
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

/// Both clubs' choice hosts (either may be the opposing manager), and the Press Box.
struct Wire {
    table: TestTable,
    choice: [ChoiceHost<usize>; 2],
    players: [String; 2],
    talk: TalkHost<usize>,
    session: String,
}

impl Wire {
    fn open(game: Game, store: CompanionStore) -> Self {
        let mut wire = Self {
            table: TestTable { game },
            choice: [ChoiceHost::new(SF), ChoiceHost::new(NY)],
            players: Default::default(),
            talk: TalkHost::new(store),
            session: String::new(),
        };
        for (index, seat) in [SF, NY].into_iter().enumerate() {
            let joined = wire.send_choice(index, json!({ "op": "join", "club": club_wire(seat) }));
            assert_eq!(joined["status"], "joined", "{joined}");
            wire.players[index] = joined["player"].as_str().unwrap().to_owned();
        }
        let joined = wire.send_talk(json!({ "op": "join" }));
        assert_eq!(joined["status"], "joined", "{joined}");
        wire.session = joined["session"].as_str().unwrap().to_owned();
        wire
    }

    fn send_choice(&mut self, index: usize, request: Value) -> Value {
        first(self.choice[index].receive(&mut self.table, 1, &request.to_string(), Instant::now()))
    }

    fn send_talk(&mut self, request: Value) -> Value {
        let public = PublicSnapshot::from_game(&self.table.game);
        first(
            self.talk
                .receive(&public, 1, &request.to_string(), Instant::now()),
        )
    }

    /// The answer line each club's Choice role reads when it observes, in characters.
    fn choice_views(&mut self) -> [usize; 2] {
        [0, 1].map(|index| {
            let player = self.players[index].clone();
            let observed = self.send_choice(index, json!({ "op": "observe", "player": player }));
            assert_eq!(observed["status"], "observed", "{observed}");
            observed.to_string().chars().count()
        })
    }

    /// One game's Press Box traffic; returns the slowest record write.
    fn talk_through(&mut self, game: u8) -> Duration {
        let mut slowest = Duration::ZERO;
        for index in 0..PROMPTS_PER_GAME {
            let public = PublicSnapshot::from_game(&self.table.game);
            let start = Instant::now();
            let (exchange, _) = self
                .talk
                .human_say(
                    &public,
                    &longest_message("Human", game, index),
                    Instant::now(),
                )
                .unwrap();
            slowest = slowest.max(start.elapsed());
            let start = Instant::now();
            let replied = self.send_talk(json!({
                "op": "reply",
                "session": &self.session,
                "exchange_id": exchange,
                "text": longest_message("Manager", game, index),
            }));
            slowest = slowest.max(start.elapsed());
            assert_eq!(replied["status"], "replied", "{replied}");
        }
        for index in 0..REMARKS_PER_GAME {
            let start = Instant::now();
            let remarked = self.send_talk(json!({
                "op": "remark",
                "session": &self.session,
                "remark_id": format!("game-{game}-{index}"),
                "text": longest_message("Remark", game, index),
            }));
            slowest = slowest.max(start.elapsed());
            assert_eq!(remarked["status"], "remarked", "{remarked}");
        }
        slowest
    }
}

/// Reopens the save and the Press Box record at the current position, as a returning
/// player would, and returns how long the save took to admit by replay.
fn reopen(wire: &Wire, path: &Path, comp_path: &Path, binding: &ManagerBinding) -> Duration {
    let before = [SF, NY].map(|seat| wire.table.game.observe(seat));
    let start = Instant::now();
    let reopened = Game::open_game_one(path, None).expect("the save reopens");
    let elapsed = start.elapsed();
    assert_eq!([SF, NY].map(|seat| reopened.observe(seat)), before);
    let store = CompanionStore::open(comp_path, &before[0].series, binding.clone())
        .expect("the Press Box record reopens");
    assert_eq!(store.record(), wire.talk.record());
    elapsed
}

#[derive(Default, Debug)]
struct GameMeasure {
    choice_view: usize,
    slowest_write: Duration,
    slowest_talk_write: Duration,
}

/// The longest series stays within its save, Press Box record and Choice view limits,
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
        // The Choice role is served a view until the series ends; then it is told so.
        if !view.series_over {
            let views = wire.choice_views();
            let measure = &mut games[usize::from(game) - 1];
            measure.choice_view = measure.choice_view.max(views[0]).max(views[1]);
        }
        if (Stop::Final { game }).reached(&view) && talked < game {
            talked = game;
            let slowest = wire.talk_through(game);
            let measure = &mut games[usize::from(game) - 1];
            measure.slowest_talk_write = measure.slowest_talk_write.max(slowest);
            reopens.push(reopen(&wire, &path, &comp_path, &binding));
        }
        // The deciding game's final is the end of the series.
        if Stop::End.reached(&view) {
            break;
        }
        let (seat, option) =
            next_choice(&wire.table.game, ELEVEN_GAMES.script).expect("a choice before the end");
        let submission = wire.table.game.observe(seat).submission(option.action);
        let start = Instant::now();
        wire.table
            .game
            .submit(submission)
            .unwrap_or_else(|error| panic!("{} for {seat:?}: {error}", option.id));
        let elapsed = start.elapsed();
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
    reopens.push(reopen(&wire, &path, &comp_path, &binding));
    let save = fs::metadata(&path).unwrap().len();
    let previous = fs::metadata(previous_path(&path)).unwrap().len();
    let record = fs::metadata(&comp_path).unwrap().len();
    let talk_view = {
        let session = wire.session.clone();
        let observed = wire.send_talk(json!({ "op": "observe", "session": session }));
        assert_eq!(observed["status"], "observed", "{observed}");
        observed.to_string().chars().count()
    };

    let widest_view = games.iter().map(|game| game.choice_view).max().unwrap();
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
    eprintln!("widest Choice answer: {widest_view} characters (limit {CHOICE_VIEW_LIMIT})");
    eprintln!("Talk observe answer at the end: {talk_view} characters (not bounded here)");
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
    assert!(
        widest_view < CHOICE_VIEW_LIMIT,
        "widest Choice answer {widest_view} characters"
    );
    for (what, slowest) in [
        ("save write", slowest_write),
        ("Press Box write", slowest_talk),
        ("reopen", slowest_reopen),
    ] {
        assert!(slowest < WRITE_BOUND, "slowest {what} took {slowest:?}");
    }
}

/// What the Choice view keeps of the series: every game's result and the standing, with
/// the play-by-play of the current game led in by the last game's final and Buy Round.
fn assert_choice_view_bound(game: &Game, played: usize) {
    for seat in [SF, NY] {
        let observation = game.observe(seat);
        let view = ChoiceView::for_game(game, seat);
        assert_eq!(view.public.results, observation.results, "every result");
        assert_eq!(view.public.results.len(), played);
        assert_eq!(view.public.standing, observation.standing, "the standing");
        let events = &view.public.events;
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
        let current = view.public.standing.unwrap();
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
            continue;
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
}

#[test]
fn choice_view_sends_the_current_game_with_every_result_and_the_standing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("series.json");
    let mut game = stage(&path, ELEVEN_GAMES, Stop::Started { game: 1 });
    assert_choice_view_bound(&game, 0);
    play_direct(&mut game, ELEVEN_GAMES.script, Stop::Final { game: 1 });
    assert_choice_view_bound(&game, 1);
    play_direct(
        &mut game,
        ELEVEN_GAMES.script,
        Stop::BetweenGames { after: 7 },
    );
    assert_choice_view_bound(&game, 7);
    play_direct(&mut game, ELEVEN_GAMES.script, Stop::Started { game: 11 });
    assert_choice_view_bound(&game, 10);
    assert_eq!(game.observe(SF).standing.unwrap().wins, [5, 5]);
}
