//! Native playback of committed, seat-visible draws. Packets carry counts only.

use super::{Prints, Session, controls::Interface};
use accesskit::Action as AccessibleAction;
use baseball_highlights_unfolded::{
    Card, Event, FieldView, Game, Observation, ResponseSource, Seat,
};
use bevy::{
    a11y::ActionRequest,
    picking::{events::PointerClick, pointer::PointerButton, prelude::Pickable},
    prelude::*,
};
use unfolded_tabletop::{
    card,
    card_motion::{CardMove, Lift},
    card_shuffle::{self, Packet, Shuffle},
};

const WIDTH: f32 = 1.42;
const LENGTH: f32 = 1.98;
const THICKNESS: f32 = 0.022;
const COLLECT: f32 = 0.72;
const DEAL: f32 = 0.20;
const SETTLE: f32 = 0.24;

#[derive(Clone, Copy)]
enum Motion {
    Rest(Vec3),
    Carry(CardMove),
    Shuffle(Packet),
}

impl Motion {
    fn pose(self, elapsed: f32) -> Transform {
        match self {
            Self::Rest(at) => Transform::from_translation(at),
            Self::Carry(path) => path.pose(elapsed),
            Self::Shuffle(packet) => packet.pose(elapsed),
        }
    }
}

#[derive(Clone, Copy, Component)]
pub(super) struct Stack {
    count: usize,
    motion: Motion,
}

struct Beat {
    seconds: f32,
    label: String,
    stacks: Vec<Stack>,
}

impl Beat {
    fn new(seconds: f32, label: String) -> Self {
        Self {
            seconds,
            label,
            stacks: Vec::new(),
        }
    }

    fn rest(&mut self, count: usize, at: Vec3) {
        if count > 0 {
            self.stacks.push(Stack {
                count,
                motion: Motion::Rest(at),
            });
        }
    }

    fn carry(&mut self, count: usize, from: Vec3, to: Vec3) {
        self.stacks.push(Stack {
            count,
            motion: Motion::Carry(
                CardMove::new(from, Transform::from_translation(to), self.seconds).lifted(Lift {
                    roll: 0.28,
                    ..Lift::arc(0.65)
                }),
            ),
        });
    }

    fn shuffle(&mut self, count: usize, at: Vec3) {
        let shuffle = Shuffle::new(at, count, Vec2::new(WIDTH, LENGTH), THICKNESS);
        self.stacks.extend(shuffle.packets().map(|packet| Stack {
            count: packet.cards(),
            motion: Motion::Shuffle(packet),
        }));
    }
}

struct Sequence {
    title: &'static str,
    pending_draw: Option<PendingDraw>,
    beats: Vec<Beat>,
    index: usize,
    elapsed: f32,
}

impl Sequence {
    fn new(title: &'static str, beats: Vec<Beat>) -> Self {
        Self {
            title,
            pending_draw: None,
            beats,
            index: 0,
            elapsed: 0.,
        }
    }

    fn advance(&mut self, seconds: f32) -> bool {
        self.elapsed += seconds;
        while let Some(beat) = self.beats.get(self.index) {
            if self.elapsed < beat.seconds {
                return true;
            }
            self.elapsed -= beat.seconds;
            self.index += 1;
        }
        false
    }
}

