//! Paired home-gate threat shelves and Score discs authored in Blender.
use super::{
    Session,
    card_focus::{Interaction, Part, Region, Source, Target},
    controls::{self, CREAM, Control, DARK, INK, Input, Interface, Selection},
    field,
    stage::{Scene, StageCamera},
};
use accesskit::{Action as AccessibleAction, Node as AccessibleNode, Role};
use baseball_highlights_unfolded::{Decision, FieldView, Hit, Observation, Player, Seat, Threat};
use bevy::{
    a11y::AccessibilityNode,
    asset::{AssetPath, io::embedded::EmbeddedAssetRegistry},
    camera::RenderTarget,
    gltf::GltfAssetLabel,
    picking::{
        backend::{HitData, PointerHits},
        hover::{HoverMap, Hovered},
        pointer::{PointerId, PointerLocation},
        prelude::Pickable,
    },
    prelude::*,
    window::PrimaryWindow,
};
use serde_json::{Value, json};
use std::path::Path;
use unfolded_tabletop::{
    label_anchor::LabelAnchor, loading::required_assets, seat::Name as SeatName,
};

const GLB: &str = "stadium/threat-shelves.glb";

const SCENE_DISC_1B: usize = 0;
const SCENE_DISC_2B: usize = 1;
const SCENE_DISC_3B: usize = 2;
const SCENE_DISC_HIGHLIGHT: usize = 3;
const SCENE_DISC_HR: usize = 4;
const SCENE_DISC_WALK: usize = 5;
const SCENE_ORDINAL_1: usize = 6;
const SCENE_ORDINAL_2: usize = 7;
const SCENE_ORDINAL_3: usize = 8;
const SCENE_PENNANT_NY: usize = 9;
const SCENE_PENNANT_SF: usize = 10;
const SCENE_SHELF_1: usize = 11;
const SCENE_SHELF_2: usize = 12;
const SCENE_SHELF_3: usize = 13;
const SCENE_COUNT: usize = 14;

/// Shared shelf coordinates in Harbor Arcade meters (Bevy +X right, -Z center, +Y up).
/// The 68 ft open home gate spans X in [-10.363, +10.363] and the stone apron ends at Z = +11.89.
pub(super) const SHELF_Z: f32 = 17.5;
pub(super) const SHELF_DECK_Y: f32 = 0.45;
pub(super) const SF_LEFT_X: f32 = -52.3;
pub(super) const NY_LEFT_X: f32 = 9.0;
pub(super) const PENNANT_OFFSET_X: f32 = 7.2;
pub(super) const FIRST_SLOT_OFFSET_X: f32 = 18.45;
pub(super) const SLOT_PITCH_X: f32 = 9.5;
pub(super) const ORDINAL_OFFSET: Vec3 = Vec3::new(3.15, 0.0, 2.95);
pub(super) const SHELF_WIDTHS: [f32; 3] = [24.3, 33.8, 43.3];

#[derive(Clone)]
pub(super) struct ShelfAssets {
    scenes: [Handle<WorldAsset>; SCENE_COUNT],
}

impl ShelfAssets {
    pub(super) fn shelf(&self, slots: usize) -> Handle<WorldAsset> {
        match slots.clamp(1, 3) {
            1 => self.scenes[SCENE_SHELF_1].clone(),
            2 => self.scenes[SCENE_SHELF_2].clone(),
            _ => self.scenes[SCENE_SHELF_3].clone(),
        }
    }

    pub(super) fn pennant(&self, seat: Seat) -> Handle<WorldAsset> {
        match seat {
            Seat::SanFrancisco => self.scenes[SCENE_PENNANT_SF].clone(),
            Seat::NewYork => self.scenes[SCENE_PENNANT_NY].clone(),
        }
    }

    pub(super) fn disc(&self, hit: Hit) -> Handle<WorldAsset> {
        match hit {
            Hit::Single => self.scenes[SCENE_DISC_1B].clone(),
            Hit::Double => self.scenes[SCENE_DISC_2B].clone(),
            Hit::Triple => self.scenes[SCENE_DISC_3B].clone(),
            Hit::HomeRun => self.scenes[SCENE_DISC_HR].clone(),
            Hit::Walk => self.scenes[SCENE_DISC_WALK].clone(),
        }
    }

    pub(super) fn highlight(&self) -> Handle<WorldAsset> {
        self.scenes[SCENE_DISC_HIGHLIGHT].clone()
    }

    pub(super) fn ordinal(&self, number: u8) -> Option<Handle<WorldAsset>> {
        match number {
            1 => Some(self.scenes[SCENE_ORDINAL_1].clone()),
            2 => Some(self.scenes[SCENE_ORDINAL_2].clone()),
            3 => Some(self.scenes[SCENE_ORDINAL_3].clone()),
            _ => None,
        }
    }
}

#[derive(Resource)]
pub(super) enum Shelves {
    Loading(Vec<Handle<WorldAsset>>),
    Ready(Box<ShelfAssets>),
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
            include_bytes!("../../assets/stadium/threat-shelves.glb").as_slice(),
        );
    let server = app.world().resource::<AssetServer>();
    let scenes = (0..SCENE_COUNT)
        .map(|i| server.load(scene_path(i)))
        .collect();
    app.insert_resource(Shelves::Loading(scenes))
        .add_systems(PreUpdate, check);
}

