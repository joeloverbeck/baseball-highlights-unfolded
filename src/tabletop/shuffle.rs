//! Native playback of committed, seat-visible draws. Packets carry counts only.
//!
//! The beats of a sequence play one after another through the shared
//! `unfolded_tabletop::card_queue`. What each beat shows, its label and length,
//! the field placement and the inputs that skip stay here.

#[cfg(test)]
mod tests;

use super::{Prints, Session, controls::Interface};
use accesskit::Action as AccessibleAction;
use baseball_highlights_unfolded::{
    Card, EXTRA_HAND_SIZE, Event, ExtraRecycleSource, FieldView, Game, Observation, ResponseSource,
    Seat,
};
use bevy::{
    a11y::ActionRequest,
    picking::{events::PointerClick, pointer::PointerButton, prelude::Pickable},
    prelude::*,
};
use unfolded_tabletop::{
    card_motion::{CardMove, Lift},
    card_pile::CardPile,
    card_queue::{CardQueue, Progress, Step},
    card_shuffle::{self, Packet, Shuffle},
};

const WIDTH: f32 = 1.42;
const LENGTH: f32 = 1.98;
const THICKNESS: f32 = 0.022;
const PILE: CardPile = CardPile::new(WIDTH, LENGTH, THICKNESS, 0.001);
const COLLECT: f32 = 0.72;
const DEAL: f32 = 0.20;
const SETTLE: f32 = 0.24;
const EXTRA_DRAW: &str = "Extra-inning draw";
const LINEUP: Vec3 = Vec3::new(0., 0., -1.4);
const DISCARD: Vec3 = Vec3::new(-3.5, 0., -1.4);
const DRAW: Vec3 = Vec3::new(3.5, 0., -1.4);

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

impl Step for Beat {
    fn seconds(&self) -> f32 {
        self.seconds
    }
}

struct Sequence {
    title: &'static str,
    pending_draw: Option<PendingDraw>,
    beats: CardQueue<Beat>,
}

impl Sequence {
    fn new(title: &'static str, beats: Vec<Beat>) -> Self {
        Self {
            title,
            pending_draw: None,
            beats: CardQueue::new(beats),
        }
    }
}

