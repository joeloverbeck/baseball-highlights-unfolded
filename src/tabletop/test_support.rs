//! A headless tabletop for one seat: the real board and keyboard focus, with image
//! handles for the faces a view draws and no renderer or private art.
use super::{Prints, Session, card_focus::Interaction, controls::Interface};
use baseball_highlights_unfolded::{CardId, Game, Seat};
use bevy::{
    camera::{ComputedCameraValues, RenderTargetInfo},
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
    let interface = Interface::opening(&game.observe(seat));
    let mut app = App::new();
    app.insert_resource(Session { game, seat })
        .insert_resource(Prints { faces, ..default() })
        .init_resource::<Time>()
        .insert_resource(interface)
        .init_resource::<Interaction>()
        .add_message::<KeyboardInput>()
        .add_message::<KeyboardFocusLost>();
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    (app, window)
}

/// The last Free Agent review after New York bought Peewee Rizzuto (slot 2, refilled by
/// the last Free Agent) and Frankie Foxx (slot 5, left empty) and passed. San Francisco,
/// with $6, buys next.
pub(super) fn last_free_agent_slot_emptied(path: &std::path::Path) -> Game {
    use baseball_highlights_unfolded::{Action, BuyRoundFixture, Decision};

    let mut game = Game::open_buy_round_fixture(path, BuyRoundFixture::LastFreeAgent).unwrap();
    let submit = |game: &mut Game, seat: Seat, action: Action| {
        game.submit(game.observe(seat).submission(action)).unwrap();
    };
    let first = Seat::NewYork;
    submit(&mut game, Seat::SanFrancisco, Action::ChooseOrder { first });
    for slot in [2, 5] {
        let offer = game.observe(first).offers[usize::from(slot - 1)].clone();
        let card = offer.expect("the bought slot holds an offer").player.card;
        submit(&mut game, first, Action::Sign { slot, card });
        let Some(Decision::Demote { eligible }) = game.observe(first).decision else {
            panic!("a signing owes a demotion");
        };
        submit(&mut game, first, Action::Demote { card: eligible[0] });
    }
    submit(&mut game, first, Action::Pass);
    game
}

/// The #300 World Series trace driver, shared with the display-independent tests.
#[allow(dead_code)]
#[path = "../../tests/support/world_series.rs"]
pub(super) mod world_series;

/// The `ELEVEN_GAMES` trace between Games 7 and 8, New York leading 4-3, staged at the
/// unused `path` and reopened from its save.
pub(super) fn between_games_seven_and_eight(path: &std::path::Path) -> Game {
    use world_series::{ELEVEN_GAMES, Stop, stage};
    drop(stage(path, ELEVEN_GAMES, Stop::BetweenGames { after: 7 }));
    Game::open_game_one(path, None).expect("staged series reopens")
}

/// Make `app` a headless UI app with `window` at physical `size`: the plugins that UI
/// layout, text, picking, keyboard focus and accessibility need, with no renderer, and
/// a `Camera2d` whose render target is `size`. Returns the camera. `window` must
/// already exist, as `tabletop` makes it. Add the systems under test before the first
/// update.
///
/// A plugin left out fails with Bevy's unnamed "Resource does not exist" panic, so
/// every headless UI test builds its app here.
pub(super) fn headless_ui(app: &mut App, window: Entity, size: UVec2) -> Entity {
    use bevy::{
        a11y::AccessibilityPlugin, asset::AssetPlugin, camera::CameraPlugin,
        image::TextureAtlasPlugin, input::InputPlugin, input_focus::InputFocusPlugin,
        mesh::MeshPlugin, picking::DefaultPickingPlugins, text::TextPlugin,
        transform::TransformPlugin, ui::UiPlugin, window::WindowPlugin,
    };

    set_window_size(app.world_mut(), window, size);
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        AssetPlugin::default(),
        ImagePlugin::default(),
        TextureAtlasPlugin,
        MeshPlugin,
        InputPlugin,
        InputFocusPlugin,
        WindowPlugin {
            primary_window: None,
            ..default()
        },
        AccessibilityPlugin,
        DefaultPickingPlugins,
        TextPlugin,
        CameraPlugin,
        UiPlugin,
    ));
    app.world_mut()
        .spawn((
            Camera2d,
            Camera {
                computed: ComputedCameraValues {
                    target_info: Some(render_target(size)),
                    ..default()
                },
                ..default()
            },
        ))
        .id()
}

