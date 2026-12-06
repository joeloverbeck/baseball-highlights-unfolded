use baseball_highlights_unfolded::{
    Action, Card, Decision, Game, ResponseSource, Seat, current_game_events,
};
use std::path::Path;

pub(crate) const SF: Seat = Seat::SanFrancisco;
pub(crate) const NY: Seat = Seat::NewYork;

pub(crate) fn held_card(game: &Game, seat: Seat, serial: u8) -> Card {
    let idx = usize::from(seat == NY);
    game.observe(seat).rosters[idx]
        .hand
        .as_ref()
        .expect("viewer sees own hand")
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap_or_else(|| panic!("expected serial {serial} in {seat:?} hand"))
}

pub(crate) fn submit(game: &mut Game, seat: Seat, action: Action) {
    game.submit(game.observe(seat).submission(action))
        .expect("audited Seed 61 action is legal");
}

/// Reach Seed 61 Game 1 regulation opening position:
/// NY is Home, SF is Visitor; SF sets ST-011 On Deck, NY chooses KeepSix.
/// Regulation starts with SF acting first (Turn 1), carrying a real private On Deck card
/// (ST-011) alongside private hands and hidden draw orders.
pub(crate) fn open_regulation_sf_to_act(path: &Path) -> (Game, Card) {
    let mut game = Game::open_game_one(path, Some(61)).expect("open Seed 61 Game 1");
    let sf_on_deck = held_card(&game, SF, 11);
    submit(&mut game, SF, Action::SetOnDeck { card: sf_on_deck });
    submit(&mut game, NY, Action::KeepSix);
    (game, sf_on_deck)
}

/// Reach Seed 61 Game 1 regulation Turn 1 after SF plays ST-005 (NY to act, SF still holds
/// private On Deck ST-011 and private hand).
#[allow(dead_code)]
pub(crate) fn open_regulation_ny_to_act(path: &Path) -> (Game, Card) {
    let (mut game, sf_on_deck) = open_regulation_sf_to_act(path);
    let sf_opener = held_card(&game, SF, 5);
    submit(&mut game, SF, Action::PlayCard { card: sf_opener });
    (game, sf_on_deck)
}

/// Reach Seed 61 Game 1 extra innings right after Visitor Save is declined, before either
/// club seals its face-down extra card.
#[allow(dead_code)]
fn open_tied_visitor_save(path: &Path) -> Game {
    let (mut game, _sf_on_deck) = open_regulation_sf_to_act(path);
    for (sf_serial, ny_serial) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf_serial), (NY, ny_serial)] {
            let card = held_card(&game, seat, serial);
            submit(&mut game, seat, Action::PlayCard { card });
            let view = game.observe(seat);
            let follow_up = match &view.decision {
                Some(Decision::Glove { targets }) => Some(Action::CancelHit {
                    target: targets[0].target,
                }),
                Some(Decision::RemoveRunners { .. }) => {
                    Some(Action::RemoveRunners { bases: [false; 3] })
                }
                _ => None,
            };
            if let Some(action) = follow_up {
                submit(&mut game, seat, action);
            }
        }
    }
    game
}

#[allow(dead_code)]
fn open_extra_inning_unsealed(path: &Path) -> Game {
    let mut game = open_tied_visitor_save(path);
    submit(&mut game, SF, Action::DeclineVisitorSave);
    game
}

/// Reach Seed 61 Game 1 extra innings after SF takes Visitor Save (`Draw from Lineup`),
/// staying tied 2-2 with SF still holding ST-011 On Deck and both clubs holding 3-card
/// extra hands (SF includes ST-015, NY includes ST-059 -> NY 6-4 SF on joint reveal).
#[allow(dead_code)]
pub(crate) fn open_extra_inning_after_lineup_save(path: &Path) -> Game {
    let mut game = open_tied_visitor_save(path);
    submit(
        &mut game,
        SF,
        Action::PlayVisitorSave {
            source: ResponseSource::Lineup,
        },
    );
    game
}

/// Reach Seed 61 Game 1 extra innings where SF has sealed one face-down extra card
/// and NY has not yet committed (so SF's sealed card MUST stay hidden from NY and talk).
/// Returns `(game, sf_sealed_card, current_game_events_before_seal)`.
#[allow(dead_code)]
pub(crate) fn open_extra_inning_sf_sealed(path: &Path) -> (Game, Card, usize) {
    let mut game = open_extra_inning_unsealed(path);
    let current_events_before_seal = current_game_events(&game.observe(NY).events).len();
    let sf_extra_hand = game.observe(SF).rosters[0]
        .hand
        .clone()
        .expect("SF sees extra hand");
    let sf_sealed = sf_extra_hand[0];
    submit(&mut game, SF, Action::PlayCard { card: sf_sealed });
    (game, sf_sealed, current_events_before_seal)
}

/// Reach Seed 61 Game 1 extra innings where NY has sealed one face-down extra card
/// and SF has not yet committed (so NY's sealed card MUST stay hidden from SF and talk).
/// Returns `(game, ny_sealed_card, current_game_events_before_seal)`.
#[allow(dead_code)]
pub(crate) fn open_extra_inning_ny_sealed(path: &Path) -> (Game, Card, usize) {
    let mut game = open_extra_inning_unsealed(path);
    let current_events_before_seal = current_game_events(&game.observe(SF).events).len();
    let ny_extra_hand = game.observe(NY).rosters[1]
        .hand
        .clone()
        .expect("NY sees extra hand");
    let ny_sealed = ny_extra_hand[0];
    submit(&mut game, NY, Action::PlayCard { card: ny_sealed });
    (game, ny_sealed, current_events_before_seal)
}