fn check(mut shelves: ResMut<Shelves>, server: Res<AssetServer>, scenes: Res<Assets<WorldAsset>>) {
    let Shelves::Loading(pending) = &*shelves else {
        return;
    };
    let ids: Vec<_> = pending.iter().map(|handle| handle.id().untyped()).collect();
    let report = required_assets(&server, &ids, |id| {
        scenes.contains(id.typed::<WorldAsset>())
    });
    if report.loaded {
        let ready: [Handle<WorldAsset>; SCENE_COUNT] = pending
            .clone()
            .try_into()
            .expect("the threat shelf loader queues all 14 scenes");
        *shelves = Shelves::Ready(Box::new(ShelfAssets { scenes: ready }));
    } else if !report.failures.is_empty() {
        *shelves = Shelves::Failed(format!(
            "Threat shelves could not open. {}",
            report.failures.join("\n")
        ));
    }
}

pub(super) fn ready(shelves: Option<Res<Shelves>>) -> bool {
    matches!(shelves.as_deref(), Some(Shelves::Ready(_)))
}

pub(super) fn report_failure(shelves: Res<Shelves>, mut exit: MessageWriter<AppExit>) {
    if let Shelves::Failed(error) = &*shelves {
        eprintln!("{error}");
        exit.write(AppExit::error());
    }
}

/// Marker on the 3D shelf tray and club pennant entities.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ThreatShelf {
    pub(super) seat: Seat,
}

/// Interactive 3D Score disc for one public threatened hit box.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub(super) struct ThreatDisc {
    pub(super) slot: DiscSlot,
}

/// 3D focus/hover highlight ring around the active Score disc.
#[derive(Component)]
pub(super) struct DiscHighlight;

/// World-anchored Scorekeeper tooltip for the focused/hovered Score disc.
#[derive(Component)]
pub(super) struct DiscTicket;

/// One club's visible shelf entry for a single public threatened hit box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DiscSlot {
    pub(super) seat: Seat,
    pub(super) slot: u8,
    pub(super) threat: Threat,
    /// True when this club's queue has more than one box of the same hit kind.
    pub(super) repeated: bool,
    pub(super) world_pos: Vec3,
}

/// One club's visible shelf. Empty queues produce no shelf.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ClubShelf {
    pub(super) seat: Seat,
    pub(super) left_x: f32,
    pub(super) width: f32,
    pub(super) pennant_pos: Vec3,
    pub(super) discs: Vec<DiscSlot>,
}

pub(super) fn shelf_left_x(seat: Seat) -> f32 {
    match seat {
        Seat::SanFrancisco => SF_LEFT_X,
        Seat::NewYork => NY_LEFT_X,
    }
}

/// Partition public threats into stable screen-side shelves: SF on the left, NY on
/// the right, each in printed left-to-right order. Empty shelves are omitted.
pub(super) fn queues(view: &FieldView) -> Vec<ClubShelf> {
    let mut by_club: [Vec<Threat>; 2] = [Vec::new(), Vec::new()];
    if let Some(cards) = view.extra_pair {
        for &threat in &view.threatened {
            if threat.target.card == cards[0] {
                by_club[0].push(threat);
            } else if threat.target.card == cards[1] {
                by_club[1].push(threat);
            }
        }
    } else if !view.threatened.is_empty() {
        let side = match view.batting {
            Seat::SanFrancisco => 0,
            Seat::NewYork => 1,
        };
        by_club[side].extend_from_slice(&view.threatened);
    }

    let mut shelves = Vec::new();
    for (seat, threats) in [Seat::SanFrancisco, Seat::NewYork].into_iter().zip(by_club) {
        if threats.is_empty() {
            continue;
        }
        let left_x = shelf_left_x(seat);
        let width = SHELF_WIDTHS[threats.len().clamp(1, 3) - 1];
        let pennant_pos = Vec3::new(left_x + PENNANT_OFFSET_X, SHELF_DECK_Y, SHELF_Z);
        let discs = threats
            .iter()
            .enumerate()
            .map(|(slot, &threat)| {
                let repeated = threats
                    .iter()
                    .filter(|other| other.hit == threat.hit)
                    .count()
                    > 1;
                let x = left_x + FIRST_SLOT_OFFSET_X + slot as f32 * SLOT_PITCH_X;
                DiscSlot {
                    seat,
                    slot: slot as u8,
                    threat,
                    repeated,
                    world_pos: Vec3::new(x, SHELF_DECK_Y, SHELF_Z),
                }
            })
            .collect();
        shelves.push(ClubShelf {
            seat,
            left_x,
            width,
            pennant_pos,
            discs,
        });
    }
    shelves
}

