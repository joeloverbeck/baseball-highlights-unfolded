//! A headless tabletop for one seat: the real board and keyboard focus, with image
//! handles for the faces a view draws and no renderer or private art.
use super::{Prints, Session, card_focus::Interaction, controls::Interface};
use baseball_highlights_unfolded::{CardId, Game, Seat};
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyboardFocusLost, KeyboardInput},
    },
    prelude::*,
    window::PrimaryWindow,
};

/// `game` seen by `seat`, with handles for `faces` and the resources and messages
/// that drawing and keyboard focus read, and its primary window. Add the systems
/// under test, and any resource to replace, before the first update.
pub(super) fn tabletop(
    game: Game,
    seat: Seat,
    faces: impl IntoIterator<Item = CardId>,
) -> (App, Entity) {
    let faces = faces
        .into_iter()
        .map(|identity| (identity, Handle::default()))
        .collect();
    let mut app = App::new();
    app.insert_resource(Session { game, seat })
        .insert_resource(Prints { faces, ..default() })
        .init_resource::<Time>()
        .init_resource::<Interface>()
        .init_resource::<Interaction>()
        .add_message::<KeyboardInput>()
        .add_message::<KeyboardFocusLost>();
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    (app, window)
}

/// Press `key_code` in `window`; the next update reads it.
pub(super) fn press(app: &mut App, window: Entity, key_code: KeyCode, logical_key: Key) {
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
