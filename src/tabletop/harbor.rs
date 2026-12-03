//! Harbor Arcade's authored scene and its field-space datums.
use super::glb_bundle::{self, Bundle, Spec};
use bevy::prelude::*;
use std::f32::consts::FRAC_1_SQRT_2;

pub(super) const NAME: &str = "Harbor Arcade";
const GLB: &str = "stadium/harbor-arcade.glb";
const BASE_PATH: f32 = 90. * 0.3048;
const CORNER: f32 = BASE_PATH * FRAC_1_SQRT_2;

// Blender +X stays right, +Y becomes Bevy -Z, and +Z becomes Bevy +Y.
pub(super) const BASES: [Vec3; 3] = [
    Vec3::new(CORNER, 0., -CORNER),
    Vec3::new(0., 0., -2. * CORNER),
    Vec3::new(-CORNER, 0., -CORNER),
];

#[derive(Clone)]
pub(super) struct ParkScene(pub(super) Handle<WorldAsset>);

impl Spec for ParkScene {
    const PATH: &'static str = GLB;
    const BYTES: &'static [u8] = include_bytes!("../../assets/stadium/harbor-arcade.glb");
    const SCENE_COUNT: usize = 1;
    const FAILURE_PREFIX: &'static str = "Harbor Arcade could not open.";

    fn from_scenes(scenes: &[Handle<WorldAsset>]) -> Self {
        Self(scenes[0].clone())
    }
}

pub(super) type Park = Bundle<ParkScene>;

pub(super) fn scene(park: &Park) -> Option<Handle<WorldAsset>> {
    match park {
        Park::Loading(scenes) => scenes.first().cloned(),
        Park::Ready(scene) => Some(scene.0.clone()),
        Park::Failed(_) => None,
    }
}

pub(super) fn load(app: &mut App) {
    glb_bundle::load::<ParkScene>(app);
}

pub(super) fn ready(park: Res<Park>) -> bool {
    matches!(*park, Park::Ready(_))
}

pub(super) fn report_failure(park: Res<Park>, exit: MessageWriter<AppExit>) {
    glb_bundle::report_failure(park, exit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_park_admits_a_decoded_scene_and_reports_a_missing_scene() {
        let mut app = glb_bundle::test_app();
        load(&mut app);
        app.finish();
        app.cleanup();
        glb_bundle::finish_loading::<ParkScene>(&mut app, "Harbor Arcade");
        assert!(
            matches!(app.world().resource::<Park>(), Park::Ready(_)),
            "The embedded stadium scene and its dependencies must load"
        );

        let missing = app
            .world()
            .resource::<AssetServer>()
            .load(glb_bundle::scene_path(GLB, 1));
        app.insert_resource(Park::Loading(vec![missing]));
        glb_bundle::finish_loading::<ParkScene>(&mut app, "Harbor Arcade");
        match app.world().resource::<Park>() {
            Park::Failed(error) => {
                assert!(error.contains("Harbor Arcade could not open"));
                assert!(error.contains("harbor-arcade.glb#Scene1"));
            }
            _ => panic!("A missing GLB scene must be reported"),
        }
    }
}