/// Spawn the paired home-gate shelves and interactive Score discs for `field`.
pub(super) fn spawn_shelves(
    commands: &mut Commands,
    assets: Option<&ShelfAssets>,
    view: &Observation,
    field: &FieldView,
) {
    for shelf in queues(field) {
        let mut tray = commands.spawn((
            Scene,
            ThreatShelf { seat: shelf.seat },
            Transform::from_xyz(shelf.left_x, 0., SHELF_Z),
            Visibility::Visible,
            Pickable::IGNORE,
        ));
        if let Some(assets) = assets {
            tray.insert(WorldAssetRoot(assets.shelf(shelf.discs.len())));
        }

        let mut pennant = commands.spawn((
            Scene,
            ThreatShelf { seat: shelf.seat },
            Transform::from_translation(shelf.pennant_pos),
            Visibility::Visible,
            Pickable::IGNORE,
        ));
        if let Some(assets) = assets {
            pennant.insert(WorldAssetRoot(assets.pennant(shelf.seat)));
        }

        let glove_targets = match &view.decision {
            Some(Decision::Glove { targets }) => targets.as_slice(),
            _ => &[],
        };
        for disc in shelf.discs {
            let region = Region {
                target: Target::new(view, Source::ThreatDisc(disc.seat, disc.threat.target)),
                part: Part::Face,
            };
            let eligible = glove_targets
                .iter()
                .find(|preview| preview.target == disc.threat.target);
            let (label, input) = if let Some(preview) = eligible {
                (
                    format!(
                        "{} - {}",
                        disc_accessible_label(disc),
                        field::glove::preview_accessible_label(field, preview),
                    ),
                    Input::Inspect(Selection::Glove(Target::new(
                        view,
                        Source::GloveBox(disc.threat.target),
                    ))),
                )
            } else {
                (disc_accessible_label(disc), Input::ReadCard(region))
            };
            let mut accessible = AccessibleNode::new(Role::Button);
            accessible.set_label(label.as_str());
            accessible.add_action(AccessibleAction::Click);
            let name = SeatName::Component(format!(
                "threat-disc-{}-box-{}",
                disc.seat.abbreviation().to_lowercase(),
                disc.threat.target.number,
            ));
            let mut entity = commands.spawn((
                Scene,
                ThreatDisc { slot: disc },
                Transform::from_translation(disc.world_pos),
                Visibility::Visible,
                region,
                Hovered::default(),
                AccessibilityNode::from(accessible),
                Control::disc(name, label, input),
            ));
            entity.observe(controls::click);
            if let Some(assets) = assets {
                entity.insert(WorldAssetRoot(assets.disc(disc.threat.hit)));
                if disc.repeated
                    && let Some(ordinal) = assets.ordinal(disc.threat.target.number)
                {
                    entity.with_children(|parent| {
                        parent.spawn((
                            Transform::from_translation(ORDINAL_OFFSET),
                            Visibility::Visible,
                            WorldAssetRoot(ordinal),
                        ));
                    });
                }
            }
        }
    }
}

/// Propagate 3D mesh hits under `WorldAssetRoot` up to the owning `ThreatDisc`'s
/// `Hovered` component so `card_focus::interact` handles pointer dwell uniformly.
pub(super) fn sync_hover(
    mut commands: Commands,
    hover: Option<Res<HoverMap>>,
    parents: Query<&ChildOf>,
    ui: Query<(), With<Node>>,
    interface: Res<Interface>,
    board: Query<&field::Layout>,
    discs: Query<(Entity, &Hovered), With<ThreatDisc>>,
) {
    let Some(hover) = hover else {
        return;
    };
    let shows_stadium = board
        .single()
        .map_or(true, |layout| layout.shows_stadium(&interface));
    let mut hit_disc = None;
    if shows_stadium && let Some(hits) = hover.get(&PointerId::Mouse) {
        let over_ui = hits.keys().any(|entity| ui.contains(*entity));
        if !over_ui {
            'hits: for &entity in hits.keys() {
                let mut current = Some(entity);
                while let Some(node) = current {
                    if discs.contains(node) {
                        hit_disc = Some(node);
                        break 'hits;
                    }
                    current = parents.get(node).ok().map(ChildOf::parent);
                }
            }
        }
    }
    for (entity, hovered) in &discs {
        let next = hit_disc == Some(entity);
        if hovered.get() != next {
            commands.entity(entity).insert(Hovered(next));
        }
    }
}

const DISC_PICK_RADIUS: f32 = 4.0;
const DISC_PICK_HEIGHT: f32 = 0.65;

fn ray_disc_hit(ray: Ray3d, base: Vec3) -> Option<(f32, Vec3)> {
    let center = base + Vec3::Y * DISC_PICK_HEIGHT;
    let oc = ray.origin - center;
    let dir = *ray.direction;
    let b = oc.dot(dir);
    let c = oc.length_squared() - DISC_PICK_RADIUS * DISC_PICK_RADIUS;
    let discriminant = b * b - c;
    if discriminant < 0. {
        return None;
    }
    let root = discriminant.sqrt();
    let t = if -b - root > 0. {
        -b - root
    } else if -b + root > 0. {
        -b + root
    } else {
        return None;
    };
    Some((t, ray.origin + dir * t))
}

/// Picking backend for 3D stadium shelf Score discs. Raycasts each pointer through
/// `StageCamera` against every live `ThreatDisc` so hover, primary click and
/// `AgentTable` targeting work directly through `bevy_picking`.
pub(super) fn pick_discs(
    pointers: Query<(&PointerId, &PointerLocation)>,
    cameras: Query<(Entity, &Camera, &GlobalTransform, &RenderTarget), With<StageCamera>>,
    windows: Query<Entity, With<PrimaryWindow>>,
    discs: Query<(Entity, &ThreatDisc)>,
    mut output: MessageWriter<PointerHits>,
) {
    let Ok((camera_entity, camera, camera_transform, target)) = cameras.single() else {
        return;
    };
    if !camera.is_active {
        return;
    }
    let primary = windows.single().ok();
    let Some(normalized_target) = target.normalize(primary) else {
        return;
    };
    let viewport_rect = camera.logical_viewport_rect();
    for (pointer_id, pointer_location) in &pointers {
        let Some(location) = pointer_location.location() else {
            continue;
        };
        if location.target != normalized_target {
            continue;
        }
        if let Some(rect) = viewport_rect
            && !rect.contains(location.position)
        {
            continue;
        }
        let Ok(ray) = camera.viewport_to_world(camera_transform, location.position) else {
            continue;
        };
        let mut picks = Vec::new();
        for (entity, disc) in &discs {
            if let Some((depth, point)) = ray_disc_hit(ray, disc.slot.world_pos) {
                picks.push((
                    entity,
                    HitData::new(camera_entity, depth, Some(point), Some(Vec3::Y)),
                ));
            }
        }
        if !picks.is_empty() {
            picks.sort_by(|a, b| a.1.depth.total_cmp(&b.1.depth));
            output.write(PointerHits::new(*pointer_id, picks, camera.order as f32));
        }
    }
}

