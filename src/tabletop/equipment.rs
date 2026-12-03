//! Authored hit-motion equipment: honey-maple bat, saddle-leather H-web glove,
//! proportionate ivory baseball and ground shadow disc.
use super::glb_bundle::{self, Bundle, Spec};
use bevy::prelude::*;

const GLB: &str = "stadium/hit-equipment.glb";

const SCENE_BALL: usize = 0;
const SCENE_BAT: usize = 1;
const SCENE_GLOVE: usize = 2;
const SCENE_SHADOW: usize = 3;
const SCENE_COUNT: usize = 4;

/// Distance in meters from the bat grip pivot (`X = 0`) to the thick outer
/// honey-maple barrel striking center (`BatStrikeCenter`).
pub(super) const BAT_STRIKE_OFFSET_M: f32 = 8.40;
/// Radius of the authored baseball mesh in meters.
pub(super) const BALL_RADIUS_M: f32 = 0.85;
/// Standing height of the fielding glove pocket anchor (`GlovePocketAnchor`)
/// above the turf in Harbor Arcade meters so the heel clears the grass.
pub(super) const GLOVE_POCKET_Y_M: f32 = 2.80;

#[derive(Clone)]
pub(super) struct EquipmentAssets {
    pub(super) ball: Handle<WorldAsset>,
    pub(super) bat: Handle<WorldAsset>,
    pub(super) glove: Handle<WorldAsset>,
    pub(super) shadow: Handle<WorldAsset>,
}

impl Spec for EquipmentAssets {
    const PATH: &'static str = GLB;
    const BYTES: &'static [u8] = include_bytes!("../../assets/stadium/hit-equipment.glb");
    const SCENE_COUNT: usize = SCENE_COUNT;
    const FAILURE_PREFIX: &'static str = "Hit equipment could not open.";

    fn from_scenes(scenes: &[Handle<WorldAsset>]) -> Self {
        Self {
            ball: scenes[SCENE_BALL].clone(),
            bat: scenes[SCENE_BAT].clone(),
            glove: scenes[SCENE_GLOVE].clone(),
            shadow: scenes[SCENE_SHADOW].clone(),
        }
    }
}

pub(super) type Equipment = Bundle<EquipmentAssets>;

pub(super) fn load(app: &mut App) {
    glb_bundle::load::<EquipmentAssets>(app);
}

pub(super) fn ready(equipment: Option<Res<Equipment>>) -> bool {
    glb_bundle::ready(equipment)
}

pub(super) fn report_failure(equipment: Res<Equipment>, exit: MessageWriter<AppExit>) {
    glb_bundle::report_failure(equipment, exit);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{asset::AssetPath, gltf::Gltf};

    #[test]
    fn the_hit_equipment_admits_all_four_scenes_and_reports_a_missing_scene() {
        let mut app = glb_bundle::test_app();
        load(&mut app);
        let gltf_handle: Handle<Gltf> = app
            .world()
            .resource::<AssetServer>()
            .load(AssetPath::from(GLB).with_source("embedded"));
        app.finish();
        app.cleanup();
        glb_bundle::finish_loading::<EquipmentAssets>(&mut app, "hit equipment");

        let ready = match app.world().resource::<Equipment>() {
            Equipment::Ready(assets) => assets.clone(),
            Equipment::Failed(error) => panic!("Embedded hit equipment failed: {error}"),
            Equipment::Loading(_) => panic!("Hit equipment remained loading"),
        };

        let gltf = app
            .world()
            .resource::<Assets<Gltf>>()
            .get(&gltf_handle)
            .expect("the embedded hit-equipment GLB decoded");
        let handles = [
            ("Ball", &ready.ball),
            ("Bat", &ready.bat),
            ("Glove", &ready.glove),
            ("Shadow", &ready.shadow),
        ];
        assert_eq!(gltf.scenes.len(), SCENE_COUNT);
        for (name, handle) in handles {
            let named = gltf
                .named_scenes
                .get(name)
                .unwrap_or_else(|| panic!("Missing named Blender scene {name}"));
            assert_eq!(named.id(), handle.id(), "Scene index drift for {name}");
        }

        let missing = app
            .world()
            .resource::<AssetServer>()
            .load(glb_bundle::scene_path(GLB, SCENE_COUNT));
        app.insert_resource(Equipment::Loading(vec![
            ready.ball,
            ready.bat,
            ready.glove,
            missing,
        ]));
        glb_bundle::finish_loading::<EquipmentAssets>(&mut app, "hit equipment");
        match app.world().resource::<Equipment>() {
            Equipment::Failed(error) => {
                assert!(error.contains("Hit equipment could not open"));
                assert!(error.contains("hit-equipment.glb#Scene4"));
            }
            _ => panic!("A missing hit equipment GLB scene must be reported"),
        }
    }
}
