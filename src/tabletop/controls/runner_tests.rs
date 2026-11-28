use super::*;
use crate::tabletop::card_focus::{Interaction, Region};
use baseball_highlights_unfolded::{Action, Decision, Game, Seat::NewYork, Seat::SanFrancisco};
use bevy::input::{
    ButtonState,
    keyboard::{Key, KeyboardFocusLost, KeyboardInput},
};
use std::path::Path;

fn scorebook(path: &Path, seed: u64, plays: [u8; 4]) -> (App, Entity) {
    let mut game = Game::open_game_one(path, Some(seed)).unwrap();
    for seat in [SanFrancisco, NewYork] {
        game.submit(game.observe(seat).submission(Action::KeepSix))
            .unwrap();
    }
    for (serial, seat) in plays
        .into_iter()
        .zip([SanFrancisco, NewYork].into_iter().cycle())
    {
        let view = game.observe(seat);
        let Some(Decision::PlayCard { hand, .. }) = &view.decision else {
            panic!("expected {seat:?} to play starter {serial}");
        };
        let card = hand
            .iter()
            .find(|player| player.card.identity.serial() == serial)
            .unwrap()
            .card;
        game.submit(view.submission(Action::PlayCard { card }))
            .unwrap();
    }
    // The real board creates the rows and footer. Image handles suffice for
    // keyboard dispatch and text assertions, with no renderer or private art.
    let faces = game
        .observe(NewYork)
        .rosters
        .iter()
        .flat_map(|r| &r.in_play)
        .map(|p| (p.card.identity, Handle::default()))
        .collect();
    let mut app = App::new();
    app.insert_resource(Session {
        game,
        seat: NewYork,
    })
    .insert_resource(Prints { faces, ..default() })
    .init_resource::<Time>()
    .init_resource::<Interface>()
    .init_resource::<Interaction>()
    .add_message::<KeyboardInput>()
    .add_message::<KeyboardFocusLost>()
    .add_systems(Update, (draw, card_focus::interact).chain());
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    app.update();
    (app, window)
}

fn row(app: &mut App, base: u8) -> Option<Region> {
    let name = SeatName::Component(format!("runner-base-{base}"));
    let world = app.world_mut();
    world
        .query::<(&Control, &Region)>()
        .iter(world)
        .find_map(|(control, region)| (control.name == name).then_some(*region))
}

fn press(app: &mut App, window: Entity, key_code: KeyCode, logical_key: Key) {
    app.world_mut()
        .write_message(KeyboardInput {
            key_code,
            logical_key,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        })
        .unwrap();
}

#[test]
fn one_update_selects_first_base_and_commits_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("double-play.json");
    let (mut app, window) = scorebook(&path, 7, [4, 60, 10, 56]);
    let before = app.world().resource::<Session>().game.observe(NewYork);
    let first = before.field.as_ref().unwrap().diamonds[0].bases[0].unwrap();
    let target = row(&mut app, 1).unwrap();
    app.world_mut()
        .resource_mut::<Interaction>()
        .focus_accessible(target);

    press(&mut app, window, KeyCode::Enter, Key::Enter);
    press(&mut app, window, KeyCode::Tab, Key::Tab);
    press(&mut app, window, KeyCode::Enter, Key::Enter);
    app.update();

    let after = Game::open_game_one(&path, None).unwrap().observe(NewYork);
    assert_eq!(after.revision, before.revision + 1);
    assert_eq!(
        after.events[before.events.len()],
        Event::RunnersChosen {
            seat: NewYork,
            effect: baseball_highlights_unfolded::RunnerRemoval::DoublePlay,
            removed: [Some(first), None, None],
        }
    );
}

#[test]
fn pick_off_displays_the_limit_on_the_disabled_second_base_row() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, window) = scorebook(&dir.path().join("pick-off.json"), 11, [15, 52, 14, 47]);
    let first = row(&mut app, 1).unwrap();
    app.world_mut()
        .resource_mut::<Interaction>()
        .focus_accessible(first);
    press(&mut app, window, KeyCode::Enter, Key::Enter);
    app.update();
    app.update(); // Draw the new selection.
    assert!(row(&mut app, 2).is_none());
    let world = app.world_mut();
    assert!(
        world
            .query::<&Text>()
            .iter(world)
            .any(|text| text.0 == "Second base  /  Average  /  Limit reached")
    );
}