/// Project a 3D `ThreatDisc` into window-logical coordinates for `AgentTable`.
pub(super) fn disc_target(
    world: &mut World,
    entity: Entity,
    viewport: Option<Vec2>,
) -> Option<(Vec2, bool)> {
    let slot = world.get::<ThreatDisc>(entity)?.slot;
    let (camera, transform) = world
        .query_filtered::<(&Camera, &GlobalTransform), With<StageCamera>>()
        .single(world)
        .ok()?;
    if !camera.is_active {
        return None;
    }
    let pos = camera
        .world_to_viewport(transform, slot.world_pos + Vec3::Y * 0.6)
        .ok()?;
    let on_screen = camera
        .logical_viewport_rect()
        .is_some_and(|rect| rect.contains(pos))
        && viewport
            .is_none_or(|size| pos.x >= 0. && pos.y >= 0. && pos.x <= size.x && pos.y <= size.y);
    Some((pos, on_screen))
}

/// Present 3D gold rings for the selected Glove shelf disc and/or hovered/focused
/// threat disc, plus the world-anchored Scorekeeper ticket on hover/focus.
/// Always hidden/despawned when the stadium is covered.
#[allow(clippy::too_many_arguments)]
pub(super) fn present(
    mut commands: Commands,
    session: Res<Session>,
    interaction: Res<Interaction>,
    interface: Res<Interface>,
    shelves: Option<Res<Shelves>>,
    board: Query<&field::Layout>,
    discs: Query<(Entity, &ThreatDisc, &Region)>,
    highlights: Query<Entity, With<DiscHighlight>>,
    tickets: Query<Entity, With<DiscTicket>>,
    mut shown: Local<Option<(Option<(Entity, Target)>, Option<(Entity, Target)>)>>,
) {
    let layout = board.single().ok();
    let shows_stadium = layout.is_none_or(|layout| layout.shows_stadium(&interface));
    let focused = shows_stadium
        .then(|| {
            interaction
                .visible()
                .filter(|target| matches!(target.source, Source::ThreatDisc(..)))
                .and_then(|target| {
                    discs
                        .iter()
                        .find(|(_, _, region)| region.target == target)
                        .map(|(entity, disc, _)| (entity, target, disc.slot))
                })
        })
        .flatten();
    let selected = shows_stadium
        .then(|| {
            let target = interface.glove_target?;
            let Source::GloveBox(hit_box) = target.source else {
                return None;
            };
            let view = session.game.observe(session.seat);
            if !target.matches(&view) {
                return None;
            }
            discs
                .iter()
                .find(|(_, disc, _)| disc.slot.threat.target == hit_box)
                .map(|(entity, disc, _)| (entity, target, disc.slot))
        })
        .flatten();
    let expected_highlights = match (focused, selected) {
        (Some((a, _, _)), Some((b, _, _))) if a != b => 2,
        (Some(_), _) | (_, Some(_)) => 1,
        (None, None) => 0,
    };
    let next = (
        focused.map(|(entity, target, _)| (entity, target)),
        selected.map(|(entity, target, _)| (entity, target)),
    );
    if *shown == Some(next) && highlights.iter().count() == expected_highlights {
        return;
    }
    *shown = Some(next);
    for entity in &highlights {
        commands.entity(entity).despawn();
    }
    for entity in &tickets {
        commands.entity(entity).despawn();
    }
    let spawn_ring = |commands: &mut Commands, pos: Vec3| {
        let mut ring = commands.spawn((
            Scene,
            DiscHighlight,
            Transform::from_translation(pos),
            Visibility::Visible,
            Pickable::IGNORE,
        ));
        if let Some(Shelves::Ready(assets)) = shelves.as_deref() {
            ring.insert(WorldAssetRoot(assets.highlight()));
        }
    };
    if let Some((_, _, slot)) = selected {
        spawn_ring(&mut commands, slot.world_pos);
    }
    if let Some((focused_entity, _, slot)) = focused {
        if selected.is_none_or(|(selected_entity, _, _)| selected_entity != focused_entity) {
            spawn_ring(&mut commands, slot.world_pos);
        }
        let scale = layout.map_or(1., |layout| {
            (layout.stadium().height() / 603.).clamp(0.55, 2.5)
        });
        let (top, bottom) = disc_ticket_lines(slot);
        commands
            .spawn((
                DiscTicket,
                Node {
                    position_type: PositionType::Absolute,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2. * scale),
                    padding: UiRect::axes(px(10. * scale), px(6. * scale)),
                    border: UiRect::all(px(2. * scale)),
                    border_radius: BorderRadius::all(px(6. * scale)),
                    ..default()
                },
                BackgroundColor(CREAM),
                BorderColor::all(DARK),
                ZIndex(3),
                Pickable::IGNORE,
                LabelAnchor::point(slot.world_pos + Vec3::new(0., 5.5, -24.0)).within_viewport(),
            ))
            .with_children(|ticket| {
                controls::text(ticket, top, 18. * scale, INK);
                controls::text(ticket, bottom, 15. * scale, INK);
            });
    }
}