fn opening(view: &Observation) -> Sequence {
    let [sf, ny] = &view.rosters;
    let dealt = [sf.hand_count, ny.hand_count, view.offers.len()];
    let remaining = [sf.lineup, ny.lineup, view.free_agent_deck];
    let decks = [-3.8, 0., 3.8].map(|x| Vec3::new(x, 0., -1.4));
    let counts = std::array::from_fn::<_, 3, _>(|i| remaining[i] + dealt[i]);
    let label =
        |[sf, ny, market]: [usize; 3]| format!("SF {sf}   NY {ny}   Free Agent Deck {market}");
    let mut shuffle = Beat::new(card_shuffle::duration(counts[0]) + SETTLE, label(counts));
    for (deck, count) in decks.into_iter().zip(counts) {
        shuffle.shuffle(count, deck);
    }
    let mut beats = vec![shuffle];
    for draw in 1..=dealt.into_iter().max().unwrap_or(0) {
        let remaining = std::array::from_fn(|i| counts[i] - draw.min(dealt[i]));
        let mut beat = Beat::new(DEAL, label(remaining));
        for (i, deck) in decks.into_iter().enumerate() {
            let target = deck + 2.9 * Vec3::Z;
            beat.rest(remaining[i], deck);
            if draw <= dealt[i] {
                beat.rest(draw - 1, target);
                let height = |cards: usize| cards as f32 * THICKNESS * Vec3::Y;
                beat.carry(1, deck + height(remaining[i]), target + height(draw - 1));
            } else {
                beat.rest(dealt[i], target);
            }
        }
        beats.push(beat);
    }
    Sequence::new("Opening shuffle", beats)
}

fn recycle(seat: Seat, count: usize) -> Sequence {
    let team = seat.abbreviation();
    let lineup = Vec3::new(0., 0., -1.4);
    let dugout = lineup - 3.5 * Vec3::X;
    let draw = lineup + 3.5 * Vec3::X;
    let mut collection = Beat::new(COLLECT, format!("{team} Dugout to Lineup / {count} cards"));
    collection.carry(count, dugout, lineup);
    let mut shuffle = Beat::new(
        card_shuffle::duration(count) + SETTLE,
        format!("{team} Lineup {count}"),
    );
    shuffle.shuffle(count, lineup);
    let mut take = Beat::new(COLLECT, format!("{team} Lineup {} / Draw one", count - 1));
    take.rest(count - 1, lineup);
    take.carry(1, lineup + (count - 1) as f32 * THICKNESS * Vec3::Y, draw);
    Sequence::new("Lineup recycle", vec![collection, shuffle, take])
}

#[derive(Resource)]
pub(super) struct Playback {
    revision: u64,
    events: usize,
    field: Option<FieldView>,
    sequence: Option<Sequence>,
}

pub(super) struct PendingDraw {
    pub(super) card: Card,
    pub(super) history_len: usize,
    pub(super) field: FieldView,
}

impl Playback {
    pub(super) fn new(game: &Game, seat: Seat) -> Self {
        let view = game.observe(seat);
        let fresh_deal = game.created_on_open()
            && game.is_game_one_origin()
            && matches!(view.events.as_slice(), [Event::GameStarted { .. }]);
        let sequence = fresh_deal.then(|| opening(&view));
        Self {
            revision: view.revision,
            events: view.events.len(),
            field: view.field,
            sequence,
        }
    }

    pub(super) fn title(&self) -> Option<&'static str> {
        self.sequence.as_ref().map(|sequence| sequence.title)
    }

    pub(super) fn pending_draw(&self) -> Option<&PendingDraw> {
        self.sequence.as_ref()?.pending_draw.as_ref()
    }
}

#[derive(Component)]
pub(super) struct Skip;

#[derive(Component)]
pub(super) struct Status;

pub(super) fn click_skip(event: On<PointerClick>, mut playback: ResMut<Playback>) {
    if event.button == PointerButton::Primary {
        playback.sequence = None;
    }
}

