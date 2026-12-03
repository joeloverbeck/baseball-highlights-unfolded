//! Shared embedded GLB scene-bundle loader for Harbor Arcade 3D assets.
use bevy::{
    asset::{AssetPath, io::embedded::EmbeddedAssetRegistry},
    gltf::GltfAssetLabel,
    prelude::*,
};
use std::path::Path;
use unfolded_tabletop::loading::required_assets;

/// Embedded GLB asset specification for a single tabletop 3D bundle.
pub(super) trait Spec: Sized + Send + Sync + 'static {
    const PATH: &'static str;
    const BYTES: &'static [u8];
    const SCENE_COUNT: usize;
    const FAILURE_PREFIX: &'static str;

    fn from_scenes(scenes: &[Handle<WorldAsset>]) -> Self;
}

#[derive(Resource)]
pub(super) enum Bundle<T: Spec> {
    Loading(Vec<Handle<WorldAsset>>),
    Ready(T),
    Failed(String),
}

pub(super) fn scene_path(path: &'static str, index: usize) -> AssetPath<'static> {
    GltfAssetLabel::Scene(index).from_asset(AssetPath::from(path).with_source("embedded"))
}

pub(super) fn load<T: Spec>(app: &mut App) {
    app.world()
        .resource::<EmbeddedAssetRegistry>()
        .insert_asset(Path::new(T::PATH).into(), Path::new(T::PATH), T::BYTES);
    let server = app.world().resource::<AssetServer>();
    let scenes = (0..T::SCENE_COUNT)
        .map(|index| server.load(scene_path(T::PATH, index)))
        .collect();
    app.insert_resource(Bundle::<T>::Loading(scenes))
        .add_systems(PreUpdate, check::<T>);
}

fn check<T: Spec>(
    mut bundle: ResMut<Bundle<T>>,
    server: Res<AssetServer>,
    scenes: Res<Assets<WorldAsset>>,
) {
    let Bundle::Loading(handles) = &*bundle else {
        return;
    };
    let ids: Vec<_> = handles.iter().map(|handle| handle.id().untyped()).collect();
    let report = required_assets(&server, &ids, |id| {
        id.try_typed::<WorldAsset>()
            .is_ok_and(|typed| scenes.contains(typed))
    });
    if report.loaded {
        *bundle = Bundle::Ready(T::from_scenes(handles));
    } else if !report.failures.is_empty() {
        *bundle = Bundle::Failed(format!(
            "{} {}",
            T::FAILURE_PREFIX,
            report.failures.join("\n")
        ));
    }
}

pub(super) fn ready<T: Spec>(bundle: Option<Res<Bundle<T>>>) -> bool {
    matches!(bundle.as_deref(), Some(Bundle::Ready(_)))
}

pub(super) fn report_failure<T: Spec>(bundle: Res<Bundle<T>>, mut exit: MessageWriter<AppExit>) {
    if let Bundle::Failed(error) = &*bundle {
        eprintln!("{error}");
        exit.write(AppExit::error());
    }
}

#[cfg(test)]
pub(super) fn test_app() -> App {
    use bevy::{
        asset::{AssetApp, AssetPlugin},
        gltf::GltfPlugin,
    };
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        GltfPlugin::default(),
    ))
    .init_asset::<WorldAsset>()
    .init_asset::<Mesh>()
    .init_asset::<StandardMaterial>();
    app
}

#[cfg(test)]
pub(super) fn finish_loading<T: Spec>(app: &mut App, label: &str) {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(5);
    while matches!(app.world().resource::<Bundle<T>>(), Bundle::Loading(_)) {
        assert!(Instant::now() < deadline, "Timed out loading {label}");
        app.update();
        std::thread::sleep(Duration::from_millis(5));
    }
}
