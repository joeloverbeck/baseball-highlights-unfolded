//! Rigid-body base-running choreography driven strictly from committed per-box
//! `PlayResolution` records.
//!
//! Each committed box becomes a `BoxBeat` with an optional `lead_in` (0 s here;
//! #85 adds pitch, bat contact and ball-flight beats onto the same per-box
//! sequence). Both seats observe the same public resolutions and replay the
//! same movement; Skip, reopen and mid-motion commits always land cleanly on
//! the exact committed board.

use super::{
    Session,
    controls::Interface,
    field, harbor,
    pins::{self, OpponentRim, PIN_HEIGHT, PinScenes, Pins},
    shuffle,
};
use accesskit::Action as AccessibleAction;
use baseball_highlights_unfolded::{
    Diamond, Game, PlayResolution, Player, ResolutionKind, Runner, RunnerAdvance, RunnerSpeed, Seat,
};
use bevy::{
    a11y::ActionRequest,
    picking::{events::PointerClick, pointer::PointerButton, prelude::Pickable},
    prelude::*,
};
use std::f32::consts::PI;

/// Approved uninterrupted one-base travel times (seconds).
pub(super) const SLOW_BASE_SECS: f32 = 1.28;
pub(super) const AVERAGE_BASE_SECS: f32 = 1.04;
pub(super) const FAST_BASE_SECS: f32 = 0.84;

/// Lead-runner clearance stagger when multiple runners move on one hit.
pub(super) const LEAD_STAGGER_SECS: f32 = 0.14;
/// Minimum path separation (in base lengths) kept between a trailing runner
/// and the runner directly ahead of it on the diamond.
pub(super) const MIN_RUNNER_SEPARATION: f32 = 0.28;
/// Brief hold between consecutive boxes of a multi-box card so each landing reads.
pub(super) const INTER_BOX_GAP_SECS: f32 = 0.24;
/// Duration of a Pick Off / Double Play pin removal clear.
pub(super) const REMOVAL_SECS: f32 = 0.45;
/// Base-bag top elevation matching `pins.rs`.
const BASE_TOP_Y: f32 = 0.12;
const HOME_PLATE: Vec3 = Vec3::new(0.0, BASE_TOP_Y, 0.0);

