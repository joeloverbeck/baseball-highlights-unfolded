use super::*;
use crate::tabletop::{
    card_focus::{self, Interaction, Source},
    controls::{self, Control, Input},
};
use baseball_highlights_unfolded::{
    Action, Decision, Seat::NewYork as NY, Seat::SanFrancisco as SF,
};
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyboardFocusLost, KeyboardInput},
    },
    window::PrimaryWindow,
};
use std::{fs, path::Path};

fn held(view: &Observation, serial: u8) -> Card {
    view.rosters
        .iter()
        .find_map(|club| club.hand.as_ref())
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap()
}

fn play(game: &mut Game, seat: Seat, serial: u8, source: Option<ResponseSource>) {
    let view = game.observe(seat);
    let card = held(&view, serial);
    let action = match source {
        None => Action::PlayCard { card },
        Some(source) => Action::PinchHit { card, source },
    };
    game.submit(view.submission(action)).unwrap();
}

fn before_extra_refill(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let visitor = game.observe(SF);
    game.submit(visitor.submission(Action::SetOnDeck {
        card: held(&visitor, 11),
    }))
    .unwrap();
    game.submit(game.observe(NY).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            play(&mut game, seat, serial, None);
            let view = game.observe(seat);
            let action = match &view.decision {
                Some(Decision::Glove { targets }) => Action::CancelHit {
                    target: targets[0].target,
                },
                Some(Decision::RemoveRunners { .. }) => Action::RemoveRunners { bases: [false; 3] },
                _ => continue,
            };
            game.submit(view.submission(action)).unwrap();
        }
    }
    game.submit(game.observe(SF).submission(Action::DeclineVisitorSave))
        .unwrap();
    play(&mut game, SF, 15, None);
    play(&mut game, NY, 59, Some(ResponseSource::Lineup));
    game.submit(game.observe(NY).submission(Action::RemoveRunners {
        bases: [false, true, false],
    }))
    .unwrap();
    for (sf, ny) in [(9, 57), (13, 51), (8, 55), (14, 49)] {
        play(
            &mut game,
            SF,
            sf,
            (sf == 14).then_some(ResponseSource::Lineup),
        );
        play(&mut game, NY, ny, None);
    }
    play(&mut game, SF, 1, None);
    game
}

#[test]
fn both_seats_can_select_the_new_private_hand_during_recycle() {
    let dir = tempfile::tempdir().unwrap();
    for (seat, serial) in [(SF, 6), (NY, 59)] {
        let path = dir.path().join(format!("{}.json", seat.abbreviation()));
        let mut game = before_extra_refill(&path);
        let playback = Playback::new(&game, seat);
        play(&mut game, NY, 58, Some(ResponseSource::Lineup));
        let view = game.observe(seat);
        let card = held(&view, serial);
        let bytes = fs::read(&path).unwrap();
        // The real board needs handles for the private hand and last public pair.
        let faces = view
            .rosters
            .iter()
            .filter_map(|club| club.hand.as_ref())
            .flatten()
            .copied()
            .chain(
                view.events
                    .iter()
                    .rev()
                    .find_map(|event| match event {
                        Event::ExtraPairRevealed { cards } => Some(*cards),
                        _ => None,
                    })
                    .unwrap(),
            )
            .map(|card| (card.identity, Handle::default()))
            .collect();
        let mut app = App::new();
        app.insert_resource(Session { game, seat })
            .insert_resource(Prints { faces, ..default() })
            .insert_resource(playback)
            .init_resource::<Time>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Interface>()
            .init_resource::<Interaction>()
            .add_message::<ActionRequest>()
            .add_message::<KeyboardInput>()
            .add_message::<KeyboardFocusLost>()
            .add_systems(
                Update,
                (advance, controls::draw, card_focus::interact).chain(),
            );
        let window = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        app.update();
        assert_eq!(app.world().resource::<Playback>().title(), Some(EXTRA_DRAW));
        let world = app.world_mut();
        let region = world
            .query::<&Control>()
            .iter(world)
            .find_map(|control| match control.input {
                Input::SelectOpeningCard(region)
                    if matches!(region.target.source, Source::Hand(_, held) if held == card) => Some(region),
                _ => None,
            })
            .expect("the recycled hand offers a selectable face during motion");
        world.resource_mut::<Interaction>().focus_accessible(region);
        world.write_message(KeyboardInput {
            key_code: KeyCode::Enter,
            logical_key: Key::Enter,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        });
        app.update();
        assert_eq!(
            app.world().resource::<Interface>().opening_card,
            Some(region.target)
        );
        app.update();
        assert!(app.world().resource::<Playback>().title().is_none());
        let world = app.world_mut();
        assert!(world.query::<&Control>().iter(world).any(|control| {
            matches!(&control.input, Input::Submit(choice) if choice.action == Action::PlayCard { card })
        }));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn joint_reveal_recycles_blind_pinch_hit_before_refilling_the_hand() {
    let dir = tempfile::tempdir().unwrap();
    let game = Game::open_game_one(dir.path().join("playback.json"), Some(61)).unwrap();
    let sf = game.observe(SF);
    let ny = game.observe(NY);
    let pinch_hit = Event::PinchHit {
        seat: SF,
        source: ResponseSource::Lineup,
        outgoing: sf.rosters[0].hand.as_ref().unwrap()[0],
        recycled: 2,
    };
    assert!(extra_draws(&sf, &[pinch_hit]).is_none());

    // Exercise the presentation boundary for a revision containing both draws.
    let events = [
        pinch_hit,
        Event::ExtraPairRevealed {
            cards: [
                sf.rosters[0].hand.as_ref().unwrap()[1],
                ny.rosters[1].hand.as_ref().unwrap()[0],
            ],
        },
        Event::ExtraLineupRecycled {
            seat: SF,
            from: ExtraRecycleSource::PlayedExtraCards,
            count: 6,
            drawn: 1,
        },
    ];
    for view in [&sf, &ny] {
        let sequence = extra_draws(view, &events).expect("the joint reveal starts the shuffle");
        let labels = sequence
            .beats
            .phases()
            .map(|(beat, _)| beat.label.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            [
                "SF Dugout to Lineup / 2",
                "SF Lineup 2",
                "SF Lineup 1 / Draw one",
                "SF Lineup 0 / Draw one",
                "SF played extras to Lineup / 6",
                "SF Lineup 6",
                "SF Lineup 5 / Draw one",
                "SF Lineup 4 / Draw one",
            ]
        );
    }
}