/// Structured observation of the currently inspected threat disc for `AgentTable`.
pub(super) fn reading(view: &Observation, target: Option<Target>) -> Option<Value> {
    let target = target?;
    let Source::ThreatDisc(seat, hit_box) = target.source else {
        return None;
    };
    if !target.matches(view) {
        return None;
    }
    let field = view.field.as_ref()?;
    let disc = queues(field)
        .into_iter()
        .find(|shelf| shelf.seat == seat)?
        .discs
        .into_iter()
        .find(|disc| disc.threat.target == hit_box)?;
    let player = Player::describe(disc.threat.target.card)?;
    Some(json!({
        "team": seat,
        "card": player.card,
        "name": player.name,
        "speed": disc.threat.batter.speed.label(),
        "hit": disc.threat.hit.label(),
        "box": disc.threat.target.number,
        "repeated": disc.repeated,
    }))
}

/// Accessible label for a public threat disc: always exposes full hit word, club,
/// originating player name, speed and printed box number.
pub(super) fn disc_accessible_label(slot: DiscSlot) -> String {
    let club = field::club_name(slot.seat);
    let hit = slot.threat.hit.label();
    let player = Player::describe(slot.threat.target.card).map_or("Batter", |player| player.name);
    let speed = slot.threat.batter.speed.label();
    let number = slot.threat.target.number;
    format!("{club} {hit}, box {number} - {player} ({speed})")
}

/// Short two-line Scorekeeper disc ticket lines for hover / keyboard focus.
/// Uses only ASCII characters present in Bevy's bundled default font.
pub(super) fn disc_ticket_lines(slot: DiscSlot) -> (String, String) {
    let club = slot.seat.abbreviation();
    let hit = slot.threat.hit.label();
    let top = if slot.repeated {
        format!("{club}  |  {hit} / Box {}", slot.threat.target.number)
    } else {
        format!("{club}  |  {hit}")
    };
    let player = Player::describe(slot.threat.target.card).map_or("Batter", |player| player.name);
    let speed = slot.threat.batter.speed.label();
    (top, format!("{player} / {speed}"))
}