/// Resize `window` and `camera`'s render target together to physical `size`, as a
/// renderer would; the next update lays the UI out at that size.
pub(super) fn resize(world: &mut World, window: Entity, camera: Entity, size: UVec2) {
    set_window_size(world, window, size);
    if let Some(mut camera) = world.get_mut::<Camera>(camera) {
        camera.computed.target_info = Some(render_target(size));
    }
}

fn set_window_size(world: &mut World, window: Entity, size: UVec2) {
    world
        .get_mut::<Window>(window)
        .expect("the headless UI app's window")
        .resolution
        .set_physical_resolution(size.x, size.y);
}

fn render_target(physical_size: UVec2) -> RenderTargetInfo {
    RenderTargetInfo {
        physical_size,
        scale_factor: 1.,
    }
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

/// Every non-whitespace character in rendered `Text`, `TextSpan`, or `Text2d`
/// entities that Bevy's bundled default font (`DEFAULT_FONT_DATA`) lacks a glyph
/// for. Baseball uses only the default font face for UI text, so any hit renders
/// as a missing-glyph tofu box at runtime.
pub(crate) fn unsupported_ui_glyphs(world: &mut World) -> Vec<String> {
    use skrifa::{FontRef, MetadataProvider};

    let font = FontRef::new(bevy::text::DEFAULT_FONT_DATA).expect("bundled Bevy default font");
    let glyphs = font.charmap();
    let mut query = world.query::<(Entity, Option<&Text>, Option<&TextSpan>, Option<&Text2d>)>();
    let mut failures = Vec::new();
    for (entity, text, span, world_text) in query.iter(world) {
        let values = [
            text.map(|value| value.0.as_str()),
            span.map(|value| value.0.as_str()),
            world_text.map(|value| value.0.as_str()),
        ];
        for value in values.into_iter().flatten() {
            for ch in value.chars().filter(|ch| !ch.is_whitespace()) {
                if glyphs.map(ch).is_none() {
                    failures.push(format!(
                        "{entity:?}: U+{:04X} ({ch:?}) missing from default font in {value:?}",
                        ch as u32
                    ));
                }
            }
        }
    }
    failures
}

/// Asserts that every rendered `Text`, `TextSpan`, and `Text2d` entity in `world`
/// uses only glyphs present in Bevy's bundled default font.
pub(crate) fn assert_supported_ui_glyphs(world: &mut World) {
    let failures = unsupported_ui_glyphs(world);
    assert!(
        failures.is_empty(),
        "Unsupported glyphs rendered in UI text:\n{}",
        failures.join("\n")
    );
}

/// Observes a headless `AgentSeat`, settles if needed, and verifies every rendered
/// UI text entity uses only glyphs present in Bevy's bundled default font.
pub(crate) fn observe_settled_with_glyph_check(
    app: &mut App,
    seat: &mut unfolded_tabletop::seat::Seat<super::controls::AgentTable>,
) -> serde_json::Value {
    let reply = seat
        .respond(app, r#"{"op":"observe"}"#)
        .expect("headless seat stays open");
    let settled = if reply["settled"].as_bool() == Some(true) {
        reply
    } else {
        let settled = seat
            .respond(app, r#"{"op":"settle","steps":6}"#)
            .expect("headless seat stays open");
        assert_eq!(
            settled["settled"].as_bool(),
            Some(true),
            "seat should settle after refresh: {settled}"
        );
        settled
    };
    assert_supported_ui_glyphs(app.world_mut());
    settled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_ui_glyphs_accepts_ascii_and_flags_missing_unicode_across_text_components() {
        let mut world = World::new();
        world.spawn(Text::new("SF 3 - NY 2 | Rev 42\nPlay: Ready"));
        assert!(unsupported_ui_glyphs(&mut world).is_empty());

        world.spawn((Text::new("could\u{2019}ve"), TextSpan::new("2\u{2013}0")));
        world.spawn(Text2d::new("SF \u{00B7} NY"));
        let failures = unsupported_ui_glyphs(&mut world);
        assert_eq!(
            failures.len(),
            3,
            "expected 3 missing glyphs: {failures:#?}"
        );
        assert!(failures.iter().any(|msg| msg.contains("U+2019")));
        assert!(failures.iter().any(|msg| msg.contains("U+2013")));
        assert!(failures.iter().any(|msg| msg.contains("U+00B7")));
    }
}
