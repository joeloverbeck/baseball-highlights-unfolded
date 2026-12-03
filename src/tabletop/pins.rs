//! Rigid Turned pin runner pieces, opponent ownership rim, and Scorekeeper ticket.
use super::{
    Session,
    card_focus::{Interaction, Part, Region, Source, Target},
    controls::{self, Control, Interface},
    field, harbor, stage,
};
use baseball_highlights_unfolded::{
    Card, FieldView, Observation, Player, Runner, RunnerSpeed, Seat,
};
use bevy::{
    asset::{AssetPath, io::embedded::EmbeddedAssetRegistry},
    gltf::GltfAssetLabel,
    picking::{hover::Hovered, prelude::Pickable},
    prelude::*,
};
use serde_json::{Value, json};
use std::path::Path;
use unfolded_tabletop::{
    label_anchor::LabelAnchor, loading::required_assets, seat::Name as SeatName,
};

const GLB: &str = "stadium/turned-pin.glb";
const SCENE_COUNT: usize = 4;

/// Height of the Turned pin's ball-head top above its foot pivot, in meters.
pub(super) const PIN_HEIGHT: f32 = 6.6;
/// Mid-body aim height above the foot pivot for agent-seat 3D screen targeting.
pub(super) const PICK_AIM_HEIGHT: f32 = 3.2;
/// Horizontal X offset from base center when both clubs share a base.
pub(super) const SHARED_BASE_OFFSET: f32 = 2.50;
/// Base-bag top elevation in Harbor Arcade meters.
const BASE_TOP_Y: f32 = 0.12;

#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub(super) struct RunnerPin {
    pub(super) seat: Seat,
    pub(super) base: u8,
    pub(super) runner: Runner,
    pub(super) shared_base: bool,
}

#[derive(Component)]
pub(super) struct OpponentRim;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ScorekeeperTicket {
    pub(super) pin: Entity,
    pub(super) seat: Seat,
    pub(super) base: u8,
    pub(super) card: Card,
    pub(super) shared_base: bool,
}

const TICKET_BG: Color = Color::srgb_u8(245, 238, 216);
const TICKET_BORDER: Color = Color::srgb_u8(31, 56, 61);
const TICKET_INK: Color = Color::srgb_u8(28, 47, 50);
const TICKET_RULE: Color = Color::srgb_u8(178, 162, 128);
const EDGE_PAD: f32 = 8.0;
const HEAD_GAP: f32 = 10.0;
const SIDE_GAP: f32 = 12.0;

pub(super) fn ticket_text(seat: Seat, card: Card) -> (String, String) {
    let club = seat.abbreviation().to_string();
    let name = Player::describe(card)
        .map_or("Runner", |player| player.name)
        .to_string();
    (club, name)
}

fn ticket_font_size(stadium_height: f32) -> f32 {
    (13.5 * (stadium_height / 339.0)).clamp(13.0, 32.0)
}

fn estimated_ticket_size(seat: Seat, card: Card, font_size: f32) -> Vec2 {
    let (club, name) = ticket_text(seat, card);
    let chars = (club.len() + name.len()) as f32;
    let width = chars * font_size * 0.58 + font_size * 2.4;
    let height = font_size * 1.95;
    Vec2::new(width, height)
}

pub(super) fn ticket_offset(
    head: Vec2,
    size: Vec2,
    viewport: Rect,
    seat: Seat,
    shared_base: bool,
) -> Vec2 {
    let desired_x = if shared_base {
        if seat == Seat::SanFrancisco {
            head.x - size.x - SIDE_GAP
        } else {
            head.x + SIDE_GAP
        }
    } else {
        head.x - size.x * 0.5
    };
    let desired_y = head.y - size.y - HEAD_GAP;

    let min_x = viewport.min.x + EDGE_PAD;
    let max_x = (viewport.max.x - EDGE_PAD - size.x).max(min_x);
    let min_y = viewport.min.y + EDGE_PAD;
    let max_y = (viewport.max.y - EDGE_PAD - size.y).max(min_y);

    let clamped_x = desired_x.clamp(min_x, max_x);
    let clamped_y = desired_y.clamp(min_y, max_y);
    Vec2::new(clamped_x - head.x, clamped_y - head.y)
}

