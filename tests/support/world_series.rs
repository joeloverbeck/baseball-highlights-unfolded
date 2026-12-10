//! Scripted World Series traces (#300).
//!
//! A trace is a fixed series: a private seed and a script that picks one of the legal
//! options each time a manager must choose. The script is a pure function of what the
//! choosing seat's observation shows, so a save staged at any position resumes the same
//! series. Later tests stage their positions with [`stage`] and a [`Stop`].

use baseball_highlights_unfolded::{
    Game, GameOneEnd, Observation, Seat,
    manager::{ChoiceView, LegalOption},
};
use std::path::Path;

pub const SF: Seat = Seat::SanFrancisco;
pub const NY: Seat = Seat::NewYork;

/// The Expert format's required wins, from the rules rather than the library's
/// `REQUIRED_WINS`, so the traces' checks stay an independent oracle.
pub const REQUIRED_WINS: u8 = 6;

/// Enough manager choices for any eleven-game series; a longer run is a script fault.
const STEP_LIMIT: usize = 4000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Trace {
    pub seed: u64,
    pub script: u64,
}

// Chosen by playing seeds 1 to 27 to the end, each with the script of the same number,
// and keeping the first of each shape. The traces' tests check the rules' invariants.

/// Reaches Game 11 at 5-5, which NY wins. NY leads 4-3 between Games 7 and 8.
pub const ELEVEN_GAMES: Trace = Trace {
    seed: 26,
    script: 26,
};

/// SF takes the series 6-2 in Game 8.
pub const EARLY_END: Trace = Trace { seed: 5, script: 5 };

/// A named position in a trace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stop {
    /// Game `game` has just started, before either opening choice.
    Started { game: u8 },
    /// Game `game`'s final Scorebook, before any choice that follows it.
    Final { game: u8 },
    /// Game `after` and its Buy Round are done and the next game waits to start.
    BetweenGames { after: u8 },
    /// The series is over.
    End,
}

impl Stop {
    pub fn reached(self, observation: &Observation) -> bool {
        let game = observation.standing.map(|standing| standing.game);
        match self {
            // Both opening choices are still pending only when a game has just started.
            Self::Started { game: target } => {
                game == Some(target) && observation.opening_setup == Some([true, true])
            }
            Self::Final { game: target } => {
                // Only a final Scorebook reports a decided game.
                game == Some(target)
                    && matches!(observation.game_one_end, Some(GameOneEnd::Decided { .. }))
            }
            Self::BetweenGames { after } => observation
                .next_game
                .is_some_and(|next| next.standing.game == after + 1),
            Self::End => observation.series_over,
        }
    }
}

/// The option index the script picks: a pure function of the choosing seat's view.
///
/// A Buy Round purchase is as likely as finishing, so the Free Agent Deck lasts the series.
pub fn scripted_index(script: u64, seat: Seat, events: usize, ids: &[&str]) -> usize {
    assert!(
        !ids.is_empty(),
        "the script chooses only among legal options"
    );
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ script;
    let mut mix = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(seat.abbreviation().as_bytes());
    mix(&(events as u64).to_le_bytes());
    for id in ids {
        mix(id.as_bytes());
        mix(b"|");
    }
    // Finish with a splitmix step so nearby inputs spread across options.
    let mut value = hash.wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^= value >> 31;
    if let Some(pass) = ids.iter().position(|id| *id == "pass")
        && ids.len() > 1
    {
        if value.is_multiple_of(2) {
            return pass;
        }
        let others: Vec<usize> = (0..ids.len()).filter(|&index| index != pass).collect();
        return others[((value / 2) % others.len() as u64) as usize];
    }
    (value % ids.len() as u64) as usize
}

/// The seat that chooses next (San Francisco first when both must) and the scripted option.
pub fn next_choice(game: &Game, script: u64) -> Option<(Seat, LegalOption)> {
    [SF, NY].into_iter().find_map(|seat| {
        let observation = game.observe(seat);
        let events = observation.events.len();
        let options = ChoiceView::from_observation(observation).options;
        if options.is_empty() {
            return None;
        }
        let ids: Vec<&str> = options.iter().map(|option| option.id.as_str()).collect();
        let index = scripted_index(script, seat, events, &ids);
        Some((seat, options[index].clone()))
    })
}

/// One manager choice in a trace, with what the chooser saw when it chose.
#[derive(Clone, Debug)]
pub struct Step {
    pub seat: Seat,
    pub id: String,
    /// The game named by the chooser's standing.
    pub game: Option<u8>,
    /// The next game the chooser's view offered, if any.
    pub next_game: Option<u8>,
}

impl Step {
    pub fn new(game: &Game, seat: Seat, option: &LegalOption) -> Self {
        let observation = game.observe(seat);
        Self {
            seat,
            id: option.id.clone(),
            game: observation.standing.map(|standing| standing.game),
            next_game: observation.next_game.map(|next| next.standing.game),
        }
    }
}

/// Plays the script directly against the series, with no manager wire or chat, until `stop`.
pub fn play_direct(game: &mut Game, script: u64, stop: Stop) -> Vec<Step> {
    let mut steps = Vec::new();
    while !stop.reached(&game.observe(SF)) {
        assert!(steps.len() < STEP_LIMIT, "the script must end the series");
        let (seat, option) =
            next_choice(game, script).unwrap_or_else(|| panic!("no choice before {stop:?}"));
        steps.push(Step::new(game, seat, &option));
        game.submit(game.observe(seat).submission(option.action))
            .unwrap_or_else(|error| panic!("scripted {} for {seat:?}: {error}", option.id));
    }
    steps
}

/// Creates the trace's series at an unused `path` and plays it to `stop`.
/// The save at `path` is then the staged position.
pub fn stage(path: &Path, trace: Trace, stop: Stop) -> Game {
    let mut game = Game::open_game_one(path, Some(trace.seed)).expect("fresh series save");
    assert!(
        game.created_on_open(),
        "stage a trace only at an unused path"
    );
    play_direct(&mut game, trace.script, stop);
    game
}
