use super::*;
use crate::tabletop::{Prints, controls::draw};
use baseball_highlights_unfolded::{Game, Seat::SanFrancisco};
use bevy::input::ButtonState;
use std::{fs, path::Path};

/// The seed-2 opening drawn for SF with a hand card selected and the Buy Row
/// open. Image handles suffice for keyboard dispatch, with no renderer or art.
fn opening_buy_row(path: &Path) -> (App, Entity) {
    let game = Game::open_game_one(path, Some(2)).unwrap();
    let view = game.observe(SanFrancisco);
    let hand = view.rosters[0].hand.clone().unwrap();
    let faces = hand
        .iter()
        .map(|card| card.identity)
        .chain(view.offers.iter().map(|offer| offer.player.card.identity))
        .map(|identity| (identity, Handle::default()))
        .collect();
    let selected = Target::new(&view, Source::Hand(0, hand[0]));
    let mut app = App::new();
    app.insert_resource(Session {
        game,
        seat: SanFrancisco,
    })
    .insert_resource(Prints { faces, ..default() })
    .insert_resource(Interface {
        opening_card: Some(selected),
        selection: Some(Selection::BuyRow),
        ..default()
    })
    .init_resource::<Time>()
    .init_resource::<Interaction>()
    .add_message::<KeyboardInput>()
    .add_message::<KeyboardFocusLost>()
    .add_systems(Update, (draw, interact).chain());
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    app.update();
    (app, window)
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
    app.update();
}

fn help(app: &App) -> Option<Source> {
    app.world()
        .resource::<Interaction>()
        .visible()
        .map(|target| target.source)
}

fn offer_slot(source: Option<Source>) -> Option<u8> {
    match source {
        Some(Source::Offer(slot, _)) => Some(slot),
        _ => None,
    }
}

#[test]
fn escape_dismisses_buy_row_help_before_returning_to_the_hand() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("opening.json");
    let (mut app, window) = opening_buy_row(&path);
    let saved = fs::read(&path).unwrap();
    let selected = app.world().resource::<Interface>().opening_card;
    let buy_row =
        |app: &App| app.world().resource::<Interface>().selection == Some(Selection::BuyRow);

    press(&mut app, window, KeyCode::Tab, Key::Tab);
    assert_eq!(offer_slot(help(&app)), Some(1), "Tab shows slot 1's help");

    press(&mut app, window, KeyCode::Escape, Key::Escape);
    assert!(buy_row(&app), "Escape on help keeps the Buy Row open");
    assert_eq!(help(&app), None, "Escape dismisses the help");
    for _ in 0..3 {
        app.world_mut().resource_mut::<Time>().advance_by(DWELL);
        app.update();
    }
    assert_eq!(help(&app), None, "Idle focus keeps the help dismissed");

    press(&mut app, window, KeyCode::Tab, Key::Tab);
    assert_eq!(
        offer_slot(help(&app)),
        Some(2),
        "Tab shows the next offer's help"
    );
    press(&mut app, window, KeyCode::Escape, Key::Escape);
    assert!(buy_row(&app));
    assert_eq!(help(&app), None);

    press(&mut app, window, KeyCode::Escape, Key::Escape);
    let ui = app.world().resource::<Interface>();
    assert!(
        ui.selection.is_none(),
        "Escape without help returns to the hand"
    );
    assert_eq!(ui.opening_card, selected, "The hand selection is kept");
    let session = app.world().resource::<Session>();
    assert!(matches!(
        session.game.observe(SanFrancisco).decision,
        Some(baseball_highlights_unfolded::Decision::ArrangeOpening { .. })
    ));
    assert_eq!(
        fs::read(&path).unwrap(),
        saved,
        "Inspection keeps the save bytes"
    );
}