pub(super) fn advance(
    session: Res<Session>,
    mut playback: ResMut<Playback>,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    ui: Res<Interface>,
    buttons: Query<(), With<Skip>>,
    mut requests: MessageReader<ActionRequest>,
) {
    let revision = session.game.revision();
    let mut accessible_skip = false;
    for request in requests.read() {
        accessible_skip |= request.action == AccessibleAction::Click
            && Entity::try_from_bits(request.target_node.0)
                .is_some_and(|button| buttons.contains(button));
    }
    let skip = keys.just_pressed(KeyCode::Space)
        || accessible_skip
        || ui.selection.is_some()
        || ui.opening_card.is_some()
        || ui.pinch_card.is_some()
        || ui.error.is_some();
    if revision != playback.revision {
        let view = session.game.observe(session.seat);
        // A reopened or lagging seat renders the latest decision directly.
        let recycle = (playback.revision.checked_add(1) == Some(revision))
            .then(|| view.events.get(playback.events..))
            .flatten()
            .and_then(|events| {
                events.windows(2).find_map(|pair| match pair {
                    [
                        Event::PinchHit {
                            seat,
                            source: ResponseSource::Lineup,
                            recycled,
                            ..
                        },
                        Event::CardPlayed {
                            seat: played_by,
                            card,
                        },
                    ] if *recycled > 0 && seat == played_by => Some((*seat, *recycled, *card)),
                    _ => None,
                })
            });
        let field = std::mem::replace(&mut playback.field, view.field);
        playback.sequence = recycle.zip(field).map(|((seat, count, card), field)| {
            let mut sequence = self::recycle(seat, count);
            sequence.pending_draw = Some(PendingDraw {
                card,
                history_len: playback.events,
                field,
            });
            sequence
        });
        playback.revision = revision;
        playback.events = view.events.len();
    } else if playback.sequence.is_some() {
        if skip {
            playback.sequence = None;
        } else if let Some(sequence) = &mut playback.sequence
            && !sequence.advance(time.delta_secs())
        {
            playback.sequence = None;
        }
    }
}

pub(super) fn status(playback: Res<Playback>, mut text: Query<&mut Text, With<Status>>) {
    if let Some(sequence) = &playback.sequence
        && let Ok(mut text) = text.single_mut()
    {
        let label = &sequence.beats[sequence.index].label;
        if text.0 != *label {
            text.0.clone_from(label);
        }
    }
}

#[derive(Resource)]
pub(super) struct Prints3d {
    face: Handle<Mesh>,
    back: Handle<StandardMaterial>,
    paper: Handle<StandardMaterial>,
}

pub(super) fn setup(
    mut commands: Commands,
    prints: Res<Prints>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(Prints3d {
        face: meshes.add(card::face(WIDTH, LENGTH)),
        back: materials.add(StandardMaterial {
            base_color_texture: Some(prints.back.clone()),
            unlit: true,
            ..default()
        }),
        paper: materials.add(Color::srgb(0.92, 0.86, 0.73)),
    });
}

pub(super) fn draw(
    mut commands: Commands,
    playback: Res<Playback>,
    prints: Res<Prints3d>,
    mut meshes: ResMut<Assets<Mesh>>,
    existing: Query<Entity, With<Stack>>,
    mut displayed: Local<Option<(u64, usize)>>,
) {
    let key = playback
        .sequence
        .as_ref()
        .map(|sequence| (playback.revision, sequence.index));
    if *displayed == key {
        return;
    }
    *displayed = key;
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    let Some(sequence) = &playback.sequence else {
        return;
    };
    for stack in &sequence.beats[sequence.index].stacks {
        let height = stack.count as f32 * THICKNESS;
        commands
            .spawn((
                Name::new("Face-down deck packet"),
                *stack,
                stack.motion.pose(sequence.elapsed),
                Visibility::Inherited,
                Pickable::IGNORE,
            ))
            .with_children(|packet| {
                packet.spawn((
                    Mesh3d(meshes.add(card::pile(WIDTH, LENGTH, THICKNESS, stack.count))),
                    MeshMaterial3d(prints.paper.clone()),
                    Transform::from_xyz(0., height / 2., 0.),
                    Pickable::IGNORE,
                ));
                packet.spawn((
                    Mesh3d(prints.face.clone()),
                    MeshMaterial3d(prints.back.clone()),
                    Transform::from_xyz(0., height + 0.001, 0.),
                    Pickable::IGNORE,
                ));
            });
    }
}

pub(super) fn animate(playback: Res<Playback>, mut stacks: Query<(&Stack, &mut Transform)>) {
    if let Some(sequence) = &playback.sequence {
        for (stack, mut pose) in &mut stacks {
            pose.set_if_neq(stack.motion.pose(sequence.elapsed));
        }
    }
}
