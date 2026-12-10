use super::super::{Game, Observation, ResponseSource, StartingSetup};
use super::{Action, Card, Event, Phase, Position};
use crate::{Hit, HitBox, Refusal, Runner, RunnerSpeed, Seat};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::series) enum Fixture {
    DepletedLineup,
    RulebookExample,
}

impl Fixture {
    pub(in crate::series) fn position(self, seed: u64) -> Position {
        let mut position = Position::new_game_one(seed);
        position.phase = Phase::MiniGame {
            pending: [false; 2],
        };
        match self {
            Self::DepletedLineup => {
                let sf = &mut position.clubs[0];
                sf.dugout.append(&mut sf.lineup);
            }
            Self::RulebookExample => {
                for (team, players) in [(0, &[111, 98, 82, 87][..]), (1, &[67, 96, 100][..])] {
                    for (slot, &serial) in players.iter().enumerate() {
                        let is_player = |card: &Card| card.identity.serial() == serial;
                        let in_row = |slot: &Option<Card>| slot.as_ref().is_some_and(is_player);
                        let player = if let Some(index) = position.row.iter().position(in_row) {
                            std::mem::replace(
                                &mut position.row[index],
                                position.free_agent_deck.pop(),
                            )
                            .unwrap()
                        } else {
                            let index =
                                position.free_agent_deck.iter().position(is_player).unwrap();
                            position.free_agent_deck.remove(index)
                        };
                        let club = &mut position.clubs[team];
                        club.minor_leagues
                            .push(std::mem::replace(&mut club.hand[slot], player));
                    }
                    let club = &mut position.clubs[team];
                    let mut random = super::recycle_stream(None, seed);
                    club.arrange_opening(Action::SetOnDeck { card: club.hand[3] }, &mut random)
                        .unwrap();
                }
            }
        }
        position
    }

    fn open(self, path: &Path) -> Game {
        Game::open_position(path, StartingSetup::PinchHit { fixture: self }, Some(0)).unwrap()
    }
}

fn hand(view: &Observation, serial: u8) -> Card {
    view.rosters[view.seat.index()]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap()
}

fn submit(game: &mut Game, seat: Seat, action: Action) {
    game.submit(game.observe(seat).submission(action)).unwrap();
}

#[test]
fn blind_pinch_hit_recycles_before_discarding_and_replays_the_exact_piles() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("depleted.json");
    let fixture = Fixture::DepletedLineup;
    let mut game = fixture.open(&path);
    let before = game.observe(SF);
    let before_bytes = fs::read(&path).unwrap();
    let outgoing = hand(&before, 14);
    let source = ResponseSource::Lineup;
    assert_eq!(before.rosters[0].lineup, 0);
    assert_eq!(before.rosters[0].dugout.len(), 9);
    for action in [
        Action::PinchHit {
            card: outgoing,
            source: ResponseSource::OnDeck,
        },
        Action::PinchHit {
            card: hand(&before, 9),
            source,
        },
    ] {
        assert_eq!(
            game.submit(before.submission(action)),
            Err(Refusal::PinchHitUnavailable)
        );
    }
    assert_eq!(fs::read(&path).unwrap(), before_bytes);
    submit(
        &mut game,
        SF,
        Action::PinchHit {
            card: outgoing,
            source,
        },
    );
    let bytes = fs::read(&path).unwrap();
    let (_, saved) = unfolded_record_replacement::save::unseal(&bytes).unwrap();
    let lineup =
        serde_json::from_value::<Vec<Card>>(saved["position"]["clubs"][0]["lineup"].clone())
            .unwrap();
    // The private seed fixes this shuffle of the nine pre-existing Dugout players.
    let original = |serial| {
        before.rosters[0]
            .dugout
            .iter()
            .find(|p| p.card.identity.serial() == serial)
            .unwrap()
            .card
    };
    assert_eq!(lineup, [6, 12, 4, 10, 5, 7, 8, 11].map(original));
    let incoming = original(1);
    let after = game.observe(NY);
    assert_eq!(after.rosters[0].lineup, 8);
    assert_eq!(
        after.rosters[0]
            .dugout
            .iter()
            .map(|p| p.card)
            .collect::<Vec<_>>(),
        [outgoing]
    );
    assert_eq!(
        after.rosters[0]
            .in_play
            .iter()
            .map(|p| p.card)
            .collect::<Vec<_>>(),
        [incoming]
    );
    assert_eq!(after.rosters[0].active, 15);
    assert_eq!(after.rosters[0].hand, None);
    assert_eq!(
        after.events[1],
        Event::PinchHit {
            seat: SF,
            outgoing,
            source,
            recycled: 9
        }
    );
    assert_eq!(
        after.events[2],
        Event::CardPlayed {
            seat: SF,
            card: incoming
        }
    );
    for viewer in [SF, NY] {
        let json = serde_json::to_string(&game.observe(viewer)).unwrap();
        for card in &lineup {
            assert!(!json.contains(&card.identity.to_string()));
        }
    }
    drop(game);
    assert_eq!(fixture.open(&path).observe(NY), after);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let recovered = Game::recover_position(
        &path,
        &dir.path().join("previous.json"),
        StartingSetup::PinchHit { fixture },
    )
    .unwrap();
    assert_eq!(recovered.observe(SF), before);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