pub(super) fn base_duration(speed: RunnerSpeed) -> f32 {
    match speed {
        RunnerSpeed::Slow => SLOW_BASE_SECS,
        RunnerSpeed::Average => AVERAGE_BASE_SECS,
        RunnerSpeed::Fast => FAST_BASE_SECS,
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth ease-in/out along a trip of `bases` base lengths: eases in at the start,
/// cruises smoothly through intermediate bases, and eases out at the destination.
fn trip_progress(u: f32, bases: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    if bases <= 1.05 {
        // Matches `turned-pin-motion.ecproj`'s single-base ease curve.
        return 0.12 * u + 0.88 * (u * u * (3.0 - 2.0 * u));
    }
    // For multi-base trips, use a C¹ trapezoid velocity profile (ramp over first/last 0.22 bases)
    // so runners round intermediate bases without slowing down mid-circuit.
    let ramp = (0.22 / bases).min(0.45);
    let cruise_speed = 1.0 / (1.0 - ramp);
    if u < ramp {
        0.5 * cruise_speed * u * u / ramp
    } else if u > 1.0 - ramp {
        let d = 1.0 - u;
        1.0 - 0.5 * cruise_speed * d * d / ramp
    } else {
        0.5 * cruise_speed * ramp + cruise_speed * (u - ramp)
    }
}

/// Rigid-body gait offsets around the Turned pin's foot pivot (`Y = 0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GaitPose {
    /// Vertical lift above the base-path surface, in meters (`>= 0`).
    pub(super) rise: f32,
    /// Forward pitch angle in radians (positive tilts head toward travel direction).
    pub(super) pitch_rad: f32,
    /// Side-to-side roll angle in radians around the travel axis.
    pub(super) roll_rad: f32,
}

/// Sample the approved rigid-body gait from `turned-pin-motion.ecproj`.
/// `progress_bases` is distance traveled from the runner's starting station (`0..=total_bases`).
pub(super) fn gait_sample(speed: RunnerSpeed, progress_bases: f32, total_bases: f32) -> GaitPose {
    if total_bases <= 1e-4 {
        return GaitPose {
            rise: 0.0,
            pitch_rad: 0.0,
            roll_rad: 0.0,
        };
    }
    let progress = progress_bases.clamp(0.0, total_bases);
    let u_trip = progress / total_bases;
    let edge = (0.18 / total_bases).min(0.45);
    let env = smoothstep(0.0, edge, u_trip) * smoothstep(0.0, edge, 1.0 - u_trip);
    if env <= 1e-6 {
        return GaitPose {
            rise: 0.0,
            pitch_rad: 0.0,
            roll_rad: 0.0,
        };
    }

    match speed {
        RunnerSpeed::Fast => {
            // Forward sprint lean (~17.5 deg) with minimal vertical bounce (~0.031 H).
            let stride = (7.0 * PI * progress).sin();
            let rise = 0.031 * PIN_HEIGHT * stride.abs() * env;
            let pitch_deg = (17.2 + 0.4 * stride) * env;
            GaitPose {
                rise,
                pitch_rad: pitch_deg.to_radians(),
                roll_rad: 0.0,
            }
        }
        RunnerSpeed::Average => {
            // Small regular vertical rise (~0.067 H) with steady modest stride lean (~5..8 deg).
            let rise = 0.067 * PIN_HEIGHT * (6.0 * PI * progress).sin().abs() * env;
            let pitch_deg = (6.4 + 1.6 * (6.0 * PI * progress).cos()) * env;
            GaitPose {
                rise,
                pitch_rad: pitch_deg.to_radians(),
                roll_rad: 0.0,
            }
        }
        RunnerSpeed::Slow => {
            // Heavier uneven rise (~0.103 H) with slight uneven side-to-side rock.
            let rise = 0.103
                * PIN_HEIGHT
                * (0.78 * (5.0 * PI * progress).sin().abs()
                    + 0.22 * (2.5 * PI * progress).sin().abs())
                * env;
            let roll_deg =
                (9.5 * (2.5 * PI * progress).sin() + 2.5 * (5.0 * PI * progress).cos()) * env;
            let pitch_deg = (3.5 + 5.5 * (5.0 * PI * progress).sin()) * env;
            GaitPose {
                rise,
                pitch_rad: pitch_deg.to_radians(),
                roll_rad: roll_deg.to_radians(),
            }
        }
    }
}

/// Compose a rigid-body transform rotating and translating a solid Turned pin
/// around its foot pivot (`Y = 0`).
pub(super) fn compose_pin_transform(ground_pos: Vec3, forward: Vec3, gait: GaitPose) -> Transform {
    let flat_forward = Vec3::new(forward.x, 0.0, forward.z)
        .try_normalize()
        .unwrap_or(Vec3::NEG_Z);
    let right = flat_forward
        .cross(Vec3::Y)
        .try_normalize()
        .unwrap_or(Vec3::X);
    let rotation = Quat::from_axis_angle(right, -gait.pitch_rad)
        * Quat::from_axis_angle(flat_forward, gait.roll_rad);
    Transform {
        translation: ground_pos + Vec3::Y * gait.rise,
        rotation,
        scale: Vec3::ONE,
    }
}

fn station_point(station: usize, seat: Seat, shared: bool) -> Vec3 {
    match station {
        0 | 4 => HOME_PLATE,
        1..=3 => pins::base_position(station - 1, seat, shared),
        _ => HOME_PLATE,
    }
}

fn intermediate_bag(station: usize) -> Vec3 {
    harbor::BASES[station - 1] + Vec3::Y * BASE_TOP_Y
}

/// Sample ground position and unit horizontal forward tangent along the diamond
/// path from `start_station` to `end_station` (`0 = Home, 1 = 1B, 2 = 2B, 3 = 3B, 4 = Home`).
/// Intermediate bases are rounded cleanly with a C¹ outward-bowed cubic Hermite curve
/// that passes directly through each intermediate bag.
pub(super) fn diamond_path_sample(
    seat: Seat,
    start_station: usize,
    end_station: usize,
    start_shared: bool,
    end_shared: bool,
    station: f32,
) -> (Vec3, Vec3) {
    debug_assert!(start_station < end_station && end_station <= 4);
    let clamped = station.clamp(start_station as f32, end_station as f32);
    let leg_index = (clamped.floor() as usize).clamp(start_station, end_station - 1);
    let s = (clamped - leg_index as f32).clamp(0.0, 1.0);

    let waypoint = |k: usize| -> Vec3 {
        if k == start_station {
            station_point(k, seat, start_shared)
        } else if k == end_station {
            station_point(k, seat, end_shared)
        } else {
            intermediate_bag(k)
        }
    };

    let leg_dir = |k: usize| -> Vec3 {
        (waypoint(k + 1) - waypoint(k))
            .try_normalize()
            .unwrap_or(Vec3::NEG_Z)
    };

    let p0 = waypoint(leg_index);
    let p1 = waypoint(leg_index + 1);
    let leg_len = p0.distance(p1).max(1e-4);
    let cur_dir = leg_dir(leg_index);

    let m0 = if leg_index > start_station {
        let prev_dir = leg_dir(leg_index - 1);
        (prev_dir + cur_dir).try_normalize().unwrap_or(cur_dir) * (leg_len * 0.92)
    } else {
        cur_dir * leg_len
    };
    let m1 = if leg_index + 1 < end_station {
        let next_dir = leg_dir(leg_index + 1);
        (cur_dir + next_dir).try_normalize().unwrap_or(cur_dir) * (leg_len * 0.92)
    } else {
        cur_dir * leg_len
    };

    let s2 = s * s;
    let s3 = s2 * s;
    let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
    let h10 = s3 - 2.0 * s2 + s;
    let h01 = -2.0 * s3 + 3.0 * s2;
    let h11 = s3 - s2;
    let pos = h00 * p0 + h10 * m0 + h01 * p1 + h11 * m1;

    let dh00 = 6.0 * s2 - 6.0 * s;
    let dh10 = 3.0 * s2 - 4.0 * s + 1.0;
    let dh01 = -6.0 * s2 + 6.0 * s;
    let dh11 = 3.0 * s2 - 2.0 * s;
    let deriv = dh00 * p0 + dh10 * m0 + dh01 * p1 + dh11 * m1;
    let forward = Vec3::new(deriv.x, 0.0, deriv.z)
        .try_normalize()
        .unwrap_or(cur_dir);
    (pos, forward)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RunnerTrack {
    pub(super) seat: Seat,
    pub(super) advance: RunnerAdvance,
    pub(super) start_station: usize,
    pub(super) end_station: usize,
    pub(super) start_shared: bool,
    pub(super) end_shared: bool,
    pub(super) start_time: f32,
    pub(super) natural_duration: f32,
    pub(super) finish_time: f32,
}

impl RunnerTrack {
    pub(super) fn scores(&self) -> bool {
        self.advance.to_base.is_none()
    }

    fn natural_station(&self, t: f32) -> f32 {
        if t <= self.start_time {
            return self.start_station as f32;
        }
        let elapsed = t - self.start_time;
        if elapsed >= self.natural_duration || self.natural_duration <= 1e-6 {
            return self.end_station as f32;
        }
        let bases = (self.end_station - self.start_station) as f32;
        self.start_station as f32 + bases * trip_progress(elapsed / self.natural_duration, bases)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StationaryTrack {
    pub(super) seat: Seat,
    pub(super) base: usize,
    pub(super) runner: Runner,
    pub(super) start_pos: Vec3,
    pub(super) end_pos: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RemovalTrack {
    pub(super) seat: Seat,
    pub(super) base: usize,
    pub(super) runner: Runner,
    pub(super) start_pos: Vec3,
}

/// One sequential beat for a single committed `PlayResolution`.
/// Designed so #85 can set `lead_in` (e.g. `0.600` s bat-contact tick) and
/// attach pitch/bat/ball-flight tracks to the exact same `BoxBeat`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BoxBeat {
    pub(super) resolution: PlayResolution,
    pub(super) before_diamonds: [Diamond; 2],
    pub(super) lead_in: f32,
    /// Ordered lead runner first (descending `start_station`).
    pub(super) runners: Vec<RunnerTrack>,
    pub(super) stationary: Vec<StationaryTrack>,
    pub(super) removals: Vec<RemovalTrack>,
    /// Active motion duration before any inter-box hold.
    pub(super) duration: f32,
    /// Optional trailing hold before the next box of a multi-box play begins.
    pub(super) trailing_hold: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SampledRunner {
    pub(super) transform: Transform,
    pub(super) station: f32,
    pub(super) visible: bool,
}

impl BoxBeat {
    pub(super) fn total_duration(&self) -> f32 {
        self.duration + self.trailing_hold
    }

    pub(super) fn label(&self) -> String {
        match self.resolution.kind {
            ResolutionKind::Hit { threat } => {
                let name = Player::describe(threat.target.card).map_or("Batter", |p| p.name);
                let hit = threat.hit.label();
                if threat.target.number > 1 {
                    format!("{name} - {hit} (Box {})", threat.target.number)
                } else {
                    format!("{name} - {hit}")
                }
            }
            ResolutionKind::ImmediateHit { card, hit, .. } => {
                let name = Player::describe(card).map_or("Batter", |p| p.name);
                format!("{name} - {}", hit.label())
            }
            ResolutionKind::RunnersRemoved { effect, .. } => effect.label().to_string(),
        }
    }

    /// Monotone non-passing station for runner `index` at beat time `t`.
    pub(super) fn runner_station(&self, index: usize, t: f32) -> f32 {
        let track = &self.runners[index];
        let mut station = track.natural_station(t);
        if index > 0 {
            let blocker = self.blocker_station(index - 1, t);
            station = station
                .min(blocker - MIN_RUNNER_SEPARATION)
                .clamp(track.start_station as f32, track.end_station as f32);
        }
        station
    }

    fn blocker_station(&self, index: usize, t: f32) -> f32 {
        let track = &self.runners[index];
        let station = self.runner_station(index, t);
        if track.scores() && t > track.finish_time {
            // Virtual continuation past home plate so a trailing scorer smoothly
            // crosses home `MIN_RUNNER_SEPARATION` behind the lead scorer.
            4.0 + (t - track.finish_time) / base_duration(track.runner_speed())
        } else {
            station
        }
    }

    /// Sample one moving runner's rigid-body transform and visibility at beat time `t`.
    pub(super) fn sample_runner(&self, index: usize, t: f32) -> SampledRunner {
        let track = &self.runners[index];
        let station = self.runner_station(index, t);
        // Batters appear at home plate once their lead-in / start time arrives.
        if track.start_station == 0 && t < track.start_time {
            let (pos, forward) = diamond_path_sample(
                track.seat,
                track.start_station,
                track.end_station,
                track.start_shared,
                track.end_shared,
                0.0,
            );
            return SampledRunner {
                transform: compose_pin_transform(
                    pos,
                    forward,
                    gait_sample(track.runner_speed(), 0.0, 1.0),
                ),
                station: 0.0,
                visible: false,
            };
        }
        // Scoring runners clear cleanly the moment they cross home plate.
        if track.scores() && t >= track.finish_time {
            return SampledRunner {
                transform: Transform::from_translation(HOME_PLATE),
                station: 4.0,
                visible: false,
            };
        }
        let (pos, forward) = diamond_path_sample(
            track.seat,
            track.start_station,
            track.end_station,
            track.start_shared,
            track.end_shared,
            station,
        );
        let progress = station - track.start_station as f32;
        let total = (track.end_station - track.start_station) as f32;
        let gait = if t < track.start_time || t >= track.finish_time {
            GaitPose {
                rise: 0.0,
                pitch_rad: 0.0,
                roll_rad: 0.0,
            }
        } else {
            gait_sample(track.runner_speed(), progress, total)
        };
        SampledRunner {
            transform: compose_pin_transform(pos, forward, gait),
            station,
            visible: true,
        }
    }

    pub(super) fn sample_stationary(&self, index: usize, t: f32) -> Transform {
        let track = &self.stationary[index];
        let u = if self.duration > 1e-4 {
            smoothstep(0.0, 1.0, (t / self.duration).clamp(0.0, 1.0))
        } else {
            1.0
        };
        Transform::from_translation(track.start_pos.lerp(track.end_pos, u))
    }

    pub(super) fn sample_removal(&self, index: usize, t: f32) -> (Transform, bool) {
        let track = &self.removals[index];
        if t >= REMOVAL_SECS {
            return (Transform::from_translation(track.start_pos), false);
        }
        let u = (t / REMOVAL_SECS).clamp(0.0, 1.0);
        let ease = u * u;
        let lift = 2.8 * ease;
        let tilt = (28.0_f32 * ease).to_radians();
        let transform = Transform {
            translation: track.start_pos + Vec3::Y * lift,
            rotation: Quat::from_rotation_z(tilt),
            scale: Vec3::splat((1.0 - 0.55 * ease).max(0.01)),
        };
        (transform, true)
    }
}

impl RunnerTrack {
    fn runner_speed(&self) -> RunnerSpeed {
        self.advance.runner.speed
    }
}

fn seat_index(seat: Seat) -> usize {
    usize::from(seat == Seat::NewYork)
}

fn shared_base(diamonds: &[Diamond; 2], base: usize) -> bool {
    diamonds[0].bases[base].is_some() && diamonds[1].bases[base].is_some()
}

/// Build the ordered `BoxBeat` sequence from `before_diamonds` across a batch of
/// newly committed `PlayResolution`s.
pub(super) fn plan_beats(
    before_diamonds: [Diamond; 2],
    resolutions: &[PlayResolution],
) -> Vec<BoxBeat> {
    let mut beats = Vec::new();
    let mut current = before_diamonds;

    for resolution in resolutions {
        let after = resolution.diamonds;
        let mut beat = match resolution.kind {
            ResolutionKind::RunnersRemoved { .. } => {
                let mut removals = Vec::new();
                for (base, removed) in resolution.removed.iter().enumerate() {
                    if let Some(runner) = *removed {
                        let start_pos =
                            pins::base_position(base, resolution.seat, shared_base(&current, base));
                        removals.push(RemovalTrack {
                            seat: resolution.seat,
                            base,
                            runner,
                            start_pos,
                        });
                    }
                }
                if removals.is_empty() {
                    current = after;
                    continue;
                }
                let stationary =
                    collect_stationary(&current, &after, resolution.seat, &[], &resolution.removed);
                BoxBeat {
                    resolution: resolution.clone(),
                    before_diamonds: current,
                    lead_in: 0.0,
                    runners: Vec::new(),
                    stationary,
                    removals,
                    duration: REMOVAL_SECS,
                    trailing_hold: 0.0,
                }
            }
            ResolutionKind::Hit { .. } | ResolutionKind::ImmediateHit { .. } => {
                if resolution.advances.is_empty() {
                    current = after;
                    continue;
                }
                // Sort lead runner first (3B, 2B, 1B, then batter at Home = 0).
                let mut ordered = resolution.advances.clone();
                ordered.sort_by_key(|a| std::cmp::Reverse(a.from_base.unwrap_or(0)));

                let mut runners = Vec::with_capacity(ordered.len());
                let lead_in = 0.0;
                for (idx, advance) in ordered.into_iter().enumerate() {
                    let start_station = advance.from_base.unwrap_or(0);
                    let end_station = advance.to_base.unwrap_or(4);
                    let bases = (end_station - start_station) as f32;
                    let start_time = lead_in + idx as f32 * LEAD_STAGGER_SECS;
                    let natural_duration = bases * base_duration(advance.runner.speed);
                    let start_shared =
                        start_station > 0 && shared_base(&current, start_station - 1);
                    let end_shared = end_station < 4 && shared_base(&after, end_station - 1);
                    runners.push(RunnerTrack {
                        seat: resolution.seat,
                        advance,
                        start_station,
                        end_station,
                        start_shared,
                        end_shared,
                        start_time,
                        natural_duration,
                        finish_time: start_time + natural_duration,
                    });
                }

                let stationary = collect_stationary(
                    &current,
                    &after,
                    resolution.seat,
                    &resolution.advances,
                    &[None; 3],
                );
                let mut beat = BoxBeat {
                    resolution: resolution.clone(),
                    before_diamonds: current,
                    lead_in,
                    runners,
                    stationary,
                    removals: Vec::new(),
                    duration: 0.0,
                    trailing_hold: 0.0,
                };
                resolve_finish_times(&mut beat);
                beat
            }
        };

        beat.trailing_hold = 0.0;
        beats.push(beat);
        current = after;
    }

    let len = beats.len();
    for (index, beat) in beats.iter_mut().enumerate() {
        if index + 1 < len {
            beat.trailing_hold = INTER_BOX_GAP_SECS;
        }
    }
    beats
}

fn collect_stationary(
    before: &[Diamond; 2],
    after: &[Diamond; 2],
    affected_seat: Seat,
    advances: &[RunnerAdvance],
    removed: &[Option<Runner>; 3],
) -> Vec<StationaryTrack> {
    let mut stationary = Vec::new();
    for seat in [Seat::SanFrancisco, Seat::NewYork] {
        let side = seat_index(seat);
        for base in 0..3 {
            let Some(runner) = before[side].bases[base] else {
                continue;
            };
            if seat == affected_seat {
                let moving = advances
                    .iter()
                    .any(|advance| advance.from_base == Some(base + 1));
                let being_removed = removed[base].is_some();
                if moving || being_removed {
                    continue;
                }
            }
            let start_pos = pins::base_position(base, seat, shared_base(before, base));
            let end_pos = pins::base_position(base, seat, shared_base(after, base));
            stationary.push(StationaryTrack {
                seat,
                base,
                runner,
                start_pos,
                end_pos,
            });
        }
    }
    stationary
}

fn resolve_finish_times(beat: &mut BoxBeat) {
    for i in 0..beat.runners.len() {
        let nat_end = beat.runners[i].start_time + beat.runners[i].natural_duration;
        let target = beat.runners[i].end_station as f32;
        if i == 0 || beat.runner_station(i, nat_end) >= target - 1e-4 {
            beat.runners[i].finish_time = nat_end;
        } else {
            // Find the earliest time >= nat_end where the lead-runner clearance lets
            // this trailing runner reach `target`.
            let mut lo = nat_end;
            let mut hi = nat_end + 8.0;
            while beat.runner_station(i, hi) < target - 1e-4 && hi < 60.0 {
                hi += 8.0;
            }
            for _ in 0..32 {
                let mid = 0.5 * (lo + hi);
                if beat.runner_station(i, mid) >= target - 1e-4 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            beat.runners[i].finish_time = hi;
        }
    }
    beat.duration = beat
        .runners
        .iter()
        .map(|track| track.finish_time)
        .fold(0.0, f32::max);
}

struct PlaySequence {
    beats: Vec<BoxBeat>,
    index: usize,
    elapsed: f32,
    generation: u64,
}

impl PlaySequence {
    fn current(&self) -> Option<(&BoxBeat, f32)> {
        self.beats.get(self.index).map(|beat| (beat, self.elapsed))
    }
}

#[derive(Resource)]
pub(super) struct Playback {
    revision: u64,
    seen_resolutions: usize,
    committed_diamonds: [Diamond; 2],
    next_generation: u64,
    sequence: Option<PlaySequence>,
    deferred: Option<Vec<BoxBeat>>,
}

impl Playback {
    /// Initialize from the current committed state with zero playback so opening
    /// or reopening a saved match lands directly on the latest committed board.
    pub(super) fn new(game: &Game, seat: Seat) -> Self {
        let view = game.observe(seat);
        let (seen_resolutions, committed_diamonds) = view
            .field
            .as_ref()
            .map_or((0, [Diamond::default(); 2]), |field| {
                (field.resolutions.len(), field.diamonds)
            });
        Self {
            revision: view.revision,
            seen_resolutions,
            committed_diamonds,
            next_generation: 1,
            sequence: None,
            deferred: None,
        }
    }

    pub(super) fn moving(&self) -> bool {
        self.sequence.is_some()
    }

    pub(super) fn title(&self) -> Option<&'static str> {
        self.moving().then_some("Base running")
    }

    pub(super) fn beat_label(&self) -> Option<String> {
        self.sequence
            .as_ref()
            .and_then(|seq| seq.current().map(|(beat, _)| beat.label()))
    }

    pub(super) fn skip(&mut self) {
        self.sequence = None;
        self.deferred = None;
    }

    fn start(&mut self, beats: Vec<BoxBeat>) {
        if beats.is_empty() {
            self.sequence = None;
            return;
        }
        let generation = self.next_generation;
        self.next_generation += 1;
        self.sequence = Some(PlaySequence {
            beats,
            index: 0,
            elapsed: 0.0,
            generation,
        });
    }
}

#[derive(Component)]
pub(super) struct Skip;

#[derive(Component)]
pub(super) struct Status;

#[derive(Clone, Copy, Component)]
pub(super) enum AnimatedPin {
    Runner(usize),
    Stationary(usize),
    Removal(usize),
}

pub(super) fn click_skip(event: On<PointerClick>, mut playback: ResMut<Playback>) {
    if event.button == PointerButton::Primary {
        playback.skip();
    }
}

pub(super) fn advance(
    session: Res<Session>,
    mut playback: ResMut<Playback>,
    shuffle: Option<Res<shuffle::Playback>>,
    time: Res<Time>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Query<(), With<Skip>>,
    mut requests: Option<MessageReader<ActionRequest>>,
) {
    let revision = session.game.revision();
    let mut accessible_skip = false;
    if let Some(requests) = &mut requests {
        for request in requests.read() {
            accessible_skip |= request.action == AccessibleAction::Click
                && Entity::try_from_bits(request.target_node.0)
                    .is_some_and(|button| buttons.contains(button));
        }
    }
    let skip = keys
        .as_deref()
        .is_some_and(|keys| keys.just_pressed(KeyCode::Space))
        || accessible_skip;
    let shuffle_holding = shuffle
        .as_deref()
        .and_then(shuffle::Playback::pending_draw)
        .is_some();

    if revision != playback.revision {
        let view = session.game.observe(session.seat);
        let prev_revision = playback.revision;
        let prev_seen = playback.seen_resolutions;
        let prev_diamonds = playback.committed_diamonds;

        // Immediately settle any prior motion so a second play never duplicates pins.
        playback.skip();

        if let Some(field) = view.field.as_ref() {
            let sequential = prev_revision.checked_add(1) == Some(revision);
            if sequential && field.resolutions.len() > prev_seen {
                let new_steps = &field.resolutions[prev_seen..];
                let beats = plan_beats(prev_diamonds, new_steps);
                if !beats.is_empty() {
                    if shuffle_holding {
                        playback.deferred = Some(beats);
                    } else {
                        playback.start(beats);
                    }
                }
            }
            playback.seen_resolutions = field.resolutions.len();
            playback.committed_diamonds = field.diamonds;
        } else {
            playback.seen_resolutions = 0;
            playback.committed_diamonds = [Diamond::default(); 2];
        }
        playback.revision = revision;
        return;
    }

    if skip {
        playback.skip();
        return;
    }

    if !shuffle_holding
        && playback.sequence.is_none()
        && let Some(beats) = playback.deferred.take()
    {
        playback.start(beats);
    }

    let Some(sequence) = &mut playback.sequence else {
        return;
    };
    sequence.elapsed += time.delta_secs();
    while let Some(beat) = sequence.beats.get(sequence.index) {
        let total = beat.total_duration();
        if sequence.elapsed < total {
            break;
        }
        sequence.elapsed -= total;
        sequence.index += 1;
        sequence.generation += 1;
    }
    if sequence.index >= sequence.beats.len() {
        playback.sequence = None;
    }
}

pub(super) fn draw(
    mut commands: Commands,
    session: Res<Session>,
    interface: Res<Interface>,
    playback: Res<Playback>,
    pins: Option<Res<Pins>>,
    board: Query<&field::Layout>,
    existing: Query<Entity, With<AnimatedPin>>,
    mut shown: Local<Option<(u64, Seat, bool)>>,
) {
    let shows_stadium = session.game.has_field()
        && board
            .single()
            .map_or(true, |layout| layout.shows_stadium(&interface));
    let key = playback
        .sequence
        .as_ref()
        .filter(|_| shows_stadium)
        .map(|seq| (seq.generation, session.seat, shows_stadium));
    if *shown == key {
        return;
    }
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    *shown = key;

    let Some((beat, elapsed)) = playback
        .sequence
        .as_ref()
        .filter(|_| shows_stadium)
        .and_then(PlaySequence::current)
    else {
        return;
    };
    let pin_scenes = match pins.as_deref() {
        Some(Pins::Ready(scenes)) => Some(scenes),
        _ => None,
    };

    for (index, track) in beat.stationary.iter().enumerate() {
        let transform = beat.sample_stationary(index, elapsed);
        spawn_animated_pin(
            &mut commands,
            pin_scenes,
            track.seat,
            track.runner,
            session.seat,
            AnimatedPin::Stationary(index),
            transform,
            Visibility::Visible,
        );
    }
    for (index, track) in beat.runners.iter().enumerate() {
        let sampled = beat.sample_runner(index, elapsed);
        spawn_animated_pin(
            &mut commands,
            pin_scenes,
            track.seat,
            track.advance.runner,
            session.seat,
            AnimatedPin::Runner(index),
            sampled.transform,
            if sampled.visible {
                Visibility::Visible
            } else {
                Visibility::Hidden
            },
        );
    }
    for (index, track) in beat.removals.iter().enumerate() {
        let (transform, visible) = beat.sample_removal(index, elapsed);
        spawn_animated_pin(
            &mut commands,
            pin_scenes,
            track.seat,
            track.runner,
            session.seat,
            AnimatedPin::Removal(index),
            transform,
            if visible {
                Visibility::Visible
            } else {
                Visibility::Hidden
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_animated_pin(
    commands: &mut Commands,
    pin_scenes: Option<&PinScenes>,
    seat: Seat,
    runner: Runner,
    viewer: Seat,
    marker: AnimatedPin,
    transform: Transform,
    visibility: Visibility,
) {
    let mut entity = commands.spawn((marker, transform, visibility, Pickable::IGNORE));
    if let Some(scenes) = pin_scenes {
        let pin_scene = scenes.for_speed(runner.speed);
        let rim_scene = (seat != viewer).then(|| scenes.opponent_rim.clone());
        entity.with_children(|pin| {
            pin.spawn((WorldAssetRoot(pin_scene), Pickable::IGNORE));
            if let Some(rim) = rim_scene {
                pin.spawn((OpponentRim, WorldAssetRoot(rim), Pickable::IGNORE));
            }
        });
    }
}

pub(super) fn animate(
    playback: Res<Playback>,
    mut pins: Query<(&AnimatedPin, &mut Transform, &mut Visibility)>,
) {
    let Some((beat, elapsed)) = playback.sequence.as_ref().and_then(PlaySequence::current) else {
        return;
    };
    for (pin, mut transform, mut visibility) in &mut pins {
        match *pin {
            AnimatedPin::Stationary(index) if index < beat.stationary.len() => {
                transform.set_if_neq(beat.sample_stationary(index, elapsed));
            }
            AnimatedPin::Runner(index) if index < beat.runners.len() => {
                let sampled = beat.sample_runner(index, elapsed);
                transform.set_if_neq(sampled.transform);
                visibility.set_if_neq(if sampled.visible {
                    Visibility::Visible
                } else {
                    Visibility::Hidden
                });
            }
            AnimatedPin::Removal(index) if index < beat.removals.len() => {
                let (next_tf, visible) = beat.sample_removal(index, elapsed);
                transform.set_if_neq(next_tf);
                visibility.set_if_neq(if visible {
                    Visibility::Visible
                } else {
                    Visibility::Hidden
                });
            }
            _ => {}
        }
    }
}

pub(super) fn status(playback: Res<Playback>, mut text: Query<&mut Text, With<Status>>) {
    if let Some(label) = playback.beat_label()
        && let Ok(mut text) = text.single_mut()
        && text.0 != label
    {
        text.0 = label;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabletop::{
        card_focus, controls,
        pins::{RunnerPin, ScorekeeperTicket},
        stage,
        test_support::tabletop,
    };
    use baseball_highlights_unfolded::{Action, Card, Decision, GloveReview, Hit, HitBox, Threat};
    use std::time::Duration;

    fn dummy_scenes() -> PinScenes {
        let mut assets = Assets::<WorldAsset>::default();
        PinScenes {
            slow: assets.add(WorldAsset::new(World::new())),
            average: assets.add(WorldAsset::new(World::new())),
            fast: assets.add(WorldAsset::new(World::new())),
            opponent_rim: assets.add(WorldAsset::new(World::new())),
        }
    }

    fn make_runner(id: &str, instance: u8, speed: RunnerSpeed) -> Runner {
        Runner {
            card: Card {
                identity: id.parse().unwrap(),
                instance,
            },
            speed,
        }
    }

    #[test]
    fn approved_one_base_durations_and_distinct_rigid_body_gaits() {
        assert!((base_duration(RunnerSpeed::Slow) - 1.28).abs() < 1e-6);
        assert!((base_duration(RunnerSpeed::Average) - 1.04).abs() < 1e-6);
        assert!((base_duration(RunnerSpeed::Fast) - 0.84).abs() < 1e-6);

        // At start (0.0) and end (1.0), all three speeds rest upright on the ground.
        for speed in [RunnerSpeed::Slow, RunnerSpeed::Average, RunnerSpeed::Fast] {
            for edge in [0.0_f32, 1.0] {
                let pose = gait_sample(speed, edge, 1.0);
                assert!(pose.rise.abs() < 1e-5);
                assert!(pose.pitch_rad.abs() < 1e-5);
                assert!(pose.roll_rad.abs() < 1e-5);
            }
        }

        // Sample densely over one base: verify each gait's signature motion.
        let sample = |speed: RunnerSpeed| {
            let mut max_rise = 0.0_f32;
            let mut max_pitch = 0.0_f32;
            let mut min_roll = 0.0_f32;
            let mut max_roll = 0.0_f32;
            for step in 0..=100 {
                let p = step as f32 / 100.0;
                let g = gait_sample(speed, p, 1.0);
                max_rise = max_rise.max(g.rise);
                max_pitch = max_pitch.max(g.pitch_rad.to_degrees());
                min_roll = min_roll.min(g.roll_rad.to_degrees());
                max_roll = max_roll.max(g.roll_rad.to_degrees());
            }
            (max_rise, max_pitch, min_roll, max_roll)
        };
        let (slow_rise, _, slow_min_roll, slow_max_roll) = sample(RunnerSpeed::Slow);
        let (avg_rise, avg_pitch, avg_min_roll, avg_max_roll) = sample(RunnerSpeed::Average);
        let (fast_rise, fast_pitch, fast_min_roll, fast_max_roll) = sample(RunnerSpeed::Fast);

        // Slow rocks both sides asymmetrically.
        assert!(
            slow_min_roll < -4.0 && slow_max_roll > 4.0,
            "Slow must rock side-to-side: min={slow_min_roll}, max={slow_max_roll}"
        );
        // Average has small regular vertical rise, modest forward lean, no side rock.
        assert!(avg_rise > fast_rise && avg_rise < slow_rise);
        assert!(avg_pitch > 4.0 && avg_pitch < 11.0);
        assert!(avg_min_roll.abs() < 1e-4 && avg_max_roll.abs() < 1e-4);
        // Fast has strong forward lean (~17.5 deg) and minimal bounce.
        assert!(fast_pitch > 15.0 && fast_pitch < 20.0);
        assert!(fast_rise > 0.05 && fast_rise < avg_rise);
        assert!(fast_min_roll.abs() < 1e-4 && fast_max_roll.abs() < 1e-4);

        // Forward lean tilts the pin head (+Y) in the direction of travel around foot pivot Y=0.
        let forward = Vec3::new(1.0, 0.0, -1.0).normalize();
        let tf = compose_pin_transform(
            HOME_PLATE,
            forward,
            gait_sample(RunnerSpeed::Fast, 0.5, 1.0),
        );
        let head_dir = tf.rotation * Vec3::Y;
        assert!(
            head_dir.dot(forward) > 0.25,
            "Fast forward lean must tilt pin top toward travel direction: dot={}",
            head_dir.dot(forward)
        );
        assert!(tf.translation.y >= BASE_TOP_Y);
    }

    #[test]
    fn intermediate_base_rounding_touches_bags_bows_outward_and_keeps_smooth_tangent() {
        let seat = Seat::NewYork;
        // Home (0) -> 1B (1) -> 2B (2) -> 3B (3) -> Home (4)
        let (p0, _) = diamond_path_sample(seat, 0, 4, false, false, 0.0);
        let (p1, t1_before) = diamond_path_sample(seat, 0, 4, false, false, 0.9999);
        let (p1_exact, t1_after) = diamond_path_sample(seat, 0, 4, false, false, 1.0001);
        let (p2, _) = diamond_path_sample(seat, 0, 4, false, false, 2.0);
        let (p3, _) = diamond_path_sample(seat, 0, 4, false, false, 3.0);
        let (p4, _) = diamond_path_sample(seat, 0, 4, false, false, 4.0);

        assert!(p0.distance(HOME_PLATE) < 1e-3);
        assert!(p1.distance(intermediate_bag(1)) < 0.05);
        assert!(p1_exact.distance(intermediate_bag(1)) < 0.05);
        assert!(p2.distance(intermediate_bag(2)) < 1e-3);
        assert!(p3.distance(intermediate_bag(3)) < 1e-3);
        assert!(p4.distance(HOME_PLATE) < 1e-3);

        // C¹ tangent continuity across 1B.
        assert!(
            t1_before.dot(t1_after) > 0.995,
            "Tangent must stay smooth rounding 1B: dot={}",
            t1_before.dot(t1_after)
        );

        // Midpoint of 1B->2B bows outward (farther from pitcher's mound at midpoint of Home..2B)
        // rather than cutting across the infield grass.
        let mound = HOME_PLATE.lerp(intermediate_bag(2), 0.5);
        let straight_mid = intermediate_bag(1).lerp(intermediate_bag(2), 0.5);
        let (curve_mid, _) = diamond_path_sample(seat, 0, 4, false, false, 1.5);
        assert!(
            curve_mid.distance(mound) > straight_mid.distance(mound) + 0.5,
            "Rounding path must bow outward from mound: curve={}, straight={}",
            curve_mid.distance(mound),
            straight_mid.distance(mound)
        );
    }

    #[test]
    fn fast_trailing_runner_never_passes_slow_lead_runner_and_scorers_clear_at_home() {
        // Slow runner on 1B (1 -> Home, 3 * 1.28 = 3.84 s) ahead of Fast batter hitting HR
        // (Home -> Home, 4 * 0.84 = 3.36 s). Without clearance enforcement, Fast would pass Slow!
        let slow = make_runner("FA-096", 1, RunnerSpeed::Slow);
        let fast = make_runner("FA-082", 2, RunnerSpeed::Fast);
        let before = [
            Diamond::default(),
            Diamond {
                score: 0,
                bases: [Some(slow), None, None],
            },
        ];
        let after = [
            Diamond::default(),
            Diamond {
                score: 2,
                bases: [None; 3],
            },
        ];
        let res = PlayResolution {
            occurrence: 1,
            seat: Seat::NewYork,
            kind: ResolutionKind::Hit {
                threat: Threat {
                    target: HitBox {
                        card: fast.card,
                        number: 1,
                    },
                    hit: Hit::HomeRun,
                    batter: fast,
                },
            },
            advances: vec![
                RunnerAdvance {
                    runner: slow,
                    from_base: Some(1),
                    to_base: None,
                },
                RunnerAdvance {
                    runner: fast,
                    from_base: None,
                    to_base: None,
                },
            ],
            removed: [None; 3],
            runs: 2,
            diamonds: after,
        };
        let beats = plan_beats(before, &[res]);
        assert_eq!(beats.len(), 1);
        let beat = &beats[0];
        // Lead runner (Slow) takes exact uninterrupted 3 * 1.28 = 3.84 s.
        assert!((beat.runners[0].finish_time - 3.0 * SLOW_BASE_SECS).abs() < 1e-3);
        // Fast trailing runner finishes AFTER Slow clears Home.
        assert!(
            beat.runners[1].finish_time > beat.runners[0].finish_time + 0.1,
            "Trailing Fast runner must cross home after Slow lead runner: slow={}, fast={}",
            beat.runners[0].finish_time,
            beat.runners[1].finish_time
        );

        // At every point while Slow is still on the field, Fast stays behind by >= MIN_RUNNER_SEPARATION.
        for step in 0..=400 {
            let t = beat.duration * step as f32 / 400.0;
            let s_lead = beat.sample_runner(0, t);
            let s_trail = beat.sample_runner(1, t);
            if s_lead.visible && s_trail.visible {
                assert!(
                    s_trail.station <= s_lead.station - MIN_RUNNER_SEPARATION + 1e-3,
                    "Trailing runner violated separation at t={t:.3}: trail={}, lead={}",
                    s_trail.station,
                    s_lead.station
                );
            }
        }
        // Once Slow finishes, Slow clears (invisible) while Fast still runs to Home, then Fast clears too.
        let after_slow = beat.runners[0].finish_time + 0.05;
        assert!(!beat.sample_runner(0, after_slow).visible);
        assert!(beat.sample_runner(1, after_slow).visible);
        assert!(!beat.sample_runner(1, beat.duration + 0.01).visible);
    }

    #[test]
    fn forced_walk_only_moves_forced_chain_and_keeps_unforced_third_stationary() {
        let batter = make_runner("ST-015", 1, RunnerSpeed::Average);
        let r1 = make_runner("ST-010", 2, RunnerSpeed::Slow);
        let r3 = make_runner("ST-014", 3, RunnerSpeed::Fast);
        let before = [
            Diamond {
                score: 0,
                bases: [Some(r1), None, Some(r3)],
            },
            Diamond::default(),
        ];
        let after = [
            Diamond {
                score: 0,
                bases: [Some(batter), Some(r1), Some(r3)],
            },
            Diamond::default(),
        ];
        // Note: Diamond::resolve_hit emits Walk advances batter-first!
        let res = PlayResolution {
            occurrence: 1,
            seat: Seat::SanFrancisco,
            kind: ResolutionKind::Hit {
                threat: Threat {
                    target: HitBox {
                        card: batter.card,
                        number: 1,
                    },
                    hit: Hit::Walk,
                    batter,
                },
            },
            advances: vec![
                RunnerAdvance {
                    runner: batter,
                    from_base: None,
                    to_base: Some(1),
                },
                RunnerAdvance {
                    runner: r1,
                    from_base: Some(1),
                    to_base: Some(2),
                },
            ],
            removed: [None; 3],
            runs: 0,
            diamonds: after,
        };
        let beats = plan_beats(before, &[res]);
        assert_eq!(beats.len(), 1);
        let beat = &beats[0];
        // Lead runner (1B -> 2B) scheduled FIRST, batter (Home -> 1B) SECOND.
        assert_eq!(beat.runners.len(), 2);
        assert_eq!(beat.runners[0].start_station, 1);
        assert_eq!(beat.runners[0].end_station, 2);
        assert_eq!(beat.runners[1].start_station, 0);
        assert_eq!(beat.runners[1].end_station, 1);
        assert!(beat.runners[0].start_time < beat.runners[1].start_time);
        // Unforced 3B runner remains stationary!
        assert_eq!(beat.stationary.len(), 1);
        assert_eq!(beat.stationary[0].base, 2);
        assert_eq!(beat.stationary[0].runner, r3);
    }

    fn setup_motion_app(game: Game, seat: Seat) -> App {
        let faces = (1_u8..=120).map(|serial| {
            let prefix = if serial <= 60 { "ST" } else { "FA" };
            format!("{prefix}-{serial:03}").parse().unwrap()
        });
        let playback = Playback::new(&game, seat);
        let (mut app, _) = tabletop(game, seat, faces);
        app.insert_resource(playback)
            .insert_resource(Pins::Ready(dummy_scenes()))
            .init_resource::<ButtonInput<KeyCode>>()
            .add_message::<ActionRequest>()
            .add_systems(
                Update,
                (
                    advance,
                    controls::draw,
                    stage::draw,
                    draw,
                    animate,
                    pins::present_ticket,
                )
                    .chain(),
            );
        app.update();
        app
    }

    fn step_app(app: &mut App, secs: f32) {
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(secs));
        app.update();
    }

    fn settled_pins(app: &mut App) -> Vec<(Seat, u8, Card, Vec3)> {
        let mut out: Vec<_> = app
            .world_mut()
            .query::<(&RunnerPin, &Transform)>()
            .iter(app.world())
            .map(|(pin, tf)| (pin.seat, pin.base, pin.runner.card, tf.translation))
            .collect();
        out.sort_by_key(|(seat, base, _, _)| (seat_index(*seat), *base));
        out
    }

    #[test]
    fn uninterrupted_skip_and_reopen_land_identically_from_both_seats_and_hide_ticket_in_motion() {
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("maris-motion.json");
            let game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
            let initial_bytes = std::fs::read(&path).unwrap();
            let mut app = setup_motion_app(game, seat);

            // Reopen/startup starts settled with zero motion.
            assert!(!app.world().resource::<Playback>().moving());
            assert_eq!(settled_pins(&mut app).len(), 1);
            assert_eq!(
                app.world_mut()
                    .query::<&AnimatedPin>()
                    .iter(app.world())
                    .count(),
                0
            );

            // Focus the 2B runner pin so a Scorekeeper ticket is open before the play.
            {
                let view = app.world().resource::<Session>().game.observe(seat);
                let runner = view.field.as_ref().unwrap().diamonds[1].bases[1].unwrap();
                let region = card_focus::Region {
                    target: card_focus::Target::new(
                        &view,
                        card_focus::Source::RunnerPin(Seat::NewYork, 1, runner.card),
                    ),
                    part: card_focus::Part::Face,
                };
                app.world_mut()
                    .resource_mut::<card_focus::Interaction>()
                    .focus_accessible(region);
                // Force ticket visibility via direct interact/ticket pass.
                let pin_entity = app
                    .world_mut()
                    .query_filtered::<Entity, With<RunnerPin>>()
                    .single(app.world())
                    .unwrap();
                app.world_mut().spawn(ScorekeeperTicket {
                    pin: pin_entity,
                    seat: Seat::NewYork,
                    base: 1,
                    card: runner.card,
                    shared_base: false,
                });
            }

            // SF cancels Maris's HomeRun (box 2) -> Single survives: 2B runner scores, Maris -> 1B.
            let target = {
                let sf = app
                    .world()
                    .resource::<Session>()
                    .game
                    .observe(Seat::SanFrancisco);
                let Some(Decision::Glove { ref targets }) = sf.decision else {
                    panic!("expected Glove");
                };
                let sub = sf.submission(Action::CancelHit {
                    target: targets[1].target,
                });
                let mut writer = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
                writer.submit(sub).unwrap();
                targets[1].target
            };
            let _ = target;
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .refresh()
                .unwrap();
            step_app(&mut app, 0.05);

            // Motion is active, ScorekeeperTicket is cleared, stationary RunnerPins are replaced by AnimatedPins.
            assert!(app.world().resource::<Playback>().moving());
            assert_eq!(
                app.world_mut()
                    .query::<&ScorekeeperTicket>()
                    .iter(app.world())
                    .count(),
                0,
                "Stale Scorekeeper ticket must be cleared during runner motion"
            );
            assert_eq!(settled_pins(&mut app).len(), 0);
            assert_eq!(
                app.world_mut()
                    .query::<&AnimatedPin>()
                    .iter(app.world())
                    .count(),
                2
            );

            // Run uninterrupted to completion (~2.1 s total).
            for _ in 0..30 {
                step_app(&mut app, 0.1);
            }
            assert!(!app.world().resource::<Playback>().moving());
            let uninterrupted_pins = settled_pins(&mut app);
            let uninterrupted_obs = app.world().resource::<Session>().game.observe(seat);
            assert_eq!(uninterrupted_pins.len(), 1);
            assert_eq!(uninterrupted_pins[0].0, Seat::NewYork);
            assert_eq!(uninterrupted_pins[0].1, 0); // 1B
            assert_eq!(
                app.world_mut()
                    .query::<&AnimatedPin>()
                    .iter(app.world())
                    .count(),
                0
            );

            // Now repeat with Space skip mid-motion from the exact same initial save!
            let path_skip = dir.path().join("maris-skip.json");
            std::fs::write(&path_skip, &initial_bytes).unwrap();
            let game_skip = Game::open_glove_review(&path_skip, GloveReview::Maris).unwrap();
            let mut app_skip = setup_motion_app(game_skip, seat);
            {
                let mut writer = Game::open_glove_review(&path_skip, GloveReview::Maris).unwrap();
                let sf = writer.observe(Seat::SanFrancisco);
                let Some(Decision::Glove { targets }) = sf.decision.clone() else {
                    panic!("expected Glove");
                };
                writer
                    .submit(sf.submission(Action::CancelHit {
                        target: targets[1].target,
                    }))
                    .unwrap();
            }
            app_skip
                .world_mut()
                .resource_mut::<Session>()
                .game
                .refresh()
                .unwrap();
            step_app(&mut app_skip, 0.25);
            assert!(app_skip.world().resource::<Playback>().moving());
            app_skip
                .world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::Space);
            step_app(&mut app_skip, 0.016);
            app_skip
                .world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .release(KeyCode::Space);
            assert!(!app_skip.world().resource::<Playback>().moving());
            assert_eq!(settled_pins(&mut app_skip), uninterrupted_pins);
            assert_eq!(
                app_skip
                    .world()
                    .resource::<Session>()
                    .game
                    .observe(seat)
                    .field,
                uninterrupted_obs.field
            );

            // Same-build reopen lands identically with zero motion.
            let reopened = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
            let mut app_reopen = setup_motion_app(reopened, seat);
            assert!(!app_reopen.world().resource::<Playback>().moving());
            assert_eq!(settled_pins(&mut app_reopen), uninterrupted_pins);
            assert_eq!(
                app_reopen
                    .world()
                    .resource::<Session>()
                    .game
                    .observe(seat)
                    .field,
                uninterrupted_obs.field
            );
        }
    }

    #[test]
    fn second_committed_play_during_motion_never_duplicates_pins_or_double_applies_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mid-motion.json");
        let mut writer = Game::open_game_one(&path, Some(3)).unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            writer
                .submit(writer.observe(seat).submission(Action::KeepSix))
                .unwrap();
        }
        // Play 1 (SF 8, Double threat), Play 2 (NY 60, Triple threat -> resolves SF Double!).
        let play_serial = |g: &mut Game, seat: Seat, serial: u8| {
            let v = g.observe(seat);
            let Some(Decision::PlayCard { hand, .. }) = &v.decision else {
                panic!("expected play");
            };
            let card = hand
                .iter()
                .find(|p| p.card.identity.serial() == serial)
                .unwrap()
                .card;
            g.submit(v.submission(Action::PlayCard { card })).unwrap();
        };
        play_serial(&mut writer, Seat::SanFrancisco, 8);

        // Open SF's tabletop before NY plays 60.
        let sf_game = Game::open_game_one(&path, Some(3)).unwrap();
        let mut app = setup_motion_app(sf_game, Seat::SanFrancisco);

        // Play 2 commits (NY 60 resolves SF's Double -> SF runner runs Home -> 2B).
        play_serial(&mut writer, Seat::NewYork, 60);
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        step_app(&mut app, 0.30);
        assert!(
            app.world().resource::<Playback>().moving(),
            "SF's Double should be animating mid-motion"
        );

        // WHILE SF's Double is still mid-motion, SF commits Play 3 (SF 11 Clutch Double + resolves NY Triple)!
        play_serial(&mut writer, Seat::SanFrancisco, 11);
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        step_app(&mut app, 0.05);
        assert!(
            app.world().resource::<Playback>().moving(),
            "Second committed play should immediately start its own motion sequence"
        );

        // Let Play 3's two beats (Clutch Double + NY Triple) finish completely.
        for _ in 0..80 {
            step_app(&mut app, 0.1);
        }
        assert!(!app.world().resource::<Playback>().moving());
        assert_eq!(
            app.world_mut()
                .query::<&AnimatedPin>()
                .iter(app.world())
                .count(),
            0
        );

        // Compare settled pins, score, bases, and next decision against fresh reopen.
        let reopened = Game::open_game_one(&path, Some(3)).unwrap();
        let expected_obs = reopened.observe(Seat::SanFrancisco);
        let mut app_reopen = setup_motion_app(reopened, Seat::SanFrancisco);

        let actual_obs = app
            .world()
            .resource::<Session>()
            .game
            .observe(Seat::SanFrancisco);
        assert_eq!(actual_obs, expected_obs);
        assert_eq!(actual_obs.field.as_ref().unwrap().diamonds[0].score, 1);
        assert_eq!(actual_obs.field.as_ref().unwrap().diamonds[1].score, 0);
        assert_eq!(
            settled_pins(&mut app),
            settled_pins(&mut app_reopen),
            "Mid-motion second play must yield zero duplicate pins and exact settled positions"
        );
        // Exactly 2 pins on field: SF on 2B (card 11) and NY on 3B (card 60).
        assert_eq!(settled_pins(&mut app).len(), 2);
    }

    #[test]
    fn accesskit_click_on_skip_control_settles_motion_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a11y-skip.json");
        let game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let mut app = setup_motion_app(game, Seat::SanFrancisco);
        {
            let mut writer = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
            let sf = writer.observe(Seat::SanFrancisco);
            let Some(Decision::Glove { targets }) = sf.decision.clone() else {
                panic!("expected Glove");
            };
            writer
                .submit(sf.submission(Action::CancelHit {
                    target: targets[0].target,
                }))
                .unwrap();
        }
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        step_app(&mut app, 0.15);
        assert!(app.world().resource::<Playback>().moving());

        let skip_btn = app.world_mut().spawn(Skip).id();
        app.world_mut()
            .write_message(ActionRequest(accesskit::ActionRequest {
                action: AccessibleAction::Click,
                target_tree: accesskit::TreeId::ROOT,
                target_node: accesskit::NodeId(skip_btn.to_bits()),
                data: None,
            }));
        step_app(&mut app, 0.016);
        assert!(
            !app.world().resource::<Playback>().moving(),
            "AccessKit click on Skip must settle base running immediately"
        );
        assert_eq!(settled_pins(&mut app).len(), 0);
    }

    #[test]
    fn multi_box_wiffle_plays_sequential_beats_and_advances_box_one_batter_on_box_two() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wiffle-motion.json");
        let game = Game::open_glove_review(&path, GloveReview::Rulebook).unwrap();
        let mut app = setup_motion_app(game, Seat::SanFrancisco);

        {
            let mut writer = Game::open_glove_review(&path, GloveReview::Rulebook).unwrap();
            let sf = writer.observe(Seat::SanFrancisco);
            let Some(Decision::Glove { targets }) = sf.decision.clone() else {
                panic!("expected Glove");
            };
            writer
                .submit(sf.submission(Action::CancelHit {
                    target: targets[1].target,
                }))
                .unwrap();
        }
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        step_app(&mut app, 0.10);

        // Beat 0 (Box 1): 1 moving pin (Wiffle Home -> 1B).
        assert!(app.world().resource::<Playback>().moving());
        assert_eq!(
            app.world_mut()
                .query::<&AnimatedPin>()
                .iter(app.world())
                .count(),
            1
        );

        // Advance past Box 1 (1.28 s) + INTER_BOX_GAP (0.24 s) into Beat 1 (Box 3).
        for _ in 0..16 {
            step_app(&mut app, 0.1);
        }
        assert!(app.world().resource::<Playback>().moving());
        assert_eq!(
            app.world_mut()
                .query::<&AnimatedPin>()
                .iter(app.world())
                .count(),
            2,
            "Box 3 must animate both box-1's runner (1B -> 2B) and box-3's batter (Home -> 1B)"
        );

        // Finish Beat 1 and verify exact settled pins on 1B and 2B with opponent rims for SF viewer.
        for _ in 0..20 {
            step_app(&mut app, 0.1);
        }
        assert!(!app.world().resource::<Playback>().moving());
        let pins = settled_pins(&mut app);
        assert_eq!(pins.len(), 2);
        assert_eq!(pins[0].0, Seat::NewYork);
        assert_eq!(pins[0].1, 0);
        assert_eq!(pins[1].0, Seat::NewYork);
        assert_eq!(pins[1].1, 1);
        assert_eq!(
            app.world_mut()
                .query::<&OpponentRim>()
                .iter(app.world())
                .count(),
            2,
            "Settled opponent pins must restore exact OpponentRim children"
        );
    }
}