pub(super) fn reading(view: &Observation, target: Option<Target>) -> Option<Value> {
    let target = target?;
    let Source::RunnerPin(seat, base, card) = target.source else {
        return None;
    };
    if !target.matches(view) {
        return None;
    }
    let field_view = view.field.as_ref()?;
    let side = usize::from(seat == Seat::NewYork);
    let runner = field_view.diamonds[side]
        .bases
        .get(usize::from(base))
        .copied()
        .flatten()?;
    if runner.card != card {
        return None;
    }
    let player = Player::describe(runner.card)?;
    Some(json!({
        "seat": seat,
        "base": base + 1,
        "card": runner.card,
        "name": player.name,
        "speed": runner.speed.label(),
    }))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn present_ticket(
    mut commands: Commands,
    session: Res<Session>,
    ui: Res<Interface>,
    interaction: Res<Interaction>,
    play_motion: Option<Res<super::play_motion::Playback>>,
    board: Query<&field::Layout>,
    pins: Query<(Entity, &RunnerPin)>,
    tickets: Query<(Entity, &ScorekeeperTicket)>,
) {
    let layout = board.single().ok().copied();
    let runners_moving = play_motion
        .as_deref()
        .is_some_and(super::play_motion::Playback::moving);
    let shows_stadium = !runners_moving
        && session.game.has_field()
        && layout.is_some_and(|layout| layout.shows_stadium(&ui));
    let desired = shows_stadium
        .then(|| interaction.visible())
        .flatten()
        .and_then(|target| {
            let Source::RunnerPin(seat, base, card) = target.source else {
                return None;
            };
            pins.iter().find_map(|(entity, pin)| {
                (pin.seat == seat && pin.base == base && pin.runner.card == card)
                    .then_some((entity, *pin))
            })
        });

    if let Some((pin_entity, pin)) = desired {
        let already_shown = tickets.iter().any(|(_, ticket)| {
            ticket.pin == pin_entity
                && ticket.seat == pin.seat
                && ticket.base == pin.base
                && ticket.card == pin.runner.card
                && ticket.shared_base == pin.shared_base
        });
        if already_shown && tickets.iter().count() == 1 {
            return;
        }
        for (entity, _) in &tickets {
            commands.entity(entity).despawn();
        }
        let stadium_height = layout.map_or(339.0, |l| l.stadium().height());
        let font_size = ticket_font_size(stadium_height);
        let s = font_size / 16.0;
        let (club, name) = ticket_text(pin.seat, pin.runner.card);
        commands
            .spawn((
                ScorekeeperTicket {
                    pin: pin_entity,
                    seat: pin.seat,
                    base: pin.base,
                    card: pin.runner.card,
                    shared_base: pin.shared_base,
                },
                LabelAnchor::entity(pin_entity, Vec3::Y * PIN_HEIGHT)
                    .left_edge()
                    .within_viewport(),
                Node {
                    position_type: PositionType::Absolute,
                    align_items: AlignItems::Center,
                    column_gap: px(8.0 * s),
                    padding: UiRect::axes(px(10.0 * s), px(5.0 * s)),
                    border: UiRect::all(px((2.0 * s).max(1.5))),
                    border_radius: BorderRadius::all(px(4.0 * s)),
                    ..default()
                },
                BackgroundColor(TICKET_BG),
                BorderColor::all(TICKET_BORDER),
                ZIndex(3),
                Pickable::IGNORE,
            ))
            .with_children(|ticket| {
                ticket.spawn((
                    Text::new(club),
                    TextFont::from_font_size(font_size),
                    TextColor(TICKET_INK),
                    Pickable::IGNORE,
                ));
                ticket.spawn((
                    Node {
                        width: px((1.5 * s).max(1.0)),
                        height: px(font_size * 1.15),
                        ..default()
                    },
                    BackgroundColor(TICKET_RULE),
                    Pickable::IGNORE,
                ));
                ticket.spawn((
                    Text::new(name),
                    TextFont::from_font_size(font_size),
                    TextColor(TICKET_INK),
                    Pickable::IGNORE,
                ));
            });
    } else {
        for (entity, _) in &tickets {
            commands.entity(entity).despawn();
        }
    }
}

pub(super) fn place_ticket(
    camera: Query<(&Camera, &GlobalTransform), With<stage::StageCamera>>,
    transforms: Query<&Transform>,
    mut tickets: Query<(&ScorekeeperTicket, &ComputedNode, &mut Node)>,
) {
    let Ok((camera, camera_tf)) = camera.single() else {
        return;
    };
    let Some(viewport) = camera.logical_viewport_rect() else {
        return;
    };
    for (ticket, computed, mut node) in &mut tickets {
        let Ok(pin_tf) = transforms.get(ticket.pin) else {
            continue;
        };
        let world = pin_tf.translation + Vec3::Y * PIN_HEIGHT * pin_tf.scale;
        let Ok(head) = camera.world_to_viewport(camera_tf, world) else {
            continue;
        };
        let measured = computed.size() * computed.inverse_scale_factor;
        let size = if measured.x > 1.0 && measured.y > 1.0 {
            measured
        } else {
            estimated_ticket_size(
                ticket.seat,
                ticket.card,
                ticket_font_size(viewport.height()),
            )
        };
        let offset = ticket_offset(head, size, viewport, ticket.seat, ticket.shared_base);
        node.margin = UiRect {
            left: px(offset.x),
            top: px(offset.y),
            ..default()
        };
    }
}

pub(super) fn base_position(base: usize, seat: Seat, shared: bool) -> Vec3 {
    let offset = if !shared {
        0.
    } else if seat == Seat::SanFrancisco {
        -SHARED_BASE_OFFSET
    } else {
        SHARED_BASE_OFFSET
    };
    harbor::BASES[base] + Vec3::new(offset, BASE_TOP_Y, 0.)
}

pub(super) fn pin_control_name(seat: Seat, base: u8) -> SeatName {
    let club = match seat {
        Seat::SanFrancisco => "sf",
        Seat::NewYork => "ny",
    };
    SeatName::Component(format!("runner-pin-{club}-{}", base + 1))
}

pub(super) fn pin_accessible_label(seat: Seat, base: u8, runner: Runner) -> String {
    let base_word = ["First", "Second", "Third"][usize::from(base)];
    let name = Player::describe(runner.card).map_or("Runner", |player| player.name);
    format!(
        "{base_word} base, {}, {name}, {}",
        field::club_name(seat),
        runner.speed.label()
    )
}

pub(super) fn spawn_runners(
    commands: &mut Commands,
    scenes: &PinScenes,
    view: &Observation,
    field_view: &FieldView,
    viewer: Seat,
    marker: impl Component + Copy,
) {
    for base in 0..3 {
        let [sf, ny] = field_view.diamonds.map(|diamond| diamond.bases[base]);
        let shared_base = sf.is_some() && ny.is_some();
        for (seat, runner) in [(Seat::SanFrancisco, sf), (Seat::NewYork, ny)] {
            let Some(runner) = runner else {
                continue;
            };
            let base_index = base as u8;
            let pos = base_position(base, seat, shared_base);
            let region = Region {
                target: Target::new(view, Source::RunnerPin(seat, base_index, runner.card)),
                part: Part::Face,
            };
            let label = pin_accessible_label(seat, base_index, runner);
            let name = pin_control_name(seat, base_index);
            let is_opponent = seat != viewer;
            let pin_scene = scenes.for_speed(runner.speed);
            let rim_scene = is_opponent.then(|| scenes.opponent_rim.clone());

            commands
                .spawn((
                    marker,
                    RunnerPin {
                        seat,
                        base: base_index,
                        runner,
                        shared_base,
                    },
                    Transform::from_translation(pos),
                    Visibility::default(),
                    Hovered::default(),
                    region,
                    controls::accessible_button(&label),
                    Control::new(name, label, controls::Input::ReadCard(region), Color::NONE),
                ))
                .observe(controls::click)
                .with_children(|pin| {
                    pin.spawn(WorldAssetRoot(pin_scene));
                    if let Some(rim) = rim_scene {
                        pin.spawn((OpponentRim, WorldAssetRoot(rim)));
                    }
                });
        }
    }
}

#[derive(Clone)]
pub(super) struct PinScenes {
    pub(super) slow: Handle<WorldAsset>,
    pub(super) average: Handle<WorldAsset>,
    pub(super) fast: Handle<WorldAsset>,
    pub(super) opponent_rim: Handle<WorldAsset>,
}

impl PinScenes {
    pub(super) fn for_speed(&self, speed: RunnerSpeed) -> Handle<WorldAsset> {
        match speed {
            RunnerSpeed::Slow => self.slow.clone(),
            RunnerSpeed::Average => self.average.clone(),
            RunnerSpeed::Fast => self.fast.clone(),
        }
    }
}

#[derive(Resource)]
pub(super) enum Pins {
    Loading([Handle<WorldAsset>; SCENE_COUNT]),
    Ready(PinScenes),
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
            include_bytes!("../../assets/stadium/turned-pin.glb").as_slice(),
        );
    let server = app.world().resource::<AssetServer>();
    let scenes = std::array::from_fn(|index| server.load(scene_path(index)));
    app.insert_resource(Pins::Loading(scenes))
        .add_systems(PreUpdate, check);
}

