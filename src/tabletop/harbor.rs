//! Harbor Arcade's authored scene and its field-space datums.
use bevy::{
    asset::{AssetPath, io::embedded::EmbeddedAssetRegistry},
    gltf::GltfAssetLabel,
    prelude::*,
};
use std::{f32::consts::FRAC_1_SQRT_2, path::Path};
use unfolded_tabletop::loading::required_assets;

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

#[derive(Resource)]
pub(super) enum Park {
    Loading(Handle<WorldAsset>),
    Ready(Handle<WorldAsset>),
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
            include_bytes!("../../assets/stadium/harbor-arcade.glb").as_slice(),
        );
    let server = app.world().resource::<AssetServer>();
    let scene = server.load(scene_path(0));
    app.insert_resource(Park::Loading(scene))
        .add_systems(PreUpdate, check);
}

fn check(mut park: ResMut<Park>, server: Res<AssetServer>, scenes: Res<Assets<WorldAsset>>) {
    let Park::Loading(scene) = &*park else {
        return;
    };
    let report = required_assets(&server, &[scene.id().untyped()], |_| scenes.contains(scene));
    if report.loaded {
        *park = Park::Ready(scene.clone());
    } else if !report.failures.is_empty() {
        *park = Park::Failed(format!(
            "Harbor Arcade could not open. {}",
            report.failures.join("\n")
        ));
    }
}

pub(super) fn ready(park: Res<Park>) -> bool {
    matches!(*park, Park::Ready(_))
}

pub(super) fn report_failure(park: Res<Park>, mut exit: MessageWriter<AppExit>) {
    if let Park::Failed(error) = &*park {
        eprintln!("{error}");
        exit.write(AppExit::error());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{
        asset::{AssetApp, AssetPlugin},
        gltf::GltfPlugin,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn the_park_admits_a_decoded_scene_and_reports_a_missing_scene() {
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
        app.finish();
        app.cleanup();
        finish_loading(&mut app);
        assert!(
            matches!(app.world().resource::<Park>(), Park::Ready(_)),
            "The embedded stadium scene and its dependencies must load"
        );

        let missing = app.world().resource::<AssetServer>().load(scene_path(1));
        app.insert_resource(Park::Loading(missing));
        finish_loading(&mut app);
        match app.world().resource::<Park>() {
            Park::Failed(error) => {
                assert!(error.contains("Harbor Arcade could not open"));
                assert!(error.contains("harbor-arcade.glb#Scene1"));
            }
            _ => panic!("A missing GLB scene must be reported"),
        }
    }

    fn finish_loading(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(app.world().resource::<Park>(), Park::Loading(_)) {
            assert!(Instant::now() < deadline, "Timed out loading Harbor Arcade");
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