fn assert_field(
    game: &Game,
    score: [u16; 2],
    bases: [[Option<Runner>; 3]; 2],
    card: Card,
    hits: &[Hit],
    speed: RunnerSpeed,
) {
    let view = game.observe(SF).field.unwrap();
    assert_eq!(view.diamonds.map(|diamond| diamond.score), score);
    assert_eq!(view.diamonds.map(|diamond| diamond.bases), bases);
    assert_eq!(view.threatened.len(), hits.len());
    for (index, (threat, &hit)) in view.threatened.iter().zip(hits).enumerate() {
        assert_eq!(
            threat.target,
            HitBox {
                card,
                number: index as u8 + 1
            }
        );
        assert_eq!(threat.hit, hit);
        assert_eq!(threat.batter, Runner { card, speed });
    }
}

#[test]
fn rulebook_pages_ten_and_eleven_settle_the_six_plays_in_printed_order() {
    use Hit::{Double, HomeRun, Single};
    use RunnerSpeed::{Average, Fast, Slow};
    let dir = tempfile::tempdir().unwrap();
    let mut game = Fixture::RulebookExample.open(&dir.path().join("rulebook.json"));
    let sf = game.observe(SF);
    let ny = game.observe(NY);
    let turtlebot = hand(&sf, 111);
    let maris = hand(&ny, 67);
    let bat_90 = hand(&sf, 98);
    let seaver = sf.rosters[0].on_deck.unwrap();
    let wiffle = hand(&ny, 96);
    let mcgwire = hand(&sf, 82);
    let big_mo = hand(&ny, 100);
    assert_eq!(seaver.identity.serial(), 87);
    let turtle_on_base = Some(Runner {
        card: turtlebot,
        speed: Average,
    });
    let seaver_on_base = Some(Runner {
        card: seaver,
        speed: Average,
    });
    let wiffle_on_base = Some(Runner {
        card: wiffle,
        speed: Slow,
    });
    let empty = [None; 3];

    submit(&mut game, SF, Action::PlayCard { card: turtlebot });
    assert_field(
        &game,
        [0, 0],
        [empty; 2],
        turtlebot,
        &[Single, Single],
        Average,
    );
    submit(&mut game, NY, Action::PlayCard { card: maris });
    let target = HitBox {
        card: turtlebot,
        number: 1,
    };
    submit(&mut game, NY, Action::CancelHit { target });
    let events = game.observe(SF).events;
    assert!(matches!(events[4], Event::GloveCancelled { threat, .. } if threat.target == target));
    assert!(
        matches!(events[5], Event::HitResolved { threat, runs: 0, .. } if threat.target.number == 2)
    );
    assert_field(
        &game,
        [0, 0],
        [[turtle_on_base, None, None], empty],
        maris,
        &[Single, HomeRun],
        Average,
    );

    submit(
        &mut game,
        SF,
        Action::PinchHit {
            card: bat_90,
            source: ResponseSource::OnDeck,
        },
    );
    let after_ph = game.observe(SF);
    assert_eq!(after_ph.rosters[0].dugout[0].card, bat_90);
    assert_eq!(after_ph.rosters[0].in_play[1].card, seaver);
    assert_eq!(after_ph.rosters[0].on_deck, None);
    assert_eq!(
        &after_ph.events[8..],
        [
            Event::CardPlayed {
                seat: SF,
                card: seaver
            },
            Event::FastballCancelled { seat: SF },
            Event::ThreatsPlaced {
                seat: SF,
                card: seaver,
                count: 1
            }
        ]
    );
    assert_field(
        &game,
        [0, 0],
        [[turtle_on_base, None, None], empty],
        seaver,
        &[Single],
        Average,
    );

    submit(&mut game, NY, Action::PlayCard { card: wiffle });
    let sf_bases = [seaver_on_base, turtle_on_base, None];
    assert_field(
        &game,
        [0, 0],
        [sf_bases, empty],
        wiffle,
        &[Single, Single, Single],
        Slow,
    );
    submit(&mut game, SF, Action::PlayCard { card: mcgwire });
    let target = HitBox {
        card: wiffle,
        number: 1,
    };
    submit(&mut game, SF, Action::CancelHit { target });
    let events = game.observe(NY).events;
    assert!(matches!(events[15], Event::GloveCancelled { threat, .. } if threat.target == target));
    assert!(
        matches!(events[16], Event::HitResolved { threat, runs: 0, .. } if threat.target.number == 2)
    );
    assert!(
        matches!(events[17], Event::HitResolved { threat, runs: 0, .. } if threat.target.number == 3)
    );
    let ny_bases = [wiffle_on_base, wiffle_on_base, None];
    assert_field(
        &game,
        [0, 0],
        [sf_bases, ny_bases],
        mcgwire,
        &[Single, Double],
        Fast,
    );
    submit(&mut game, NY, Action::PlayCard { card: big_mo });
    let events = game.observe(SF).events;
    assert!(matches!(
        events[20..],
        [
            Event::HitResolved { runs: 1, .. },
            Event::HitResolved { runs: 2, .. },
            Event::ThreatsPlaced { count: 2, .. }
        ]
    ));
    assert_field(
        &game,
        [3, 0],
        [
            [
                None,
                Some(Runner {
                    card: mcgwire,
                    speed: Fast,
                }),
                None,
            ],
            ny_bases,
        ],
        big_mo,
        &[Single, Single],
        Slow,
    );
}
