//! The 3D stage presents the park, committed field pieces and the Buy Round tray.
use super::{
    FIELD, HEADER, Prints, Session,
    controls::Interface,
    field,
    harbor::Park,
    manager::ManagerRuntime,
    pins::{self, PinScenes, Pins},
    play_motion,
    press_box::{self, PressBoxUi},
    shelves::{self, ShelfAssets, Shelves},
    shuffle,
};
use baseball_highlights_unfolded::{FieldView, Observation, Seat};
use bevy::{
    camera::{ScalingMode, Viewport},
    ecs::system::SystemParam,
    input::mouse::AccumulatedMouseScroll,
    picking::{hover::HoverMap, pointer::PointerId, prelude::Pickable},
    prelude::*,
    render::view::NoIndirectDrawing,
    window::PrimaryWindow,
};
use std::f32::consts::FRAC_PI_2;
use unfolded_tabletop::{
    camera::{self, Capture, FrameInput, Orbit},
    capture::OnSurface,
};

#[derive(Component)]
pub(super) struct StageCamera;

#[derive(Component)]
pub(super) enum Backdrop {
    Harbor,
    BuyRound,
}

#[derive(Clone, Copy, Component)]
pub struct Scene;

fn printed(
    materials: &mut Assets<StandardMaterial>,
    image: Handle<Image>,
) -> Handle<StandardMaterial> {
    materials.add(StandardMaterial {
        base_color_texture: Some(image),
        unlit: true,
        ..default()
    })
}