/// Short Score disc face glyph for UI chips (`1B`, `2B`, `3B`, `HR`). Returns `None`
/// for non-hit outcomes like `Hit::Walk`, which keep their word.
pub(super) fn hit_glyph(hit: Hit) -> Option<(&'static str, Color)> {
    match hit {
        Hit::Single => Some(("1B", Color::srgb_u8(9, 109, 93))),
        Hit::Double => Some(("2B", Color::srgb_u8(154, 91, 10))),
        Hit::Triple => Some(("3B", Color::srgb_u8(112, 66, 148))),
        Hit::HomeRun => Some(("HR", Color::srgb_u8(154, 59, 98))),
        Hit::Walk => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabletop::{
        Session, card_focus,
        controls::{self, Selection},
        stage, test_support,
    };
    use baseball_highlights_unfolded::{Action, Card, Decision, Game, GloveReview, PinchHitSource};
    use bevy::{
        asset::{AssetApp, AssetPlugin},
        gltf::{Gltf, GltfPlugin},
        input::keyboard::Key,
        input_focus::InputFocus,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn the_shelves_admit_every_named_scene_and_report_a_missing_scene() {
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

        let ready = match app.world().resource::<Shelves>() {
            Shelves::Ready(assets) => (**assets).clone(),
            Shelves::Failed(error) => panic!("Embedded threat shelves failed: {error}"),
            Shelves::Loading(_) => panic!("Threat shelves remained loading"),
        };

        let gltf = app
            .world()
            .resource::<Assets<Gltf>>()
            .get(&gltf_handle)
            .expect("the embedded threat-shelves GLB decoded");
        for (name, index) in [
            ("Disc1B", SCENE_DISC_1B),
            ("Disc2B", SCENE_DISC_2B),
            ("Disc3B", SCENE_DISC_3B),
            ("DiscHighlight", SCENE_DISC_HIGHLIGHT),
            ("DiscHR", SCENE_DISC_HR),
            ("DiscWalk", SCENE_DISC_WALK),
            ("Ordinal1", SCENE_ORDINAL_1),
            ("Ordinal2", SCENE_ORDINAL_2),
            ("Ordinal3", SCENE_ORDINAL_3),
            ("PennantNY", SCENE_PENNANT_NY),
            ("PennantSF", SCENE_PENNANT_SF),
            ("Shelf1", SCENE_SHELF_1),
            ("Shelf2", SCENE_SHELF_2),
            ("Shelf3", SCENE_SHELF_3),
        ] {
            let named = gltf
                .named_scenes
                .get(name)
                .unwrap_or_else(|| panic!("Missing named Blender scene {name}"));
            assert_eq!(
                named.id(),
                ready.scenes[index].id(),
                "Scene index drift for {name}"
            );
        }

        let missing = app
            .world()
            .resource::<AssetServer>()
            .load(scene_path(SCENE_COUNT));
        app.insert_resource(Shelves::Loading(vec![missing]));
        finish_loading(&mut app);
        match app.world().resource::<Shelves>() {
            Shelves::Failed(error) => {
                assert!(error.contains("Threat shelves could not open"));
                assert!(error.contains("threat-shelves.glb#Scene14"));
            }
            _ => panic!("A missing GLB scene must be reported"),
        }
    }

    fn finish_loading(app: &mut App) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(app.world().resource::<Shelves>(), Shelves::Loading(_)) {
            assert!(
                Instant::now() < deadline,
                "Timed out loading threat shelves"
            );
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn shelves_keep_stable_sides_clear_home_channel_and_hide_empty_sides() {
        let dir = tempfile::tempdir().unwrap();
        let game =
            Game::open_glove_review(dir.path().join("maris.json"), GloveReview::Maris).unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let field = game.observe(seat).field.unwrap();
            let shelves = queues(&field);
            assert_eq!(shelves.len(), 1);
            let ny = &shelves[0];
            assert_eq!(ny.seat, Seat::NewYork);
            assert_eq!(ny.left_x, NY_LEFT_X);
            assert!(
                ny.left_x >= 9.0,
                "NY shelf must clear the open home channel"
            );
            assert_eq!(ny.discs.len(), 2);
            assert_eq!(ny.discs[0].threat.hit, Hit::Single);
            assert_eq!(ny.discs[0].threat.target.number, 1);
            assert!(!ny.discs[0].repeated);
            assert_eq!(ny.discs[1].threat.hit, Hit::HomeRun);
            assert_eq!(ny.discs[1].threat.target.number, 2);
            assert!(!ny.discs[1].repeated);
            assert!(ny.discs[0].world_pos.x < ny.discs[1].world_pos.x);
            assert_eq!(
                disc_accessible_label(ny.discs[0]),
                "New York Single, box 1 - Mickey Maris (Average)"
            );
            assert_eq!(
                disc_accessible_label(ny.discs[1]),
                "New York Home run, box 2 - Mickey Maris (Average)"
            );
        }
    }

    #[test]
    fn repeated_boxes_keep_distinct_identity_and_ordinals_for_wiffle_and_model_t() {
        let dir = tempfile::tempdir().unwrap();
        let game =
            Game::open_glove_review(dir.path().join("wiffle.json"), GloveReview::Rulebook).unwrap();
        let field = game.observe(Seat::SanFrancisco).field.unwrap();
        let shelves = queues(&field);
        assert_eq!(shelves.len(), 1);
        let discs = &shelves[0].discs;
        assert_eq!(discs.len(), 3);
        for (i, disc) in discs.iter().enumerate() {
            let number = i as u8 + 1;
            assert_eq!(disc.threat.hit, Hit::Single);
            assert_eq!(disc.threat.target.number, number);
            assert!(
                disc.repeated,
                "Wiffle's three singles must be marked repeated"
            );
            let (top, bottom) = disc_ticket_lines(*disc);
            assert_eq!(top, format!("NY  |  Single / Box {number}"));
            assert_eq!(bottom, "Wiffle / Slow");
            assert!(
                top.is_ascii() && bottom.is_ascii(),
                "Disc ticket text must stay within the bundled ASCII font glyphs"
            );
        }
        assert!(
            shelves[0].left_x >= 9.0 && shelves[0].width == SHELF_WIDTHS[2],
            "3-slot NY shelf must stay outside the open home channel"
        );
    }

    fn tied_regulation(path: &Path) -> Game {
        let mut game = Game::open_game_one(path, Some(61)).unwrap();
        let held = |game: &Game, seat: Seat, serial: u8| -> Card {
            game.observe(seat).rosters[usize::from(seat == Seat::NewYork)]
                .hand
                .as_ref()
                .unwrap()
                .iter()
                .copied()
                .find(|c| c.identity.serial() == serial)
                .unwrap()
        };
        let sf_reserve = held(&game, Seat::SanFrancisco, 11);
        game.submit(
            game.observe(Seat::SanFrancisco)
                .submission(Action::SetOnDeck { card: sf_reserve }),
        )
        .unwrap();
        let ny_reserve = held(&game, Seat::NewYork, 50);
        game.submit(
            game.observe(Seat::NewYork)
                .submission(Action::SetOnDeck { card: ny_reserve }),
        )
        .unwrap();
        for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 51)] {
            for (seat, serial) in [(Seat::SanFrancisco, sf), (Seat::NewYork, ny)] {
                let card = held(&game, seat, serial);
                game.submit(game.observe(seat).submission(Action::PlayCard { card }))
                    .unwrap();
                let view = game.observe(seat);
                let action = match &view.decision {
                    Some(Decision::Glove { targets }) => Action::CancelHit {
                        target: targets[0].target,
                    },
                    Some(Decision::RemoveRunners { .. }) => {
                        Action::RemoveRunners { bases: [false; 3] }
                    }
                    _ => continue,
                };
                game.submit(view.submission(action)).unwrap();
            }
        }
        game
    }

    #[test]
    fn visitor_save_sealed_extra_secrecy_and_two_queue_joint_reveal() {
        let dir = tempfile::tempdir().unwrap();
        let mut game = tied_regulation(&dir.path().join("tied.json"));

        // Zero-threat Visitor Save hides both shelves.
        let save_view = game.observe(Seat::SanFrancisco);
        assert!(matches!(
            save_view.decision,
            Some(Decision::VisitorSave { .. })
        ));
        assert!(queues(save_view.field.as_ref().unwrap()).is_empty());

        game.submit(save_view.submission(Action::DeclineVisitorSave))
            .unwrap();

        // Sealed extra innings: NY seals its card while SF has not yet committed.
        let ny_view = game.observe(Seat::NewYork);
        let ny_card = ny_view.rosters[1]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .copied()
            .find(|c| c.identity.serial() == 59)
            .unwrap();
        game.submit(ny_view.submission(Action::PinchHit {
            card: ny_card,
            source: PinchHitSource::OnDeck,
        }))
        .unwrap();

        // Neither seat may see any threat shelf or disc while commitments are sealed.
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let obs = game.observe(seat);
            assert_eq!(obs.extra_commitments, Some([false, true]));
            assert!(queues(obs.field.as_ref().unwrap()).is_empty());
        }

        // SF seals ST-009 (Rookie Robot, 1B/1B) -> joint reveal with NY's ST-050 (Glove).
        let sf_view = game.observe(Seat::SanFrancisco);
        let sf_card = sf_view.rosters[0]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .copied()
            .find(|c| c.identity.serial() == 9)
            .unwrap();
        game.submit(sf_view.submission(Action::PlayCard { card: sf_card }))
            .unwrap();

        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let field = game.observe(seat).field.unwrap();
            let shelves = queues(&field);
            assert_eq!(shelves.len(), 1);
            assert_eq!(shelves[0].seat, Seat::SanFrancisco);
            assert_eq!(shelves[0].left_x, SF_LEFT_X);
            assert_eq!(shelves[0].discs.len(), 2);
            assert!(
                shelves[0]
                    .discs
                    .iter()
                    .all(|d| d.repeated && d.threat.hit == Hit::Single)
            );
        }

        // Construct a two-queue joint reveal (both SF and NY threatening simultaneously):
        // SF keeps the left shelf, NY keeps the right shelf, both read left-to-right.
        let mut two_queue_field = game.observe(Seat::SanFrancisco).field.unwrap();
        let ny_batter = Card {
            identity: "FA-067".parse().unwrap(),
            instance: 201,
        };
        let sf_card_revealed = two_queue_field.extra_pair.unwrap()[0];
        two_queue_field.extra_pair = Some([sf_card_revealed, ny_batter]);
        two_queue_field.threatened.push(Threat {
            target: baseball_highlights_unfolded::HitBox {
                card: ny_batter,
                number: 1,
            },
            hit: Hit::Single,
            batter: baseball_highlights_unfolded::Runner {
                card: ny_batter,
                speed: baseball_highlights_unfolded::RunnerSpeed::Average,
            },
        });
        two_queue_field.threatened.push(Threat {
            target: baseball_highlights_unfolded::HitBox {
                card: ny_batter,
                number: 2,
            },
            hit: Hit::HomeRun,
            batter: baseball_highlights_unfolded::Runner {
                card: ny_batter,
                speed: baseball_highlights_unfolded::RunnerSpeed::Average,
            },
        });
        let both = queues(&two_queue_field);
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].seat, Seat::SanFrancisco);
        assert_eq!(both[1].seat, Seat::NewYork);
        assert!(both[0].left_x + both[0].width <= -9.0);
        assert!(both[1].left_x >= 9.0);
        assert_eq!(both[0].discs.len(), 2);
        assert_eq!(both[1].discs.len(), 2);
        assert_eq!(both[1].discs[0].threat.hit, Hit::Single);
        assert_eq!(both[1].discs[1].threat.hit, Hit::HomeRun);
    }

    #[test]
    fn headless_wiffle_discs_support_keyboard_focus_accesskit_escape_and_hide_when_covered() {
        let dir = tempfile::tempdir().unwrap();
        let game =
            Game::open_glove_review(dir.path().join("wiffle.json"), GloveReview::Rulebook).unwrap();
        let view = game.observe(Seat::SanFrancisco);
        let faces = view
            .rosters
            .iter()
            .flat_map(|r| r.in_play.iter().map(|p| p.card.identity))
            .collect::<Vec<_>>();
        let (mut app, window) = test_support::tabletop(game, Seat::SanFrancisco, faces);
        app.init_resource::<InputFocus>().add_systems(
            Update,
            (
                controls::draw,
                stage::draw,
                card_focus::interact,
                present,
                controls::accessibility_focus,
            )
                .chain(),
        );
        app.update();

        // Exactly 3 distinct ThreatDisc entities on NY's shelf, and no placeholder pawns at z = 3.2.
        let world = app.world_mut();
        let discs: Vec<_> = world
            .query::<(Entity, &ThreatDisc, &Transform, &AccessibilityNode)>()
            .iter(world)
            .map(|(e, d, t, a)| (e, d.slot, t.translation, a.label().unwrap_or("").to_owned()))
            .collect();
        assert_eq!(discs.len(), 3);
        for (_, slot, pos, label) in &discs {
            assert_eq!(slot.seat, Seat::NewYork);
            assert!((pos.z - SHELF_Z).abs() < 0.01);
            assert!(label.contains("New York Single"));
            assert!(label.contains("Wiffle (Slow)"));
            assert!(label.contains(&format!("box {}", slot.threat.target.number)));
        }
        assert_eq!(
            world.query::<&ThreatShelf>().iter(world).count(),
            2,
            "Only NY's tray and pennant are spawned; empty SF shelf stays hidden"
        );

        // Tab past the 2 In Play faces (GloveFace 0 and 1) onto Wiffle's 3 ThreatDiscs in order 1, 2, 3.
        for _ in 0..2 {
            test_support::press(&mut app, window, KeyCode::Tab, Key::Tab);
            app.update();
        }
        for expected_box in 1..=3_u8 {
            test_support::press(&mut app, window, KeyCode::Tab, Key::Tab);
            app.update();
            let focus = app.world().resource::<Interaction>().visible();
            let Some(Target {
                source: Source::ThreatDisc(seat, hit_box),
                ..
            }) = focus
            else {
                panic!("Expected ThreatDisc focus on box {expected_box}, got {focus:?}");
            };
            assert_eq!(seat, Seat::NewYork);
            assert_eq!(hit_box.number, expected_box);

            // AccessKit InputFocus points at the exact focused ThreatDisc entity.
            let focused_entity = app.world().resource::<InputFocus>().get().unwrap();
            let disc = app.world().get::<ThreatDisc>(focused_entity).unwrap();
            assert_eq!(disc.slot.threat.target.number, expected_box);

            // Anchored Scorekeeper disc ticket is spawned with Pickable::IGNORE and box ordinal.
            let world = app.world_mut();
            let tickets: Vec<_> = world
                .query_filtered::<(Entity, &Pickable), With<DiscTicket>>()
                .iter(world)
                .collect();
            assert_eq!(tickets.len(), 1);
            assert_eq!(*tickets[0].1, Pickable::IGNORE);
            let texts: Vec<_> = world
                .query::<&Text>()
                .iter(world)
                .map(|t| t.0.clone())
                .collect();
            assert!(
                texts
                    .iter()
                    .any(|t| t == &format!("NY  |  Single / Box {expected_box}"))
            );
            assert!(texts.iter().any(|t| t == "Wiffle / Slow"));
        }

        // Escape dismisses the disc ticket without committing any Glove action.
        test_support::press(&mut app, window, KeyCode::Escape, Key::Escape);
        app.update();
        let world = app.world_mut();
        assert_eq!(
            world
                .query_filtered::<Entity, With<DiscTicket>>()
                .iter(world)
                .count(),
            0
        );
        assert!(
            world
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco)
                .field
                .unwrap()
                .glove_pending
        );

        // Pointer hover dwell opens the ticket on a disc and covering the stadium clears it.
        let first_disc = world
            .query::<(Entity, &ThreatDisc)>()
            .iter(world)
            .find(|(_, d)| d.slot.threat.target.number == 1)
            .unwrap()
            .0;
        app.world_mut().entity_mut(first_disc).insert(Hovered(true));
        app.world_mut()
            .query_filtered::<&mut Window, With<bevy::window::PrimaryWindow>>()
            .single_mut(app.world_mut())
            .unwrap()
            .set_cursor_position(Some(Vec2::new(200., 200.)));
        app.update();
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(300));
        app.update();
        let world = app.world_mut();
        assert_eq!(
            world
                .query_filtered::<Entity, With<DiscTicket>>()
                .iter(world)
                .count(),
            1,
            "Hover dwell must open the anchored disc ticket"
        );

        // Opening an overlay covering the stadium clears the ticket.
        app.world_mut().resource_mut::<Interface>().selection = Some(Selection::BuyRow);
        app.update();
        let world = app.world_mut();
        assert_eq!(
            world
                .query_filtered::<Entity, With<DiscTicket>>()
                .iter(world)
                .count(),
            0,
            "Covering the stadium must hide/despawn the anchored disc ticket"
        );
    }

    #[test]
    fn sync_hover_propagates_child_mesh_hits_and_clears_when_ui_occludes() {
        use bevy::{picking::backend::HitData, platform::collections::HashMap};

        let dir = tempfile::tempdir().unwrap();
        let game =
            Game::open_glove_review(dir.path().join("maris.json"), GloveReview::Maris).unwrap();
        let view = game.observe(Seat::SanFrancisco);
        let faces = view
            .rosters
            .iter()
            .flat_map(|r| r.in_play.iter().map(|p| p.card.identity))
            .collect::<Vec<_>>();
        let (mut app, _) = test_support::tabletop(game, Seat::SanFrancisco, faces);
        app.init_resource::<HoverMap>()
            .add_systems(Update, (controls::draw, stage::draw, sync_hover).chain());
        app.update();

        // Spawn a simulated glTF child mesh under the second disc (Home run).
        let world = app.world_mut();
        let hr_disc = world
            .query::<(Entity, &ThreatDisc)>()
            .iter(world)
            .find(|(_, d)| d.slot.threat.hit == Hit::HomeRun)
            .unwrap()
            .0;
        let child_mesh = world.spawn(ChildOf(hr_disc)).id();
        let ui_node = world.spawn(Node::default()).id();
        let dummy_hit = HitData::new(Entity::PLACEHOLDER, 1.0, None, None);

        // Hovering the child mesh propagates Hovered(true) to the parent ThreatDisc.
        let mut hits = HashMap::default();
        hits.insert(child_mesh, dummy_hit.clone());
        app.world_mut()
            .resource_mut::<HoverMap>()
            .insert(PointerId::Mouse, hits.into());
        app.update();
        assert!(app.world().get::<Hovered>(hr_disc).unwrap().get());

        // When a UI Node is also under the pointer, 3D disc hover clears.
        let mut hits = HashMap::default();
        hits.insert(child_mesh, dummy_hit.clone());
        hits.insert(ui_node, dummy_hit);
        app.world_mut()
            .resource_mut::<HoverMap>()
            .insert(PointerId::Mouse, hits.into());
        app.update();
        assert!(!app.world().get::<Hovered>(hr_disc).unwrap().get());
    }

    #[test]
    fn ray_disc_hit_targets_exact_slot_without_overlapping_neighbors() {
        let slot1 = Vec3::new(NY_LEFT_X + FIRST_SLOT_OFFSET_X, SHELF_DECK_Y, SHELF_Z);
        let slot2 = Vec3::new(
            NY_LEFT_X + FIRST_SLOT_OFFSET_X + SLOT_PITCH_X,
            SHELF_DECK_Y,
            SHELF_Z,
        );
        let origin = Vec3::new(0., 120., 140.);
        let ray_to = |target: Vec3| {
            Ray3d::new(
                origin,
                Dir3::new((target + Vec3::Y * DISC_PICK_HEIGHT - origin).normalize()).unwrap(),
            )
        };
        assert!(ray_disc_hit(ray_to(slot1), slot1).is_some());
        assert!(ray_disc_hit(ray_to(slot1), slot2).is_none());
        assert!(ray_disc_hit(ray_to(slot2), slot2).is_some());
        assert!(ray_disc_hit(ray_to(slot2), slot1).is_none());
    }
}