fn opening(view: &Observation) -> Sequence {
    let [sf, ny] = &view.rosters;
    let dealt = [
        sf.hand_count,
        ny.hand_count,
        view.offers.iter().flatten().count(),
    ];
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

fn collect_and_shuffle(seat: Seat, source: &str, count: usize) -> [Beat; 2] {
    let team = seat.abbreviation();
    let mut collection = Beat::new(COLLECT, format!("{team} {source} to Lineup / {count}"));
    collection.carry(count, DISCARD, LINEUP);
    let mut shuffle = Beat::new(
        card_shuffle::duration(count) + SETTLE,
        format!("{team} Lineup {count}"),
    );
    shuffle.shuffle(count, LINEUP);
    [collection, shuffle]
}

fn deal(seat: Seat, remaining: usize, drawn: usize, seconds: f32) -> Beat {
    let mut take = Beat::new(
        seconds,
        format!("{} Lineup {remaining} / Draw one", seat.abbreviation()),
    );
    take.rest(remaining, LINEUP);
    take.rest(drawn, DRAW);
    let height = |count: usize| count as f32 * THICKNESS * Vec3::Y;
    take.carry(1, LINEUP + height(remaining), DRAW + height(drawn));
    take
}

fn recycle_beats(seat: Seat, count: usize) -> [Beat; 3] {
    let [collection, shuffle] = collect_and_shuffle(seat, "Dugout", count);
    let take = deal(seat, count - 1, 0, COLLECT);
    [collection, shuffle, take]
}

fn opening_recycles(events: &[Event]) -> Option<Sequence> {
    let mut beats = Vec::new();
    for &event in events {
        let Event::OpeningLineupRecycled {
            seat,
            count,
            drawn,
            needed,
        } = event
        else {
            continue;
        };
        for card in 0..drawn {
            beats.push(deal(seat, drawn - card - 1, card, DEAL));
        }
        let mut recycle = collect_and_shuffle(seat, "Dugout", count);
        if drawn > 0 {
            for beat in &mut recycle {
                beat.rest(drawn, DRAW);
            }
        }
        beats.extend(recycle);
        for card in drawn..needed {
            beats.push(deal(seat, count - (card - drawn) - 1, card, DEAL));
        }
    }
    (!beats.is_empty()).then(|| Sequence::new("Lineup recycle", beats))
}

fn extra_draws(view: &Observation, events: &[Event]) -> Option<Sequence> {
    let mut beats = Vec::new();
    if let Some(reveal) = events
        .iter()
        .position(|event| matches!(event, Event::ExtraPairRevealed { .. }))
    {
        // Both commitments are public by the time their substitutions are animated.
        for event in &events[..reveal] {
            if let Event::PinchHit {
                seat,
                source: ResponseSource::Lineup,
                recycled,
                ..
            } = *event
                && recycled > 0
            {
                beats.extend(recycle_beats(seat, recycled));
            }
        }
    }
    for roster in &view.rosters {
        let seat = roster.seat;
        let mut recycles = events
            .iter()
            .filter_map(|event| match *event {
                Event::ExtraLineupRecycled {
                    seat: team,
                    from,
                    count,
                    drawn,
                } if team == seat => Some((from, count, drawn)),
                _ => None,
            })
            .peekable();
        // The other club may still have enough cards for an ordinary deal.
        let Some(&(_, _, first_drawn)) = recycles.peek() else {
            continue;
        };
        for drawn in 0..first_drawn {
            beats.push(deal(seat, first_drawn - drawn - 1, drawn, DEAL));
        }
        while let Some((from, count, drawn)) = recycles.next() {
            let source = match from {
                ExtraRecycleSource::Dugout => "Dugout",
                ExtraRecycleSource::PlayedExtraCards => "played extras",
            };
            let mut recycle = collect_and_shuffle(seat, source, count);
            for beat in &mut recycle {
                beat.rest(drawn, DRAW);
            }
            beats.extend(recycle);
            let until = recycles.peek().map_or(EXTRA_HAND_SIZE, |next| next.2);
            for card in drawn..until {
                beats.push(deal(seat, count - (card - drawn) - 1, card, DEAL));
            }
        }
    }
    (!beats.is_empty()).then(|| Sequence::new(EXTRA_DRAW, beats))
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

#[allow(clippy::too_many_arguments)]
pub(super) fn advance(
    session: Res<Session>,
    mut playback: ResMut<Playback>,
    press_box_ui: Option<Res<super::press_box::PressBoxUi>>,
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
    let composer_blocking = press_box_ui
        .as_deref()
        .is_some_and(super::press_box::PressBoxUi::blocks_table_keys);
    let skip = (!composer_blocking && keys.just_pressed(KeyCode::Space))
        || accessible_skip
        || ui.selection.is_some()
        || ui.opening_card.is_some()
        || ui.pinch_card.is_some()
        || ui.error.is_some();
    if revision != playback.revision {
        let view = session.game.observe(session.seat);
        // A reopened or lagging seat renders the latest decision directly.
        let events = (playback.revision.checked_add(1) == Some(revision))
            .then(|| view.events.get(playback.events..))
            .flatten();
        let recycle = events.and_then(|events| {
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
        let opening = events.and_then(opening_recycles);
        let extra = events.and_then(|events| extra_draws(&view, events));
        let field = std::mem::replace(&mut playback.field, view.field);
        playback.sequence = opening.or(extra).or_else(|| {
            recycle.zip(field).map(|((seat, count, card), field)| {
                let mut sequence =
                    Sequence::new("Lineup recycle", recycle_beats(seat, count).into());
                sequence.pending_draw = Some(PendingDraw {
                    card,
                    history_len: playback.events,
                    field,
                });
                sequence
            })
        });
        playback.revision = revision;
        playback.events = view.events.len();
    } else if playback.sequence.is_some() {
        if skip {
            playback.sequence = None;
        } else if let Some(sequence) = &mut playback.sequence
            && sequence.beats.advance(time.delta_secs()) == Progress::Settled
        {
            playback.sequence = None;
        }
    }
}

pub(super) fn status(playback: Res<Playback>, mut text: Query<&mut Text, With<Status>>) {
    if let Some((beat, _)) = playback
        .sequence
        .as_ref()
        .and_then(|sequence| sequence.beats.current())
        && let Ok(mut text) = text.single_mut()
    {
        let label = &beat.label;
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
        face: meshes.add(PILE.top()),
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
        .map(|sequence| (playback.revision, sequence.beats.landed()));
    if *displayed == key {
        return;
    }
    *displayed = key;
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    let Some((beat, elapsed)) = playback
        .sequence
        .as_ref()
        .and_then(|sequence| sequence.beats.current())
    else {
        return;
    };
    for stack in &beat.stacks {
        commands
            .spawn((
                Name::new("Face-down deck packet"),
                *stack,
                field_pose(stack.motion, elapsed),
                Visibility::Inherited,
                Pickable::IGNORE,
            ))
            .with_children(|packet| {
                packet.spawn((
                    Mesh3d(meshes.add(PILE.body(stack.count))),
                    MeshMaterial3d(prints.paper.clone()),
                    PILE.body_pose(Transform::IDENTITY, stack.count),
                    Pickable::IGNORE,
                ));
                packet.spawn((
                    Mesh3d(prints.face.clone()),
                    MeshMaterial3d(prints.back.clone()),
                    PILE.top_pose(Transform::IDENTITY, stack.count),
                    Pickable::IGNORE,
                ));
            });
    }
}

fn field_pose(motion: Motion, elapsed: f32) -> Transform {
    // Set the deal on the grass in front of the center-field wall.
    Transform::from_xyz(0., 0., -58.)
        .with_scale(Vec3::splat(9.))
        .mul_transform(motion.pose(elapsed))
}

pub(super) fn animate(playback: Res<Playback>, mut stacks: Query<(&Stack, &mut Transform)>) {
    if let Some((_, elapsed)) = playback
        .sequence
        .as_ref()
        .and_then(|sequence| sequence.beats.current())
    {
        for (stack, mut pose) in &mut stacks {
            pose.set_if_neq(field_pose(stack.motion, elapsed));
        }
    }
}