pub fn setup(
    mut commands: Commands,
    prints: Res<Prints>,
    park: Res<Park>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    commands.spawn((
        StageCamera,
        Camera3d::default(),
        field_projection(),
        // The tray shares meshes and materials across piles. Draw them directly
        // so duplicate face-down piles remain visible on the Vulkan desktop path.
        NoIndirectDrawing,
        OnSurface,
        Camera {
            is_active: false,
            ..default()
        },
    ));
    if let Some(scene) = super::harbor::scene(&park) {
        commands.spawn((
            Backdrop::Harbor,
            WorldAssetRoot(scene),
            Pickable::IGNORE,
            Visibility::Hidden,
        ));
    }
    commands.spawn((
        Backdrop::BuyRound,
        Mesh3d(meshes.add(Rectangle::from_size(Vec2::new(28., 8.)))),
        MeshMaterial3d(printed(&mut materials, prints.buy_park.clone())),
        Transform::from_xyz(0., -1.2, 0.).with_rotation(Quat::from_rotation_x(-FRAC_PI_2)),
        Pickable::IGNORE,
        Visibility::Hidden,
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 7500.,
            ..default()
        },
        Transform::from_xyz(1., 4., 3.).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

fn field_projection() -> Projection {
    Projection::Perspective(PerspectiveProjection {
        fov: 38_f32.to_radians(),
        ..default()
    })
}

const FIELD_HOME_PITCH: f32 = 0.76;
const FIELD_SHALLOW_PITCH: f32 = 0.57;
const FIELD_HOME_DISTANCE: f32 = 198.;
const FIELD_SHALLOW_CLOSE: f32 = 168.;
const FIELD_STEEP_CLOSE: f32 = 212.;
const FIELD_YAW_LIMIT: f32 = 0.48;
const FIELD_SHALLOW_YAW_PULLBACK: f32 = 38.;
const FIELD_STEEP_YAW_PULLBACK: f32 = 24.;

pub(super) fn field_orbit() -> Orbit {
    Orbit::new((Vec3::new(0., 0., -47.), FIELD_HOME_DISTANCE))
        .with_navigation(
            FIELD_HOME_PITCH,
            FIELD_SHALLOW_PITCH..=0.96,
            FIELD_SHALLOW_CLOSE..=244.,
        )
        .expect("Harbor Arcade pitch and zoom include Home")
        .with_yaw_limits(-FIELD_YAW_LIMIT..=FIELD_YAW_LIMIT)
        .expect("Harbor Arcade front sector includes Home")
}

fn field_camera_transform(mut pose: camera::Pose) -> Transform {
    // Distribute the close zoom steps across the distance available at this tilt,
    // and ease back slightly toward the yaw limits so the near home-gate threat shelf
    // stays inside the viewport at every pitch and orbit extreme.
    let close_zoom = ((FIELD_HOME_DISTANCE - pose.distance)
        / (FIELD_HOME_DISTANCE - FIELD_SHALLOW_CLOSE))
        .clamp(0., 1.);
    let steepness = ((pose.pitch - FIELD_SHALLOW_PITCH) / (FIELD_HOME_PITCH - FIELD_SHALLOW_PITCH))
        .clamp(0., 1.);
    let yaw_frac = (pose.yaw.abs() / FIELD_YAW_LIMIT).clamp(0., 1.);
    let yaw_pullback = FIELD_SHALLOW_YAW_PULLBACK
        + steepness * (FIELD_STEEP_YAW_PULLBACK - FIELD_SHALLOW_YAW_PULLBACK);
    pose.distance += close_zoom * steepness * (FIELD_STEEP_CLOSE - FIELD_SHALLOW_CLOSE)
        + yaw_pullback * yaw_frac;

    // Recentre the silhouette as close zoom or steep yaw enlarges the near home-gate foreground.
    let mut transform = pose.transform();
    let down = transform.rotation * Vec3::NEG_Y;
    let shift =
        3.6 * close_zoom * (1. - steepness) * (1. - 0.35 * yaw_frac) + 9.5 * steepness * yaw_frac;
    transform.translation += down * shift;
    transform
}

#[derive(SystemParam)]
pub(super) struct Navigation<'w, 's> {
    window: Single<'w, 's, &'static Window, With<PrimaryWindow>>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    buttons: Res<'w, ButtonInput<MouseButton>>,
    scroll: Res<'w, AccumulatedMouseScroll>,
    time: Res<'w, Time>,
    hover: Res<'w, HoverMap>,
    ui: Query<'w, 's, (), With<Node>>,
}

impl Navigation<'_, '_> {
    fn input(&self, view: Option<Rect>, composer_focused: bool) -> FrameInput<'_> {
        let over_ui = self
            .hover
            .get(&PointerId::Mouse)
            .is_some_and(|hits| hits.keys().any(|entity| self.ui.contains(*entity)));
        let in_view = view
            .zip(self.window.cursor_position())
            .is_some_and(|(rect, cursor)| {
                cursor.cmpge(rect.min).all() && cursor.cmplt(rect.max).all()
            });
        FrameInput {
            keys: &self.keys,
            buttons: &self.buttons,
            window: &self.window,
            scroll_y: camera::wheel_steps(&self.scroll),
            dt: self.time.delta_secs(),
            capture: Capture {
                pointer_blocked: view.is_none(),
                over_ui: over_ui || !in_view,
                keyboard: view.is_none() || composer_focused,
                // Keep the target on the diamond and outfield.
                pan: Some(true),
                wheel: view.is_none(),
            },
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn viewport(
    input: Navigation,
    camera: Single<(&mut Camera, &mut Transform, &mut Projection), With<StageCamera>>,
    park: Res<Park>,
    session: Res<Session>,
    interface: Res<Interface>,
    manager: Option<Res<ManagerRuntime>>,
    press_box_ui: Option<Res<PressBoxUi>>,
    board: Query<&field::Layout>,
    mut backdrops: Query<(&Backdrop, &mut Visibility)>,
    mut orbit: ResMut<Orbit>,
) {
    if !matches!(*park, Park::Ready(_)) {
        return;
    }
    let (mut camera, mut pose, mut projection) = camera.into_inner();
    let in_match = session.game.has_field();
    let window_size = Vec2::new(input.window.width(), input.window.height());
    let (stage_rect, _, _) = press_box::stage_rect(
        window_size,
        manager.is_some(),
        press_box_ui.as_deref().is_some_and(|pb| pb.open),
    );
    let size = stage_rect.size();
    let layout = board.single().map_or_else(
        |_| field::Layout::new(size, false),
        |layout| layout.resized(size),
    );
    let field = (in_match && layout.shows_stadium(&interface)).then(|| layout.stadium());
    let composer_focused = press_box_ui
        .as_deref()
        .is_some_and(PressBoxUi::blocks_table_keys);
    orbit.step(input.input(field, composer_focused));
    let show_buy_round = !in_match;
    camera.is_active = field.is_some() || show_buy_round;
    for (backdrop, mut visibility) in &mut backdrops {
        let visible = match backdrop {
            Backdrop::Harbor => field.is_some(),
            Backdrop::BuyRound => show_buy_round,
        };
        visibility.set_if_neq(if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        });
    }
    if !camera.is_active {
        return;
    }

    let (rect, clear) = if let Some(rect) = field {
        pose.set_if_neq(field_camera_transform(orbit.pose()));
        if !matches!(*projection, Projection::Perspective(_)) {
            *projection = field_projection();
        }
        (rect, Color::srgb_u8(42, 74, 83))
    } else {
        pose.set_if_neq(Transform::from_xyz(0., 13., 6.).looking_at(Vec3::ZERO, Vec3::Y));
        if !matches!(&*projection, Projection::Orthographic(projection)
                     if matches!(projection.scaling_mode, ScalingMode::FixedHorizontal { .. }))
        {
            *projection = Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedHorizontal {
                    viewport_width: 25.5,
                },
                ..OrthographicProjection::default_3d()
            });
        }
        (
            Rect::new(
                stage_rect.min.x,
                stage_rect.min.y + HEADER,
                stage_rect.max.x,
                (stage_rect.min.y + HEADER + FIELD).min(stage_rect.max.y),
            ),
            Color::srgb(0.08, 0.18, 0.12),
        )
    };
    let scale = input.window.scale_factor();
    let start = (rect.min * scale).round().as_uvec2();
    let end = (rect.max * scale).round().as_uvec2();
    if !camera.viewport.as_ref().is_some_and(|current| {
        current.physical_position == start && current.physical_size == end - start
    }) {
        camera.viewport = Some(Viewport {
            physical_position: start,
            physical_size: end - start,
            ..default()
        });
    }
    camera.clear_color = ClearColorConfig::Custom(clear);
}

pub(super) fn ignore_backdrop_picking(
    mut commands: Commands,
    added: Query<Entity, Added<Mesh3d>>,
    parents: Query<&ChildOf>,
    backdrops: Query<(), With<Backdrop>>,
) {
    for entity in &added {
        let mut cursor = Some(entity);
        while let Some(node) = cursor {
            if backdrops.contains(node) {
                commands.entity(entity).insert(Pickable::IGNORE);
                break;
            }
            cursor = parents.get(node).ok().map(ChildOf::parent);
        }
    }
}

fn field_scene(
    commands: &mut Commands,
    pin_scenes: Option<&PinScenes>,
    assets: Option<&ShelfAssets>,
    view: &Observation,
    field: &FieldView,
    viewer: Seat,
    runners_moving: bool,
) {
    if !runners_moving {
        if let Some(pin_scenes) = pin_scenes {
            pins::spawn_runners(commands, pin_scenes, view, field, viewer, Scene);
        }
        shelves::spawn_shelves(commands, assets, view, field);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    session: Res<Session>,
    interface: Res<Interface>,
    pins: Option<Res<Pins>>,
    shelves: Option<Res<Shelves>>,
    shuffle: Option<Res<shuffle::Playback>>,
    play_motion: Option<Res<play_motion::Playback>>,
    board: Query<&field::Layout>,
    existing: Query<Entity, With<Scene>>,
    mut shown: Local<Option<(u64, Seat, bool, bool, bool)>>,
) {
    let draw = shuffle.as_deref().and_then(shuffle::Playback::pending_draw);
    let runners_moving = play_motion
        .as_deref()
        .is_some_and(play_motion::Playback::moving);
    let shows_stadium = board
        .single()
        .map_or(true, |layout| layout.shows_stadium(&interface));
    let key = (
        session.game.revision(),
        session.seat,
        draw.is_some(),
        shows_stadium,
        runners_moving,
    );
    if *shown == Some(key) {
        return;
    }
    let view = session.game.observe(session.seat);
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    *shown = Some(key);
    if !shows_stadium {
        return;
    }
    let pin_scenes = match pins.as_deref() {
        Some(Pins::Ready(scenes)) => Some(scenes),
        _ => None,
    };
    let assets = match shelves.as_deref() {
        Some(Shelves::Ready(assets)) => Some(assets),
        _ => None,
    };
    if let Some(field) = draw.map(|draw| &draw.field).or(view.field.as_ref()) {
        field_scene(
            &mut commands,
            pin_scenes,
            assets,
            &view,
            field,
            session.seat,
            runners_moving,
        );
    }
}