fn check(mut pins: ResMut<Pins>, server: Res<AssetServer>, scenes: Res<Assets<WorldAsset>>) {
    let Pins::Loading(handles) = &*pins else {
        return;
    };
    let ids: Vec<_> = handles.iter().map(|handle| handle.id().untyped()).collect();
    let report = required_assets(&server, &ids, |id| {
        id.try_typed::<WorldAsset>()
            .is_ok_and(|typed| scenes.contains(typed))
    });
    if report.loaded {
        let [slow, average, fast, opponent_rim] = handles.clone();
        *pins = Pins::Ready(PinScenes {
            slow,
            average,
            fast,
            opponent_rim,
        });
    } else if !report.failures.is_empty() {
        *pins = Pins::Failed(format!(
            "Turned runner pins could not open. {}",
            report.failures.join("\n")
        ));
    }
}

pub(super) fn ready(pins: Option<Res<Pins>>) -> bool {
    matches!(pins.as_deref(), Some(Pins::Ready(_)))
}

pub(super) fn report_failure(pins: Res<Pins>, mut exit: MessageWriter<AppExit>) {
    if let Pins::Failed(error) = &*pins {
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
    fn the_turned_pins_admit_all_four_scenes_and_report_a_missing_scene() {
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
            matches!(app.world().resource::<Pins>(), Pins::Ready(_)),
            "All four embedded Turned pin scenes (Slow, Average, Fast, OpponentRim) must load"
        );

        let missing = app.world().resource::<AssetServer>().load(scene_path(4));
        let ready = match app.world().resource::<Pins>() {
            Pins::Ready(scenes) => scenes.clone(),
            _ => unreachable!(),
        };
        app.insert_resource(Pins::Loading([
            ready.slow,
            ready.average,
            ready.fast,
            missing,
        ]));
        finish_loading(&mut app);
        match app.world().resource::<Pins>() {
            Pins::Failed(error) => {
                assert!(error.contains("Turned runner pins could not open"));
                assert!(error.contains("turned-pin.glb#Scene4"));
            }
            _ => panic!("A missing Turned pin GLB scene must be reported"),
        }
    }

    fn dummy_scenes() -> PinScenes {
        let mut assets = Assets::<WorldAsset>::default();
        PinScenes {
            slow: assets.add(WorldAsset::new(World::new())),
            average: assets.add(WorldAsset::new(World::new())),
            fast: assets.add(WorldAsset::new(World::new())),
            opponent_rim: assets.add(WorldAsset::new(World::new())),
        }
    }

    fn card(id: &str, instance: u8) -> Card {
        Card {
            identity: id.parse().unwrap(),
            instance,
        }
    }

    #[test]
    fn shared_base_offsets_both_clubs_and_marks_only_the_viewing_seats_opponent() {
        let dir = tempfile::tempdir().unwrap();
        let game = baseball_highlights_unfolded::Game::open_glove_review(
            dir.path().join("glove.json"),
            baseball_highlights_unfolded::GloveReview::Maris,
        )
        .unwrap();
        let sf_fast = Runner {
            card: card("FA-065", 10),
            speed: RunnerSpeed::Fast,
        };
        let sf_avg = Runner {
            card: card("ST-001", 11),
            speed: RunnerSpeed::Average,
        };
        let ny_slow = Runner {
            card: card("FA-067", 12),
            speed: RunnerSpeed::Slow,
        };
        let scenes = dummy_scenes();

        for viewer in [Seat::SanFrancisco, Seat::NewYork] {
            let view = game.observe(viewer);
            let mut field_view = view.field.clone().unwrap();
            field_view.diamonds[0].bases = [Some(sf_avg), Some(sf_fast), None];
            field_view.diamonds[1].bases = [None, Some(ny_slow), None];

            let mut world = World::new();
            {
                let mut commands = world.commands();
                spawn_runners(
                    &mut commands,
                    &scenes,
                    &view,
                    &field_view,
                    viewer,
                    super::super::stage::Scene,
                );
            }
            world.flush();

            let mut pins_found = Vec::new();
            let mut q = world.query::<(
                Entity,
                &RunnerPin,
                &Transform,
                &Control,
                &Region,
                &Children,
                Option<&ChildOf>,
            )>();
            for (entity, pin, tf, control, region, children, parent) in q.iter(&world) {
                assert!(
                    parent.is_none(),
                    "Pin root must be in world space for LabelAnchor"
                );
                assert_eq!(tf.scale, Vec3::ONE);
                let has_rim = children
                    .iter()
                    .any(|child| world.get::<OpponentRim>(child).is_some());
                let pin_scenes: Vec<_> = children
                    .iter()
                    .filter_map(|child| world.get::<WorldAssetRoot>(child).map(|r| r.0.clone()))
                    .collect();
                pins_found.push((
                    entity,
                    *pin,
                    tf.translation,
                    control.name().clone(),
                    control.label().to_string(),
                    *region,
                    has_rim,
                    pin_scenes,
                ));
            }
            assert_eq!(pins_found.len(), 3);

            let find = |seat, base| {
                pins_found
                    .iter()
                    .find(|(_, p, ..)| p.seat == seat && p.base == base)
                    .unwrap()
            };
            let sf_1b = find(Seat::SanFrancisco, 0);
            let sf_2b = find(Seat::SanFrancisco, 1);
            let ny_2b = find(Seat::NewYork, 1);

            // Solo 1B is centered on first base.
            assert!((sf_1b.2.x - harbor::BASES[0].x).abs() < 1e-4);
            assert!(!sf_1b.1.shared_base);

            // Shared 2B offsets both clubs cleanly on opposite sides of second base.
            assert!(sf_2b.1.shared_base && ny_2b.1.shared_base);
            assert!((sf_2b.2.x - (harbor::BASES[1].x - SHARED_BASE_OFFSET)).abs() < 1e-4);
            assert!((ny_2b.2.x - (harbor::BASES[1].x + SHARED_BASE_OFFSET)).abs() < 1e-4);

            // Full speed colors for both clubs regardless of viewer seat.
            assert!(sf_1b.7.contains(&scenes.average));
            assert!(sf_2b.7.contains(&scenes.fast));
            assert!(ny_2b.7.contains(&scenes.slow));

            // Only the viewing seat's opponent carries the distinct outer rim.
            assert_eq!(sf_1b.6, viewer != Seat::SanFrancisco);
            assert_eq!(sf_2b.6, viewer != Seat::SanFrancisco);
            assert_eq!(ny_2b.6, viewer != Seat::NewYork);

            // Distinct control names and accessible labels naming base, club, player name, and speed.
            assert_eq!(sf_1b.3, SeatName::Component("runner-pin-sf-1".into()));
            assert_eq!(sf_2b.3, SeatName::Component("runner-pin-sf-2".into()));
            assert_eq!(ny_2b.3, SeatName::Component("runner-pin-ny-2".into()));
            assert!(sf_2b.4.contains("Second base"));
            assert!(sf_2b.4.contains("San Francisco"));
            assert!(sf_2b.4.contains("Frankie Foxx"));
            assert!(sf_2b.4.contains("Fast"));
            assert!(ny_2b.4.contains("Second base"));
            assert!(ny_2b.4.contains("New York"));
            assert!(ny_2b.4.contains("Mickey Maris"));
            assert!(ny_2b.4.contains("Slow"));
        }
    }

    #[test]
    fn two_runners_from_one_card_get_distinct_pin_targets() {
        let dir = tempfile::tempdir().unwrap();
        let game = baseball_highlights_unfolded::Game::open_glove_review(
            dir.path().join("same-card.json"),
            baseball_highlights_unfolded::GloveReview::Maris,
        )
        .unwrap();
        let view = game.observe(Seat::SanFrancisco);
        let shared_card = card("FA-067", 42);
        let runner = Runner {
            card: shared_card,
            speed: RunnerSpeed::Average,
        };
        let mut field_view = view.field.clone().unwrap();
        field_view.diamonds[0].bases = [None, None, None];
        field_view.diamonds[1].bases = [Some(runner), Some(runner), None];

        let scenes = dummy_scenes();
        let mut world = World::new();
        {
            let mut commands = world.commands();
            spawn_runners(
                &mut commands,
                &scenes,
                &view,
                &field_view,
                Seat::SanFrancisco,
                super::super::stage::Scene,
            );
        }
        world.flush();

        let mut targets: Vec<_> = world
            .query::<(&RunnerPin, &Control, &Region)>()
            .iter(&world)
            .map(|(pin, control, region)| (*pin, control.name().clone(), *region))
            .collect();
        targets.sort_by_key(|(pin, ..)| pin.base);
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].0.runner.card, shared_card);
        assert_eq!(targets[1].0.runner.card, shared_card);
        assert_ne!(targets[0].1, targets[1].1);
        assert_ne!(targets[0].2, targets[1].2);
    }

    #[test]
    fn backdrop_meshes_ignore_picking_so_runner_pins_pick_cleanly() {
        use bevy::picking::prelude::Pickable;
        let mut app = App::new();
        app.add_systems(Update, super::super::stage::ignore_backdrop_picking);
        let backdrop_mesh = app
            .world_mut()
            .spawn(super::super::stage::Backdrop::Harbor)
            .with_child(Mesh3d::default())
            .id();
        let mesh_child = app
            .world()
            .get::<Children>(backdrop_mesh)
            .unwrap()
            .iter()
            .next()
            .unwrap();
        let pin_mesh = app.world_mut().spawn(Mesh3d::default()).id();

        app.update();
        assert_eq!(
            app.world().get::<Pickable>(mesh_child),
            Some(&Pickable::IGNORE),
            "Backdrop descendant meshes must ignore picking"
        );
        assert!(
            app.world().get::<Pickable>(pin_mesh).is_none(),
            "Non-backdrop meshes remain pickable"
        );
    }

    #[test]
    fn ticket_offset_keeps_ticket_inside_viewport_and_clear_of_shared_base_partner() {
        let viewport = Rect::new(20., 80., 600., 420.);
        let size = Vec2::new(150., 28.);

        // Shared base: SF (left pin) places ticket to its left; NY (right pin) to its right.
        let sf_head = Vec2::new(300., 240.);
        let ny_head = Vec2::new(324., 240.);
        let sf_off = ticket_offset(sf_head, size, viewport, Seat::SanFrancisco, true);
        let ny_off = ticket_offset(ny_head, size, viewport, Seat::NewYork, true);
        let sf_rect = Rect::from_corners(sf_head + sf_off, sf_head + sf_off + size);
        let ny_rect = Rect::from_corners(ny_head + ny_off, ny_head + ny_off + size);

        assert!(
            sf_rect.max.x < sf_head.x,
            "SF shared-base ticket must stay left of SF pin, clear of NY pin: {sf_rect:?}"
        );
        assert!(
            ny_rect.min.x > ny_head.x,
            "NY shared-base ticket must stay right of NY pin, clear of SF pin: {ny_rect:?}"
        );
        assert!(sf_rect.max.y < sf_head.y && ny_rect.max.y < ny_head.y);

        // Near left, right, and top viewport edges: ticket stays completely inside viewport.
        for (head, seat, shared) in [
            (Vec2::new(26., 200.), Seat::SanFrancisco, true),
            (Vec2::new(590., 200.), Seat::NewYork, true),
            (Vec2::new(300., 90.), Seat::SanFrancisco, false),
            (Vec2::new(35., 92.), Seat::NewYork, false),
        ] {
            let off = ticket_offset(head, size, viewport, seat, shared);
            let rect = Rect::from_corners(head + off, head + off + size);
            assert!(
                rect.min.x >= viewport.min.x
                    && rect.max.x <= viewport.max.x
                    && rect.min.y >= viewport.min.y
                    && rect.max.y <= viewport.max.y,
                "Ticket {rect:?} must stay within viewport {viewport:?} for head {head:?}"
            );
        }
    }

    #[test]
    fn scorekeeper_ticket_tracks_originating_player_ignores_picking_and_hides_off_stadium() {
        use crate::tabletop::{
            card_focus,
            controls::Selection,
            test_support::{press, tabletop},
        };
        use baseball_highlights_unfolded::{Action, Decision, Game};
        use bevy::input::keyboard::Key;

        // Seed 11 plays [15, 52, 14, 47] reaches Pick Off with SF runners on 1B (card 14) and 2B (card 15),
        // while the active cards are 14 (SF) and 47 (NY) so 2B's runner outlasted its active card!
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("changed-active.json");
        let mut game = Game::open_game_one(&path, Some(11)).unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            game.submit(game.observe(seat).submission(Action::KeepSix))
                .unwrap();
        }
        for (serial, seat) in [15_u8, 52, 14, 47]
            .into_iter()
            .zip([Seat::SanFrancisco, Seat::NewYork].into_iter().cycle())
        {
            let view = game.observe(seat);
            let Some(Decision::PlayCard { hand, .. }) = &view.decision else {
                panic!("expected {seat:?} to play starter {serial}");
            };
            let card = hand
                .iter()
                .find(|p| p.card.identity.serial() == serial)
                .unwrap()
                .card;
            game.submit(view.submission(Action::PlayCard { card }))
                .unwrap();
        }
        let view = game.observe(Seat::NewYork);
        let field_view = view.field.as_ref().unwrap();
        let second_runner = field_view.diamonds[0].bases[1].expect("runner on 2B");
        let expected_name = Player::describe(second_runner.card).unwrap().name;
        assert_ne!(
            second_runner.card,
            field_view.play.unwrap().batter.card,
            "Runner on 2B must outlast the currently active batter card"
        );

        let faces = view
            .rosters
            .iter()
            .flat_map(|r| &r.in_play)
            .map(|p| p.card.identity)
            .chain(view.offers.iter().map(|o| o.player.card.identity))
            .collect::<Vec<_>>();
        let (mut app, window) = tabletop(game, Seat::NewYork, faces);
        app.insert_resource(Pins::Ready(dummy_scenes()));
        app.add_systems(
            Update,
            (
                controls::draw,
                stage::draw,
                card_focus::interact,
                present_ticket,
            )
                .chain(),
        );
        app.update();

        // Tab until we focus the 2B runner pin (SF, base 1).
        let target_region = Region {
            target: Target::new(
                &view,
                Source::RunnerPin(Seat::SanFrancisco, 1, second_runner.card),
            ),
            part: Part::Face,
        };
        let mut reached = false;
        for _ in 0..16 {
            press(&mut app, window, KeyCode::Tab, Key::Tab);
            app.update();
            if app.world().resource::<Interaction>().focus() == Some(target_region) {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab must reach the second-base runner pin");

        // Verify Scorekeeper ticket spawned with LabelAnchor, Pickable::IGNORE, club + originating player name.
        {
            let world = app.world_mut();
            let tickets: Vec<_> = world
                .query::<(Entity, &ScorekeeperTicket, &LabelAnchor, &Pickable)>()
                .iter(world)
                .map(|(e, t, a, p)| (e, *t, *a, *p))
                .collect();
            assert_eq!(tickets.len(), 1);
            assert_eq!(tickets[0].1.seat, Seat::SanFrancisco);
            assert_eq!(tickets[0].1.card, second_runner.card);
            assert_eq!(tickets[0].3, Pickable::IGNORE);
            assert!(matches!(
                tickets[0].2.to,
                unfolded_tabletop::label_anchor::Anchor::Entity { entity, .. }
                    if entity == tickets[0].1.pin
            ));
            let texts: Vec<_> = world
                .query::<&Text>()
                .iter(world)
                .map(|t| t.0.clone())
                .collect();
            assert!(
                texts.iter().any(|t| t == "SF"),
                "Ticket must show club abbreviation"
            );
            assert!(
                texts.iter().any(|t| t == expected_name),
                "Ticket must show originating player {expected_name}"
            );
        }

        // Pressing Enter on the focused runner pin during pending Double Play leaves choices untouched!
        let before_rev = app.world().resource::<Session>().game.revision();
        let before_bases = app.world().resource::<Interface>().runner_bases;
        press(&mut app, window, KeyCode::Enter, Key::Enter);
        app.update();
        assert_eq!(
            app.world().resource::<Session>().game.revision(),
            before_rev
        );
        assert_eq!(
            app.world().resource::<Interface>().runner_bases,
            before_bases
        );

        // Opening Buy Row hides the stadium (`!shows_stadium`) -> ticket must despawn!
        app.world_mut().resource_mut::<Interface>().selection = Some(Selection::BuyRow);
        app.update();
        app.update();
        {
            let world = app.world_mut();
            assert_eq!(
                world.query::<&ScorekeeperTicket>().iter(world).count(),
                0,
                "Scorekeeper ticket must despawn when stadium is hidden"
            );
        }

        // Close Buy Row, refocus 2B runner pin, then commit Double Play removing 2B -> stale focus & ticket clear!
        app.world_mut().resource_mut::<Interface>().selection = None;
        app.update();
        app.world_mut()
            .resource_mut::<Interaction>()
            .focus_accessible(target_region);
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&ScorekeeperTicket>()
                .iter(app.world())
                .count(),
            1
        );

        let submission = app
            .world()
            .resource::<Session>()
            .game
            .observe(Seat::NewYork)
            .submission(Action::RemoveRunners {
                bases: [false, true, false],
            });
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(submission)
            .unwrap();
        app.update();
        app.update();

        assert_eq!(
            app.world().resource::<Interaction>().focus(),
            None,
            "Stale runner focus must clear after runner removal"
        );
        assert_eq!(
            app.world_mut()
                .query::<&ScorekeeperTicket>()
                .iter(app.world())
                .count(),
            0,
            "Scorekeeper ticket must clear after runner removal"
        );
    }

    #[test]
    fn pointer_hover_on_child_mesh_opens_ticket_and_advance_clears_stale_focus() {
        use crate::tabletop::{card_focus, test_support::tabletop};
        use baseball_highlights_unfolded::{Action, Game, GloveReview};
        use bevy::picking::{backend::HitData, hover::HoverMap, pointer::PointerId};
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let game =
            Game::open_glove_review(dir.path().join("maris.json"), GloveReview::Maris).unwrap();
        let view = game.observe(Seat::SanFrancisco);
        let runner_on_2b = view.field.as_ref().unwrap().diamonds[1].bases[1].unwrap();
        let faces = view
            .rosters
            .iter()
            .flat_map(|r| &r.in_play)
            .map(|p| p.card.identity)
            .collect::<Vec<_>>();
        let (mut app, window) = tabletop(game, Seat::SanFrancisco, faces);
        app.insert_resource(Pins::Ready(dummy_scenes()));
        app.init_resource::<HoverMap>();
        app.add_systems(
            Update,
            (
                controls::draw,
                stage::draw,
                card_focus::interact,
                present_ticket,
            )
                .chain(),
        );
        app.update();

        // Spawn a descendant Mesh3d under the 2B runner pin (as WorldAssetRoot does at runtime).
        let pin_entity = {
            let world = app.world_mut();
            world
                .query::<(Entity, &RunnerPin)>()
                .iter(world)
                .find_map(|(e, pin)| (pin.seat == Seat::NewYork && pin.base == 1).then_some(e))
                .expect("NY runner pin on 2B")
        };
        let mesh_child = app
            .world_mut()
            .spawn((Mesh3d::default(), ChildOf(pin_entity)))
            .id();

        // Move pointer into the stadium and populate HoverMap with the child mesh hit.
        app.world_mut()
            .get_mut::<Window>(window)
            .unwrap()
            .set_cursor_position(Some(Vec2::new(300., 300.)));
        {
            let mut hover_map = app.world_mut().resource_mut::<HoverMap>();
            hover_map
                .entry(PointerId::Mouse)
                .or_default()
                .insert(mesh_child, HitData::new(window, 10.0, None, None));
        }
        app.update();
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(300));
        app.update();

        // Ticket is open and reading() reports the runner's club, base, card, name and speed.
        assert_eq!(
            app.world_mut()
                .query::<&ScorekeeperTicket>()
                .iter(app.world())
                .count(),
            1
        );
        let reading_json = reading(&view, app.world().resource::<Interaction>().visible())
            .expect("runner_inspection reading");
        assert_eq!(reading_json["base"], 2);
        assert_eq!(reading_json["speed"], "Average");
        assert_eq!(
            reading_json["name"],
            Player::describe(runner_on_2b.card).unwrap().name
        );

        // Cancel Maris's homer so the surviving single advances the 2B runner home (scoring)
        // and places Maris on 1B -> stale focus on 2B must clear!
        let targets = match &view.decision {
            Some(baseball_highlights_unfolded::Decision::Glove { targets }) => targets.clone(),
            _ => panic!("expected Glove decision"),
        };
        let homer_box = targets
            .iter()
            .find(|t| t.cancelled == baseball_highlights_unfolded::Hit::HomeRun)
            .unwrap()
            .target;
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .submit(view.submission(Action::CancelHit { target: homer_box }))
            .unwrap();
        app.world_mut().resource_mut::<HoverMap>().clear();
        app.update();
        app.update();

        assert_eq!(
            app.world().resource::<Interaction>().visible(),
            None,
            "Hover disclosure must clear after runner advances off 2B"
        );
        assert_eq!(
            app.world_mut()
                .query::<&ScorekeeperTicket>()
                .iter(app.world())
                .count(),
            0
        );
    }

    #[test]
    fn shared_base_pins_are_independently_focusable_by_keyboard_and_pointer() {
        use crate::tabletop::{
            card_focus,
            test_support::{press, tabletop},
        };
        use baseball_highlights_unfolded::{Game, GloveReview};
        use bevy::{
            input::keyboard::Key,
            picking::{backend::HitData, hover::HoverMap, pointer::PointerId},
        };
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let game =
            Game::open_glove_review(dir.path().join("shared.json"), GloveReview::Maris).unwrap();
        let view = game.observe(Seat::SanFrancisco);
        let faces = view
            .rosters
            .iter()
            .flat_map(|r| &r.in_play)
            .map(|p| p.card.identity)
            .collect::<Vec<_>>();
        let (mut app, window) = tabletop(game, Seat::SanFrancisco, faces);
        app.init_resource::<HoverMap>();
        app.add_systems(
            Update,
            (controls::draw, card_focus::interact, present_ticket).chain(),
        );
        app.update();

        // Spawn two runners sharing second base: SF (Fast, Frankie Foxx) and NY (Slow, Mickey Maris).
        let sf_runner = Runner {
            card: card("FA-065", 20),
            speed: RunnerSpeed::Fast,
        };
        let ny_runner = Runner {
            card: card("FA-067", 21),
            speed: RunnerSpeed::Slow,
        };
        let mut field_view = view.field.clone().unwrap();
        field_view.diamonds[0].bases = [None, Some(sf_runner), None];
        field_view.diamonds[1].bases = [None, Some(ny_runner), None];
        let scenes = dummy_scenes();
        {
            let mut commands = app.world_mut().commands();
            spawn_runners(
                &mut commands,
                &scenes,
                &view,
                &field_view,
                Seat::SanFrancisco,
                stage::Scene,
            );
        }
        app.world_mut().flush();
        app.update();

        let sf_region = Region {
            target: Target::new(
                &view,
                Source::RunnerPin(Seat::SanFrancisco, 1, sf_runner.card),
            ),
            part: Part::Face,
        };
        let ny_region = Region {
            target: Target::new(&view, Source::RunnerPin(Seat::NewYork, 1, ny_runner.card)),
            part: Part::Face,
        };

        // Keyboard Tab reaches SF on 2B, then immediately reaches NY on 2B next.
        let mut reached_sf = false;
        for _ in 0..10 {
            press(&mut app, window, KeyCode::Tab, Key::Tab);
            app.update();
            if app.world().resource::<Interaction>().focus() == Some(sf_region) {
                reached_sf = true;
                break;
            }
        }
        assert!(reached_sf, "Tab must reach SF runner on shared 2B");
        {
            let world = app.world_mut();
            let ticket = world.query::<&ScorekeeperTicket>().single(world).unwrap();
            assert_eq!(
                (ticket.seat, ticket.card, ticket.shared_base),
                (Seat::SanFrancisco, sf_runner.card, true)
            );
        }

        press(&mut app, window, KeyCode::Tab, Key::Tab);
        app.update();
        assert_eq!(
            app.world().resource::<Interaction>().focus(),
            Some(ny_region),
            "Next Tab must step cleanly to NY runner on shared 2B"
        );
        {
            let world = app.world_mut();
            let ticket = world.query::<&ScorekeeperTicket>().single(world).unwrap();
            assert_eq!(
                (ticket.seat, ticket.card, ticket.shared_base),
                (Seat::NewYork, ny_runner.card, true)
            );
        }

        // Independent pointer hover over each pin's child mesh switches the ticket cleanly.
        let (sf_entity, ny_entity) = {
            let world = app.world_mut();
            let mut pins = world.query::<(Entity, &RunnerPin)>();
            let sf = pins
                .iter(world)
                .find(|(_, p)| p.seat == Seat::SanFrancisco)
                .unwrap()
                .0;
            let ny = pins
                .iter(world)
                .find(|(_, p)| p.seat == Seat::NewYork)
                .unwrap()
                .0;
            (sf, ny)
        };
        let sf_mesh = app
            .world_mut()
            .spawn((Mesh3d::default(), ChildOf(sf_entity)))
            .id();
        let ny_mesh = app
            .world_mut()
            .spawn((Mesh3d::default(), ChildOf(ny_entity)))
            .id();

        app.world_mut()
            .get_mut::<Window>(window)
            .unwrap()
            .set_cursor_position(Some(Vec2::new(280., 300.)));
        app.world_mut()
            .resource_mut::<HoverMap>()
            .entry(PointerId::Mouse)
            .or_default()
            .insert(sf_mesh, HitData::new(window, 10.0, None, None));
        app.update();
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(300));
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&ScorekeeperTicket>()
                .single(app.world())
                .unwrap()
                .seat,
            Seat::SanFrancisco
        );

        app.world_mut()
            .get_mut::<Window>(window)
            .unwrap()
            .set_cursor_position(Some(Vec2::new(320., 300.)));
        {
            let mut map = app.world_mut().resource_mut::<HoverMap>();
            let entries = map.entry(PointerId::Mouse).or_default();
            entries.clear();
            entries.insert(ny_mesh, HitData::new(window, 10.0, None, None));
        }
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&ScorekeeperTicket>()
                .single(app.world())
                .unwrap()
                .seat,
            Seat::NewYork,
            "Switching pointer between shared-base pins immediately retargets the ticket"
        );
    }

    #[test]
    fn legal_shared_base_game_tracks_same_card_runners_and_changed_active_card() {
        use crate::tabletop::{
            card_focus,
            test_support::{press, tabletop},
        };
        use baseball_highlights_unfolded::{Action, Decision, Game};
        use bevy::input::keyboard::Key;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seed11-shared.json");
        let mut game = Game::open_game_one(&path, Some(11)).unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            game.submit(game.observe(seat).submission(Action::KeepSix))
                .unwrap();
        }
        for (serial, seat) in [15_u8, 52, 14]
            .into_iter()
            .zip([Seat::SanFrancisco, Seat::NewYork].into_iter().cycle())
        {
            let view = game.observe(seat);
            let Some(Decision::PlayCard { hand, .. }) = &view.decision else {
                panic!("expected {seat:?} to play starter {serial}");
            };
            let card = hand
                .iter()
                .find(|p| p.card.identity.serial() == serial)
                .unwrap()
                .card;
            game.submit(view.submission(Action::PlayCard { card }))
                .unwrap();
        }

        let view = game.observe(Seat::SanFrancisco);
        let field_view = view.field.as_ref().unwrap();
        let sf_1b = field_view.diamonds[0].bases[0].expect("SF runner on 1B");
        let sf_2b = field_view.diamonds[0].bases[1].expect("SF runner on 2B");
        let ny_2b = field_view.diamonds[1].bases[1].expect("NY runner on shared 2B");
        assert_eq!(
            sf_1b.card, sf_2b.card,
            "Both SF runners originate from the same card (ST-015)"
        );
        assert_eq!(sf_1b.card.identity.serial(), 15);
        assert_eq!(ny_2b.card.identity.serial(), 52);
        assert_eq!(ny_2b.speed, RunnerSpeed::Slow);

        let faces = view
            .rosters
            .iter()
            .flat_map(|r| &r.in_play)
            .map(|p| p.card.identity)
            .collect::<Vec<_>>();
        let (mut app, window) = tabletop(game, Seat::SanFrancisco, faces);
        app.insert_resource(Pins::Ready(dummy_scenes()));
        app.add_systems(
            Update,
            (
                controls::draw,
                stage::draw,
                card_focus::interact,
                present_ticket,
            )
                .chain(),
        );
        app.update();

        let expected = [
            (Seat::SanFrancisco, 0_u8, sf_1b.card, false),
            (Seat::SanFrancisco, 1_u8, sf_2b.card, true),
            (Seat::NewYork, 1_u8, ny_2b.card, true),
        ];
        let mut seen = Vec::new();
        for _ in 0..12 {
            press(&mut app, window, KeyCode::Tab, Key::Tab);
            app.update();
            if let Ok(ticket) = app
                .world_mut()
                .query::<&ScorekeeperTicket>()
                .single(app.world())
            {
                let item = (ticket.seat, ticket.base, ticket.card, ticket.shared_base);
                if !seen.contains(&item) {
                    seen.push(item);
                }
            }
        }
        assert_eq!(seen, expected);
    }

    fn finish_loading(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(app.world().resource::<Pins>(), Pins::Loading(_)) {
            assert!(
                Instant::now() < deadline,
                "Timed out loading Turned runner pins"
            );
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
