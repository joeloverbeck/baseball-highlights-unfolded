//! Authored hit-motion equipment: honey-maple bat, saddle-leather H-web glove,
//! proportionate ivory baseball and ground shadow disc.
use bevy::{
    asset::{AssetPath, io::embedded::EmbeddedAssetRegistry},
    gltf::GltfAssetLabel,
    prelude::*,
};
use std::path::Path;
use unfolded_tabletop::loading::required_assets;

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

#[derive(Resource)]
pub(super) enum Equipment {
    Loading([Handle<WorldAsset>; SCENE_COUNT]),
    Ready(EquipmentAssets),
    Failed(String),
}

fn scene_path(index: usize) -> AssetPath<'static> {
    GltfAssetLabel::Scene(index).from_asset(AssetPath::from(GLB).with_source("embedded"))
}

pub(super) fn load(app: &mut App) {
    app.world()
        .resource::<EmbeddedAssetRegistry>()
        .insert_asset(
            Path::new(GLB).into(),
            Path::new(GLB),
            include_bytes!("../../assets/stadium/hit-equipment.glb").as_slice(),
        );
    let server = app.world().resource::<AssetServer>();
    let scenes = std::array::from_fn(|index| server.load(scene_path(index)));
    app.insert_resource(Equipment::Loading(scenes))
        .add_systems(PreUpdate, check);
}

fn check(
    mut equipment: ResMut<Equipment>,
    server: Res<AssetServer>,
    scenes: Res<Assets<WorldAsset>>,
) {
    let Equipment::Loading(handles) = &*equipment else {
        return;
    };
    let ids: Vec<_> = handles.iter().map(|handle| handle.id().untyped()).collect();
    let report = required_assets(&server, &ids, |id| {
        id.try_typed::<WorldAsset>()
            .is_ok_and(|typed| scenes.contains(typed))
    });
    if report.loaded {
        *equipment = Equipment::Ready(EquipmentAssets {
            ball: handles[SCENE_BALL].clone(),
            bat: handles[SCENE_BAT].clone(),
            glove: handles[SCENE_GLOVE].clone(),
            shadow: handles[SCENE_SHADOW].clone(),
        });
    } else if !report.failures.is_empty() {
        *equipment = Equipment::Failed(format!(
            "Hit equipment could not open. {}",
            report.failures.join("\n")
        ));
    }
}

pub(super) fn ready(equipment: Option<Res<Equipment>>) -> bool {
    matches!(equipment.as_deref(), Some(Equipment::Ready(_)))
}

pub(super) fn report_failure(equipment: Res<Equipment>, mut exit: MessageWriter<AppExit>) {
    if let Equipment::Failed(error) = &*equipment {
        eprintln!("{error}");
        exit.write(AppExit::error());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{
        asset::{AssetApp, AssetPlugin},
        gltf::{Gltf, GltfPlugin},
    };
    use std::time::{Duration, Instant};

    #[test]
    fn the_hit_equipment_admits_all_four_scenes_and_reports_a_missing_scene() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            GltfPlugin::default(),
        ))
        .init_asset::<WorldAsset>()
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>();
        load(&mut app);
        let gltf_handle: Handle<Gltf> = app
            .world()
            .resource::<AssetServer>()
            .load(AssetPath::from(GLB).with_source("embedded"));
        app.finish();
        app.cleanup();
        finish_loading(&mut app);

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
            .load(scene_path(SCENE_COUNT));
        app.insert_resource(Equipment::Loading([
            ready.ball,
            ready.bat,
            ready.glove,
            missing,
        ]));
        finish_loading(&mut app);
        match app.world().resource::<Equipment>() {
            Equipment::Failed(error) => {
                assert!(error.contains("Hit equipment could not open"));
                assert!(error.contains("hit-equipment.glb#Scene4"));
            }
            _ => panic!("A missing hit equipment GLB scene must be reported"),
        }
    }

    fn finish_loading(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(app.world().resource::<Equipment>(), Equipment::Loading(_)) {
            assert!(Instant::now() < deadline, "Timed out loading hit equipment");
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
