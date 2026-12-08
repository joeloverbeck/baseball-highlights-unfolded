//! Rigid-body base-running, hit-equipment and shelf-clearing choreography
//! driven strictly from committed per-box `PlayResolution` records.
//!
//! Each committed box becomes a `BoxBeat` with an optional `HitRoute` (pitch,
//! `0.600 s` bat contact, ball flight, bounce, glove pocket occlusion and
//! return) synchronized with surviving shelf-disc clearing and base running.
//! Both seats observe the same public resolutions and replay the same play;
//! Skip, reopen and mid-motion commits always land cleanly on the exact
//! committed board.

use super::{
    Session,
    controls::Interface,
    equipment::{Equipment, EquipmentAssets},
    field, harbor,
    hit_route::{self, HitRoute, PreviousRoute, RouteContext, geometry::smoothstep},
    pins::{self, OwnershipCollar, PIN_HEIGHT, PinScenes, Pins},
    score_ribbon::{DECAY_FADE_SECS, DECAY_HOLD_SECS, SETTLED_MIN_HOLD_SECS, ScoreCue},
    shelves::{self, DiscSlot, ShelfAssets, Shelves},
    shuffle,
};
use accesskit::Action as AccessibleAction;
use baseball_highlights_unfolded::{
    Diamond, Event, FieldView, Game, HitBox, PlayResolution, Player, ResolutionKind, Runner,
    RunnerAdvance, RunnerSpeed, Seat,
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
pub(super) struct RunnerTiming {
    pub(super) advance: RunnerAdvance,
    pub(super) start_station: usize,
    pub(super) end_station: usize,
    pub(super) start_time: f32,
    pub(super) natural_duration: f32,
    pub(super) finish_time: f32,
}

impl RunnerTiming {
    pub(super) fn scores(&self) -> bool {
        self.advance.to_base.is_none()
    }

    fn runner_speed(&self) -> RunnerSpeed {
        self.advance.runner.speed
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
#[derive(Clone, Debug, PartialEq)]
pub(super) struct BoxBeat {
    pub(super) resolution: PlayResolution,
    pub(super) before_diamonds: [Diamond; 2],
    pub(super) lead_in: f32,
    pub(super) route: Option<HitRoute>,
    /// Ordered lead runner first (descending `start_station`).
    pub(super) runners: Vec<RunnerTiming>,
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

fn runner_station_in(runners: &[RunnerTiming], index: usize, t: f32) -> f32 {
    let track = &runners[index];
    let mut station = track.natural_station(t);
    if index > 0 {
        let blocker = blocker_station_in(runners, index - 1, t);
        station = station
            .min(blocker - MIN_RUNNER_SEPARATION)
            .clamp(track.start_station as f32, track.end_station as f32);
    }
    station
}

fn blocker_station_in(runners: &[RunnerTiming], index: usize, t: f32) -> f32 {
    let track = &runners[index];
    let station = runner_station_in(runners, index, t);
    if track.scores() && t > track.finish_time {
        // Virtual continuation past home plate so a trailing scorer smoothly
        // crosses home `MIN_RUNNER_SEPARATION` behind the lead scorer.
        4.0 + (t - track.finish_time) / base_duration(track.runner_speed())
    } else {
        station
    }
}

fn solve_runner_finish_times(runners: &mut [RunnerTiming]) {
    for i in 0..runners.len() {
        let nat_end = runners[i].start_time + runners[i].natural_duration;
        let target = runners[i].end_station as f32;
        if i == 0 || runner_station_in(runners, i, nat_end) >= target - 1e-4 {
            runners[i].finish_time = nat_end;
        } else {
            // Find the earliest time >= nat_end where the lead-runner clearance lets
            // this trailing runner reach `target`.
            let mut lo = nat_end;
            let mut hi = nat_end + 8.0;
            while runner_station_in(runners, i, hi) < target - 1e-4 && hi < 60.0 {
                hi += 8.0;
            }
            for _ in 0..32 {
                let mid = 0.5 * (lo + hi);
                if runner_station_in(runners, i, mid) >= target - 1e-4 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            runners[i].finish_time = hi;
        }
    }
}

/// Prepare the advances in lead-runner order, then solve for clearance.
pub(super) fn solve_runner_timing(advances: &[RunnerAdvance], lead_in: f32) -> Vec<RunnerTiming> {
    let mut ordered = advances.to_vec();
    ordered.sort_by_key(|a| std::cmp::Reverse(a.from_base.unwrap_or(0)));

    let mut runners = Vec::with_capacity(ordered.len());
    for (idx, advance) in ordered.into_iter().enumerate() {
        let start_station = advance.from_base.unwrap_or(0);
        let end_station = advance.to_base.unwrap_or(4);
        let bases = (end_station - start_station) as f32;
        let start_time = lead_in + idx as f32 * LEAD_STAGGER_SECS;
        let natural_duration = bases * base_duration(advance.runner.speed);
        runners.push(RunnerTiming {
            advance,
            start_station,
            end_station,
            start_time,
            natural_duration,
            finish_time: start_time + natural_duration,
        });
    }
    solve_runner_finish_times(&mut runners);
    runners
}

#[derive(Clone, Copy)]
pub(super) struct BatterFinish {
    pub(super) actual: f32,
    pub(super) unblocked: f32,
}

pub(super) fn batter_finish(runners: &[RunnerTiming]) -> Option<BatterFinish> {
    runners
        .iter()
        .find(|track| track.start_station == 0)
        .map(|track| BatterFinish {
            actual: track.finish_time,
            unblocked: track.start_time + track.natural_duration,
        })
}

impl BoxBeat {
    pub(super) fn contact_time(&self) -> f32 {
        self.lead_in
    }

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
            ResolutionKind::StolenBase { card } => {
                let name = Player::describe(card).map_or("Runner", |p| p.name);
                format!("{name} - Stolen Base")
            }
            ResolutionKind::RunnersRemoved { effect, .. } => effect.label().to_string(),
        }
    }

    /// Monotone non-passing station for runner `index` at beat time `t`.
    pub(super) fn runner_station(&self, index: usize, t: f32) -> f32 {
        runner_station_in(&self.runners, index, t)
    }

    /// Sample one moving runner's rigid-body transform and visibility at beat time `t`.
    pub(super) fn sample_runner(&self, index: usize, t: f32) -> SampledRunner {
        let track = &self.runners[index];
        // Scoring runners clear cleanly the moment they cross home plate.
        if track.scores() && t >= track.finish_time {
            return SampledRunner {
                transform: Transform::from_translation(HOME_PLATE),
                station: 4.0,
                visible: false,
            };
        }
        let station = self.runner_station(index, t);
        let start_shared =
            track.start_station > 0 && shared_base(&self.before_diamonds, track.start_station - 1);
        let end_shared =
            track.end_station < 4 && shared_base(&self.resolution.diamonds, track.end_station - 1);
        let (pos, forward) = diamond_path_sample(
            self.resolution.seat,
            track.start_station,
            track.end_station,
            start_shared,
            end_shared,
            station,
        );
        // Batters appear at home plate at contact, as their shelf disc clears.
        if track.start_station == 0 && t < self.lead_in {
            return SampledRunner {
                transform: compose_pin_transform(
                    pos,
                    forward,
                    gait_sample(track.runner_speed(), 0.0, 1.0),
                ),
                station,
                visible: false,
            };
        }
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

fn seat_index(seat: Seat) -> usize {
    usize::from(seat == Seat::NewYork)
}

fn shared_base(diamonds: &[Diamond; 2], base: usize) -> bool {
    diamonds[0].bases[base].is_some() && diamonds[1].bases[base].is_some()
}

/// Reconstruct the previous routed hit summary strictly from public prior
/// resolutions in this game, so both seats agree identically even after Skip
/// or reopening mid-game.
pub(super) fn previous_route_from_history(
    game_number: u8,
    prior_resolutions: &[PlayResolution],
) -> Option<PreviousRoute> {
    let mut current = [Diamond::default(); 2];
    let mut previous = None;
    for resolution in prior_resolutions {
        let after = resolution.diamonds;
        if let Some(route) = hit_route::plan_route_with_previous(
            RouteContext {
                game_number,
                resolution,
                before_diamonds: &current,
            },
            previous,
        ) {
            previous = Some(PreviousRoute::from_route(&route));
        }
        current = after;
    }
    previous
}

/// Build the ordered `BoxBeat` sequence from `before_diamonds` across a batch of
/// newly committed `PlayResolution`s without prior-hit repeat-avoidance history.
#[cfg(test)]
pub(super) fn plan_beats(
    game_number: u8,
    before_diamonds: [Diamond; 2],
    resolutions: &[PlayResolution],
) -> Vec<BoxBeat> {
    plan_beats_with_previous(game_number, before_diamonds, resolutions, None)
}

/// Build the ordered `BoxBeat` sequence from `before_diamonds` across a batch of
/// newly committed `PlayResolution`s, carrying deterministic mild repeat
/// avoidance from `initial_previous` across each routed hit in the batch.
pub(super) fn plan_beats_with_previous(
    game_number: u8,
    before_diamonds: [Diamond; 2],
    resolutions: &[PlayResolution],
    initial_previous: Option<PreviousRoute>,
) -> Vec<BoxBeat> {
    let mut beats = Vec::new();
    let mut current = before_diamonds;
    let mut previous = initial_previous;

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
                    route: None,
                    runners: Vec::new(),
                    stationary,
                    removals,
                    duration: REMOVAL_SECS,
                    trailing_hold: 0.0,
                }
            }
            ResolutionKind::StolenBase { .. } => {
                if resolution.advances.is_empty() {
                    current = after;
                    continue;
                }
                let lead_in = 0.0;
                let runners = solve_runner_timing(&resolution.advances, lead_in);
                let duration = runners
                    .iter()
                    .map(|track| track.finish_time)
                    .fold(0.0, f32::max);
                let stationary = collect_stationary(
                    &current,
                    &after,
                    resolution.seat,
                    &resolution.advances,
                    &[None; 3],
                );
                BoxBeat {
                    resolution: resolution.clone(),
                    before_diamonds: current,
                    lead_in,
                    route: None,
                    runners,
                    stationary,
                    removals: Vec::new(),
                    duration,
                    trailing_hold: 0.0,
                }
            }
            ResolutionKind::Hit { .. } | ResolutionKind::ImmediateHit { .. } => {
                if resolution.advances.is_empty() {
                    current = after;
                    continue;
                }
                let context = RouteContext {
                    game_number,
                    resolution,
                    before_diamonds: &current,
                };
                let lead_in = context.runner_lead_in();
                let runners = solve_runner_timing(&resolution.advances, lead_in);
                let route =
                    hit_route::plan_route_with_timing(context, previous, batter_finish(&runners));
                if let Some(ref routed) = route {
                    previous = Some(PreviousRoute::from_route(routed));
                }
                let runner_end = runners
                    .iter()
                    .map(|track| track.finish_time)
                    .fold(0.0, f32::max);
                let route_end = route.as_ref().map_or(0.0, |route| route.end_time);

                let stationary = collect_stationary(
                    &current,
                    &after,
                    resolution.seat,
                    &resolution.advances,
                    &[None; 3],
                );
                BoxBeat {
                    resolution: resolution.clone(),
                    before_diamonds: current,
                    lead_in,
                    route,
                    runners,
                    stationary,
                    removals: Vec::new(),
                    duration: runner_end.max(route_end),
                    trailing_hold: 0.0,
                }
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

#[derive(Clone, Debug)]
struct PlaybackDisc {
    slot: DiscSlot,
    /// Beat index whose contact clears this surviving disc, or `None` when the
    /// disc remains pending after this playback batch (e.g. other club at joint reveal).
    cleared_by_beat: Option<usize>,
}

#[derive(Clone, Debug)]
struct PlaybackShelf {
    seat: Seat,
    left_x: f32,
    slot_count: usize,
    pennant_pos: Vec3,
    discs: Vec<PlaybackDisc>,
}

fn build_playback_shelves(
    before_field: Option<&FieldView>,
    after_field: &FieldView,
    beats: &[BoxBeat],
) -> Vec<PlaybackShelf> {
    let Some(before) = before_field else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for shelf in shelves::queues(before) {
        let mut retained = Vec::new();
        for disc in &shelf.discs {
            let cleared_by_beat = beats.iter().position(|beat| {
                matches!(
                    beat.resolution.kind,
                    ResolutionKind::Hit { threat } if threat.target == disc.threat.target
                )
            });
            let still_pending = after_field
                .threatened
                .iter()
                .any(|threat| threat.target == disc.threat.target);
            if cleared_by_beat.is_some() || still_pending {
                retained.push(PlaybackDisc {
                    slot: *disc,
                    cleared_by_beat,
                });
            }
        }
        if !retained.is_empty() {
            out.push(PlaybackShelf {
                seat: shelf.seat,
                left_x: shelf.left_x,
                slot_count: shelf.discs.len(),
                pennant_pos: shelf.pennant_pos,
                discs: retained,
            });
        }
    }
    out
}

struct PendingPlay {
    beats: Vec<BoxBeat>,
    shelves: Vec<PlaybackShelf>,
    prior_events: usize,
}

struct PlaySequence {
    beats: Vec<BoxBeat>,
    shelves: Vec<PlaybackShelf>,
    prior_events: usize,
    index: usize,
    elapsed: f32,
    crossed_runs: usize,
    // Identifies the whole sequence, including all of its beats.
    generation: u64,
}

#[derive(Clone, Copy, Debug)]
struct ActiveCue {
    runs: [u16; 2],
    scorer: Seat,
    tally: u16,
    since_crossing: f32,
    settled_age: f32,
    in_motion: bool,
}

impl ActiveCue {
    fn fade_over(self) -> f32 {
        if self.in_motion {
            return 0.0;
        }
        (self.since_crossing - DECAY_HOLD_SECS)
            .min(self.settled_age - SETTLED_MIN_HOLD_SECS)
            .max(0.0)
    }

    fn is_expired(self) -> bool {
        !self.in_motion && self.fade_over() >= DECAY_FADE_SECS
    }

    fn to_score_cue(self) -> ScoreCue {
        let opacity = if self.in_motion {
            1.0
        } else {
            let t = (self.fade_over() / DECAY_FADE_SECS).clamp(0.0, 1.0);
            1.0 - smoothstep(0.0, 1.0, t)
        };
        let highlight = if self.since_crossing <= 0.7 {
            1.0
        } else {
            let t = ((self.since_crossing - 0.7) / 0.5).clamp(0.0, 1.0);
            1.0 - 0.22 * smoothstep(0.0, 1.0, t)
        };
        ScoreCue {
            runs: self.runs,
            scorer: self.scorer,
            tally: self.tally,
            opacity,
            highlight,
        }
    }
}

struct SequenceScoring {
    runs: [u16; 2],
    crossed_runs: usize,
    last_scorer: Option<(Seat, u16)>,
}

fn evaluate_sequence_scoring(beats: &[BoxBeat], index: usize, elapsed: f32) -> SequenceScoring {
    let mut runs = beats.first().map_or([0, 0], |beat| {
        [beat.before_diamonds[0].score, beat.before_diamonds[1].score]
    });
    let mut crossed_runs = 0_usize;
    let mut last_beat: Option<(usize, Seat)> = None;
    let mut tally = 0_u16;
    for (beat_idx, beat) in beats.iter().enumerate() {
        if beat_idx > index {
            break;
        }
        let seat = beat.resolution.seat;
        let side = seat_index(seat);
        for track in &beat.runners {
            if !track.scores() {
                continue;
            }
            let crossed = beat_idx < index || (beat_idx == index && elapsed >= track.finish_time);
            if !crossed {
                continue;
            }
            runs[side] += 1;
            crossed_runs += 1;
            if last_beat == Some((beat_idx, seat)) {
                tally += 1;
            } else {
                last_beat = Some((beat_idx, seat));
                tally = 1;
            }
        }
    }
    SequenceScoring {
        runs,
        crossed_runs,
        last_scorer: last_beat.map(|(_, seat)| (seat, tally)),
    }
}

fn beat_matches_event(beat: &BoxBeat, event: Event) -> bool {
    match (beat.resolution.kind, event) {
        (
            ResolutionKind::StolenBase { card },
            Event::StolenBase {
                seat,
                card: e_card,
                runs,
                ..
            },
        ) => seat == beat.resolution.seat && e_card == card && runs == beat.resolution.runs,
        (
            ResolutionKind::ImmediateHit { card, hit, .. },
            Event::ImmediateHit {
                seat,
                card: e_card,
                hit: e_hit,
                runs,
            },
        ) => {
            seat == beat.resolution.seat
                && e_card == card
                && e_hit == hit
                && runs == beat.resolution.runs
        }
        (
            ResolutionKind::Hit { threat },
            Event::HitResolved {
                seat,
                threat: e_threat,
                runs,
            },
        ) => seat == beat.resolution.seat && e_threat == threat && runs == beat.resolution.runs,
        _ => false,
    }
}

impl PlaySequence {
    fn current(&self) -> Option<(&BoxBeat, f32)> {
        self.beats.get(self.index).map(|beat| (beat, self.elapsed))
    }

    fn disc_visible(&self, disc: &PlaybackDisc) -> bool {
        match disc.cleared_by_beat {
            None => true,
            Some(beat_idx) => {
                self.index < beat_idx
                    || (self.index == beat_idx
                        && self
                            .beats
                            .get(beat_idx)
                            .is_some_and(|beat| self.elapsed < beat.contact_time()))
            }
        }
    }

    fn shelf_visible(&self, shelf: &PlaybackShelf) -> bool {
        shelf.discs.iter().any(|disc| self.disc_visible(disc))
    }
}

#[derive(Resource)]
pub(super) struct Playback {
    revision: u64,
    seen_resolutions: usize,
    committed_events: usize,
    committed_game: Option<u8>,
    committed_diamonds: [Diamond; 2],
    committed_field: Option<FieldView>,
    next_generation: u64,
    sequence: Option<PlaySequence>,
    deferred: Option<PendingPlay>,
    score_cue: Option<ActiveCue>,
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
            committed_events: view.events.len(),
            committed_game: view.standing.map(|s| s.game),
            committed_diamonds,
            committed_field: view.field,
            next_generation: 1,
            sequence: None,
            deferred: None,
            score_cue: None,
        }
    }

    pub(super) fn moving(&self) -> bool {
        self.sequence.is_some()
    }

    pub(super) fn holds_outcome(&self) -> bool {
        self.sequence.is_some() || self.deferred.is_some()
    }

    pub(super) fn visible_scores(&self, field: &FieldView) -> [u16; 2] {
        if let Some(deferred) = &self.deferred
            && let Some(first) = deferred.beats.first()
        {
            return [
                first.before_diamonds[0].score,
                first.before_diamonds[1].score,
            ];
        }
        if let Some(sequence) = &self.sequence {
            return evaluate_sequence_scoring(&sequence.beats, sequence.index, sequence.elapsed)
                .runs;
        }
        [field.diamonds[0].score, field.diamonds[1].score]
    }

    pub(super) fn score_cue(&self) -> Option<ScoreCue> {
        self.score_cue
            .filter(|cue| !cue.is_expired())
            .map(ActiveCue::to_score_cue)
    }

    pub(super) fn visible_event_limit(&self, events: &[Event]) -> usize {
        if let Some(deferred) = &self.deferred {
            return deferred.prior_events.min(events.len());
        }
        let Some(sequence) = &self.sequence else {
            return events.len();
        };
        let mut cursor = sequence.prior_events.min(events.len());
        for (beat_idx, beat) in sequence.beats.iter().enumerate() {
            if beat.resolution.runs == 0 {
                continue;
            }
            let Some(offset) = events[cursor..]
                .iter()
                .position(|&event| beat_matches_event(beat, event))
            else {
                return sequence.prior_events.min(events.len());
            };
            let event_idx = cursor + offset;
            let all_crossed = beat_idx < sequence.index
                || (beat_idx == sequence.index
                    && beat
                        .runners
                        .iter()
                        .filter(|track| track.scores())
                        .all(|track| sequence.elapsed >= track.finish_time));
            if !all_crossed {
                return event_idx;
            }
            cursor = event_idx + 1;
        }
        events.len()
    }

    pub(super) fn title(&self) -> Option<&'static str> {
        self.moving().then_some("Base running")
    }

    pub(super) fn beat_label(&self) -> Option<String> {
        self.sequence
            .as_ref()
            .and_then(|seq| seq.current().map(|(beat, _)| beat.label()))
    }

    #[cfg(test)]
    pub(super) fn current_route(&self) -> Option<&HitRoute> {
        self.sequence
            .as_ref()
            .and_then(PlaySequence::current)
            .and_then(|(beat, _)| beat.route.as_ref())
    }

    #[cfg(test)]
    pub(super) fn has_deferred(&self) -> bool {
        self.deferred.is_some()
    }

    #[cfg(test)]
    pub(super) fn scoring_arrivals(&self) -> Vec<(Seat, f32)> {
        let Some(seq) = &self.sequence else {
            return Vec::new();
        };
        let mut offset = 0.0_f32;
        let mut out = Vec::new();
        for beat in &seq.beats {
            for track in &beat.runners {
                if track.scores() {
                    out.push((beat.resolution.seat, offset + track.finish_time));
                }
            }
            offset += beat.total_duration();
        }
        out
    }

    #[cfg(test)]
    pub(super) fn total_duration(&self) -> f32 {
        self.sequence.as_ref().map_or(0.0, |seq| {
            seq.beats.iter().map(BoxBeat::total_duration).sum()
        })
    }

    #[cfg(test)]
    pub(super) fn start_for_test(&mut self, beats: Vec<BoxBeat>, prior_events: usize) {
        self.start(PendingPlay {
            beats,
            shelves: Vec::new(),
            prior_events,
        });
    }

    pub(super) fn skip(&mut self) {
        self.sequence = None;
        self.deferred = None;
        self.score_cue = None;
    }

    fn start(&mut self, pending: PendingPlay) {
        if pending.beats.is_empty() {
            self.sequence = None;
            return;
        }
        let generation = self.next_generation;
        self.next_generation += 1;
        self.score_cue = None;
        self.sequence = Some(PlaySequence {
            beats: pending.beats,
            shelves: pending.shelves,
            prior_events: pending.prior_events,
            index: 0,
            elapsed: 0.0,
            crossed_runs: 0,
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

#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub(super) enum AnimatedProp {
    Ball,
    Shadow,
    Bat,
    Glove(usize),
}

#[derive(Clone, Copy, Component)]
pub(super) struct AnimatedShelf {
    pub(super) shelf_index: usize,
}

#[derive(Clone, Copy, Component)]
pub(super) struct AnimatedDisc {
    pub(super) shelf_index: usize,
    pub(super) disc_index: usize,
    #[allow(dead_code)] // Inspected in tests to verify exact surviving vs cancelled box identity.
    pub(super) hit_box: HitBox,
}

pub(super) fn click_skip(event: On<PointerClick>, mut playback: ResMut<Playback>) {
    if event.button == PointerButton::Primary {
        playback.skip();
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn advance(
    session: Res<Session>,
    mut playback: ResMut<Playback>,
    shuffle: Option<Res<shuffle::Playback>>,
    press_box_ui: Option<Res<super::press_box::PressBoxUi>>,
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
    let composer_blocking = press_box_ui
        .as_deref()
        .is_some_and(super::press_box::PressBoxUi::blocks_table_keys);
    let skip = (!composer_blocking
        && keys
            .as_deref()
            .is_some_and(|keys| keys.just_pressed(KeyCode::Space)))
        || accessible_skip;
    let shuffle_holding = shuffle
        .as_deref()
        .and_then(shuffle::Playback::pending_draw)
        .is_some();

    if revision != playback.revision {
        let view = session.game.observe(session.seat);
        let prev_revision = playback.revision;
        let prev_seen = playback.seen_resolutions;
        let prev_events = playback.committed_events;
        let prev_game = playback.committed_game;
        let prev_diamonds = playback.committed_diamonds;
        let prev_field = playback.committed_field.clone();
        let next_game = view.standing.map(|s| s.game);

        // Immediately settle any prior motion so a second play never duplicates pins or props.
        playback.skip();

        if let Some(field) = view.field.as_ref() {
            let sequential = prev_revision.checked_add(1) == Some(revision);
            let same_game = prev_field.is_none() || prev_game == next_game;
            if sequential && same_game && field.resolutions.len() > prev_seen {
                let prior_steps = &field.resolutions[..prev_seen];
                let new_steps = &field.resolutions[prev_seen..];
                let game_number = view.standing.map_or(0, |s| s.game);
                let initial_previous = previous_route_from_history(game_number, prior_steps);
                let beats = plan_beats_with_previous(
                    game_number,
                    prev_diamonds,
                    new_steps,
                    initial_previous,
                );
                if !beats.is_empty() {
                    let shelves = build_playback_shelves(prev_field.as_ref(), field, &beats);
                    let pending = PendingPlay {
                        beats,
                        shelves,
                        prior_events: prev_events,
                    };
                    if shuffle_holding {
                        playback.deferred = Some(pending);
                    } else {
                        playback.start(pending);
                    }
                }
            }
            playback.seen_resolutions = field.resolutions.len();
            playback.committed_diamonds = field.diamonds;
            playback.committed_field = Some(field.clone());
        } else {
            playback.seen_resolutions = 0;
            playback.committed_diamonds = [Diamond::default(); 2];
            playback.committed_field = None;
        }
        playback.committed_events = view.events.len();
        playback.committed_game = next_game;
        playback.revision = revision;
        return;
    }

    if skip {
        playback.skip();
        return;
    }

    if !shuffle_holding
        && playback.sequence.is_none()
        && let Some(pending) = playback.deferred.take()
    {
        playback.start(pending);
    }

    let dt = time.delta_secs();
    if let Some(sequence) = &mut playback.sequence {
        sequence.elapsed += dt;
        while let Some(beat) = sequence.beats.get(sequence.index) {
            let total = beat.total_duration();
            if sequence.elapsed < total {
                break;
            }
            sequence.elapsed -= total;
            sequence.index += 1;
        }
        let finished = sequence.index >= sequence.beats.len();
        let scored = evaluate_sequence_scoring(&sequence.beats, sequence.index, sequence.elapsed);
        if scored.crossed_runs > sequence.crossed_runs {
            sequence.crossed_runs = scored.crossed_runs;
            if let Some((scorer, tally)) = scored.last_scorer {
                playback.score_cue = Some(ActiveCue {
                    runs: scored.runs,
                    scorer,
                    tally,
                    since_crossing: 0.0,
                    settled_age: 0.0,
                    in_motion: !finished,
                });
            }
        } else if let Some(cue) = &mut playback.score_cue {
            cue.since_crossing += dt;
            cue.in_motion = !finished;
        }
        if finished {
            playback.sequence = None;
        }
    } else if playback.deferred.is_none()
        && let Some(cue) = &mut playback.score_cue
    {
        cue.in_motion = false;
        cue.since_crossing += dt;
        cue.settled_age += dt;
        if cue.is_expired() {
            playback.score_cue = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    session: Res<Session>,
    interface: Res<Interface>,
    playback: Res<Playback>,
    pins: Option<Res<Pins>>,
    shelves_res: Option<Res<Shelves>>,
    equipment_res: Option<Res<Equipment>>,
    board: Query<&field::Layout>,
    existing_pins: Query<Entity, With<AnimatedPin>>,
    existing_props: Query<Entity, With<AnimatedProp>>,
    existing_shelves: Query<Entity, With<AnimatedShelf>>,
    existing_discs: Query<Entity, With<AnimatedDisc>>,
    mut shown: Local<Option<(u64, usize, Seat)>>,
) {
    let shows_stadium = session.game.has_field()
        && board
            .single()
            .map_or(true, |layout| layout.shows_stadium(&interface));
    let sequence = playback.sequence.as_ref().filter(|_| shows_stadium);
    let key = sequence.map(|seq| (seq.generation, seq.index, session.seat));
    if *shown == key {
        return;
    }
    for entity in &existing_pins {
        commands.entity(entity).despawn();
    }
    for entity in &existing_props {
        commands.entity(entity).despawn();
    }
    for entity in &existing_shelves {
        commands.entity(entity).despawn();
    }
    for entity in &existing_discs {
        commands.entity(entity).despawn();
    }
    *shown = key;

    let Some(sequence) = sequence else {
        return;
    };
    let Some((beat, elapsed)) = sequence.current() else {
        return;
    };
    let pin_scenes = match pins.as_deref() {
        Some(Pins::Ready(scenes)) => Some(scenes),
        _ => None,
    };
    let shelf_assets = match shelves_res.as_deref() {
        Some(Shelves::Ready(assets)) => Some(assets),
        _ => None,
    };
    let equipment_assets = match equipment_res.as_deref() {
        Some(Equipment::Ready(assets)) => Some(assets),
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
            beat.resolution.seat,
            track.advance.runner,
            session.seat,
            AnimatedPin::Runner(index),
            sampled.transform,
            visibility_of(sampled.visible),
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
            visibility_of(visible),
        );
    }

    if let Some(route) = &beat.route {
        spawn_route_props(&mut commands, equipment_assets, route, elapsed);
    }
    spawn_playback_shelves(&mut commands, shelf_assets, sequence);
}

fn visibility_of(visible: bool) -> Visibility {
    if visible {
        Visibility::Visible
    } else {
        Visibility::Hidden
    }
}

fn spawn_route_props(
    commands: &mut Commands,
    assets: Option<&EquipmentAssets>,
    route: &HitRoute,
    elapsed: f32,
) {
    let ball = route.sample_ball(elapsed);
    let mut ball_e = commands.spawn((
        AnimatedProp::Ball,
        ball.transform,
        visibility_of(ball.visible),
        Pickable::IGNORE,
    ));
    if let Some(assets) = assets {
        ball_e.insert(WorldAssetRoot(assets.ball.clone()));
    }

    let mut shadow_e = commands.spawn((
        AnimatedProp::Shadow,
        ball.shadow_transform,
        visibility_of(ball.shadow_visible),
        Pickable::IGNORE,
    ));
    if let Some(assets) = assets {
        shadow_e.insert(WorldAssetRoot(assets.shadow.clone()));
    }

    let bat = route.sample_bat(elapsed);
    let mut bat_e = commands.spawn((
        AnimatedProp::Bat,
        bat.transform,
        visibility_of(bat.visible),
        Pickable::IGNORE,
    ));
    if let Some(assets) = assets {
        bat_e.insert(WorldAssetRoot(assets.bat.clone()));
    }

    for glove_idx in 0..route.gloves.len() {
        let glove = route.sample_glove(glove_idx, elapsed);
        let mut glove_e = commands.spawn((
            AnimatedProp::Glove(glove_idx),
            glove.transform,
            visibility_of(glove.visible),
            Pickable::IGNORE,
        ));
        if let Some(assets) = assets {
            glove_e.insert(WorldAssetRoot(assets.glove.clone()));
        }
    }
}

fn spawn_playback_shelves(
    commands: &mut Commands,
    assets: Option<&ShelfAssets>,
    sequence: &PlaySequence,
) {
    for (shelf_index, shelf) in sequence.shelves.iter().enumerate() {
        let shelf_vis = visibility_of(sequence.shelf_visible(shelf));
        let mut tray = commands.spawn((
            AnimatedShelf { shelf_index },
            Transform::from_xyz(shelf.left_x, 0.0, shelves::SHELF_Z),
            shelf_vis,
            Pickable::IGNORE,
        ));
        if let Some(assets) = assets {
            tray.insert(WorldAssetRoot(assets.shelf(shelf.slot_count)));
        }

        let mut pennant = commands.spawn((
            AnimatedShelf { shelf_index },
            Transform::from_translation(shelf.pennant_pos),
            shelf_vis,
            Pickable::IGNORE,
        ));
        if let Some(assets) = assets {
            pennant.insert(WorldAssetRoot(assets.pennant(shelf.seat)));
        }

        for (disc_index, disc) in shelf.discs.iter().enumerate() {
            let disc_vis = visibility_of(sequence.disc_visible(disc));
            let mut entity = commands.spawn((
                AnimatedDisc {
                    shelf_index,
                    disc_index,
                    hit_box: disc.slot.threat.target,
                },
                Transform::from_translation(disc.slot.world_pos),
                disc_vis,
                Pickable::IGNORE,
            ));
            if let Some(assets) = assets {
                entity.insert(WorldAssetRoot(assets.disc(disc.slot.threat.hit)));
                if disc.slot.repeated
                    && let Some(ordinal) = assets.ordinal(disc.slot.threat.target.number)
                {
                    entity.with_children(|parent| {
                        parent.spawn((
                            Transform::from_translation(shelves::ORDINAL_OFFSET),
                            Visibility::Inherited,
                            WorldAssetRoot(ordinal),
                            Pickable::IGNORE,
                        ));
                    });
                }
            }
        }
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
        let (body, collar) = scenes.appearance(runner.speed, seat, viewer);
        entity.with_children(|pin| {
            pin.spawn((WorldAssetRoot(body), Pickable::IGNORE));
            if let Some(collar) = collar {
                pin.spawn((OwnershipCollar, WorldAssetRoot(collar), Pickable::IGNORE));
            }
        });
    }
}

#[allow(clippy::type_complexity)]
pub(super) fn animate(
    playback: Res<Playback>,
    mut pins: Query<
        (&AnimatedPin, &mut Transform, &mut Visibility),
        (
            Without<AnimatedProp>,
            Without<AnimatedShelf>,
            Without<AnimatedDisc>,
        ),
    >,
    mut props: Query<
        (&AnimatedProp, &mut Transform, &mut Visibility),
        (
            Without<AnimatedPin>,
            Without<AnimatedShelf>,
            Without<AnimatedDisc>,
        ),
    >,
    mut shelves_q: Query<
        (&AnimatedShelf, &mut Visibility),
        (
            Without<AnimatedPin>,
            Without<AnimatedProp>,
            Without<AnimatedDisc>,
        ),
    >,
    mut discs_q: Query<
        (&AnimatedDisc, &mut Visibility),
        (
            Without<AnimatedPin>,
            Without<AnimatedProp>,
            Without<AnimatedShelf>,
        ),
    >,
) {
    let Some(sequence) = playback.sequence.as_ref() else {
        return;
    };
    let Some((beat, elapsed)) = sequence.current() else {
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
                visibility.set_if_neq(visibility_of(sampled.visible));
            }
            AnimatedPin::Removal(index) if index < beat.removals.len() => {
                let (next_tf, visible) = beat.sample_removal(index, elapsed);
                transform.set_if_neq(next_tf);
                visibility.set_if_neq(visibility_of(visible));
            }
            _ => {}
        }
    }
    if let Some(route) = &beat.route {
        let ball = route.sample_ball(elapsed);
        let bat = route.sample_bat(elapsed);
        for (prop, mut transform, mut visibility) in &mut props {
            match *prop {
                AnimatedProp::Ball => {
                    transform.set_if_neq(ball.transform);
                    visibility.set_if_neq(visibility_of(ball.visible));
                }
                AnimatedProp::Shadow => {
                    transform.set_if_neq(ball.shadow_transform);
                    visibility.set_if_neq(visibility_of(ball.shadow_visible));
                }
                AnimatedProp::Bat => {
                    transform.set_if_neq(bat.transform);
                    visibility.set_if_neq(visibility_of(bat.visible));
                }
                AnimatedProp::Glove(index) => {
                    let glove = route.sample_glove(index, elapsed);
                    transform.set_if_neq(glove.transform);
                    visibility.set_if_neq(visibility_of(glove.visible));
                }
            }
        }
    }
    for (shelf, mut visibility) in &mut shelves_q {
        if let Some(data) = sequence.shelves.get(shelf.shelf_index) {
            visibility.set_if_neq(visibility_of(sequence.shelf_visible(data)));
        }
    }
    for (disc, mut visibility) in &mut discs_q {
        if let Some(data) = sequence
            .shelves
            .get(disc.shelf_index)
            .and_then(|shelf| shelf.discs.get(disc.disc_index))
        {
            visibility.set_if_neq(visibility_of(sequence.disc_visible(data)));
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
pub(super) use tests::seed_61_deciding_extra_pair_checkpoint;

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
        let beats = plan_beats(1, before, &[res]);
        assert_eq!(beats.len(), 1);
        let beat = &beats[0];
        assert!(
            (beat.lead_in - hit_route::CONTACT_SECS).abs() < 1e-6,
            "Routed HomeRun must start runners after 0.600 s bat contact"
        );
        // Lead runner (Slow) takes exact uninterrupted 3 * 1.28 = 3.84 s after contact.
        assert!((beat.runners[0].finish_time - (beat.lead_in + 3.0 * SLOW_BASE_SECS)).abs() < 1e-3);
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
        let beats = plan_beats(1, before, &[res]);
        assert_eq!(beats.len(), 1);
        let beat = &beats[0];
        // Lead runner (1B -> 2B) scheduled FIRST, batter (Home -> 1B) SECOND.
        assert_eq!(beat.runners.len(), 2);
        assert_eq!(beat.runners[0].start_station, 1);
        assert_eq!(beat.runners[0].end_station, 2);
        assert_eq!(beat.runners[1].start_station, 0);
        assert_eq!(beat.runners[1].end_station, 1);
        assert!(beat.runners[0].start_time < beat.runners[1].start_time);
        // Unforced 3B runner remains stationary, and a Walk has no bat contact or ball flight!
        assert_eq!(beat.lead_in, 0.0);
        assert!(beat.route.is_none());
        assert_eq!(beat.stationary.len(), 1);
        assert_eq!(beat.stationary[0].base, 2);
        assert_eq!(beat.stationary[0].runner, r3);
        // Timing measured before the runner and route planners shared their result.
        assert_eq!(beat.runners[0].start_time, 0.0);
        assert!((beat.runners[0].finish_time - 1.28).abs() < 1e-4);
        assert!((beat.runners[1].start_time - 0.14).abs() < 1e-4);
        assert!((beat.runners[1].finish_time - 1.18).abs() < 1e-4);
    }

    fn setup_motion_app(game: Game, seat: Seat) -> App {
        let faces = (1_u8..=120).map(|serial| {
            let prefix = if serial <= 60 { "ST" } else { "FA" };
            format!("{prefix}-{serial:03}").parse().unwrap()
        });
        let playback = Playback::new(&game, seat);
        let (mut app, _) = tabletop(game, seat, faces);
        app.insert_resource(playback)
            .insert_resource(Pins::Ready(PinScenes::dummy()))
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
                    status,
                    crate::tabletop::score_ribbon::sync,
                    card_focus::interact,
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

            // Run uninterrupted to completion (~2.7 s with 0.600 s pitch/contact lead-in).
            for _ in 0..35 {
                step_app(&mut app, 0.1);
            }
            assert!(!app.world().resource::<Playback>().moving());
            assert_eq!(
                app.world_mut()
                    .query::<&AnimatedProp>()
                    .iter(app.world())
                    .count(),
                0,
                "Settled board must have zero leftover equipment props"
            );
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

    fn play_serial(game: &mut Game, seat: Seat, serial: u8) {
        let view = game.observe(seat);
        let Some(Decision::PlayCard { hand, .. }) = &view.decision else {
            panic!("expected play");
        };
        let card = hand
            .iter()
            .find(|player| player.card.identity.serial() == serial)
            .unwrap()
            .card;
        game.submit(view.submission(Action::PlayCard { card }))
            .unwrap();
    }

    fn seed_3_after_visitor_opener(path: &std::path::Path) -> Game {
        let mut game = Game::open_game_one(path, Some(3)).unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            game.submit(game.observe(seat).submission(Action::KeepSix))
                .unwrap();
        }
        play_serial(&mut game, Seat::SanFrancisco, 8);
        game
    }

    #[test]
    fn second_committed_play_during_motion_never_duplicates_pins_or_double_applies_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mid-motion.json");
        let mut writer = seed_3_after_visitor_opener(&path);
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

        // Let Play 3's two beats (routed Clutch Double + routed NY Triple) finish completely.
        for _ in 0..160 {
            if !app.world().resource::<Playback>().moving() {
                break;
            }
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
    fn play_interrupting_second_beat_replaces_visible_threat_disc_on_first_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("second-beat-interruption.json");
        let mut writer = seed_3_after_visitor_opener(&path);
        let mut app = setup_motion_app(
            Game::open_game_one(&path, None).unwrap(),
            Seat::SanFrancisco,
        );
        let mut play_and_refresh = |app: &mut App, seat, serial| {
            play_serial(&mut writer, seat, serial);
            assert!(
                app.world_mut()
                    .resource_mut::<Session>()
                    .game
                    .refresh()
                    .unwrap()
            );
            step_app(app, 0.01);
        };
        let visible_discs = |app: &mut App| -> Vec<(Entity, HitBox)> {
            let world = app.world_mut();
            world
                .query::<(Entity, &AnimatedDisc, &Visibility)>()
                .iter(world)
                .filter(|(_, _, visibility)| **visibility == Visibility::Visible)
                .map(|(entity, disc, _)| (entity, disc.hit_box))
                .collect()
        };

        play_and_refresh(&mut app, Seat::NewYork, 60);
        // Interrupt SF's Double with a Clutch Double followed by NY's Triple.
        play_and_refresh(&mut app, Seat::SanFrancisco, 11);
        let first_beat_duration = app
            .world()
            .resource::<Playback>()
            .sequence
            .as_ref()
            .and_then(PlaySequence::current)
            .unwrap()
            .0
            .total_duration();
        step_app(&mut app, first_beat_duration + 0.01);
        let old_discs = visible_discs(&mut app);
        let [(old_entity, old_disc)] = old_discs.as_slice() else {
            panic!("expected only NY's Triple disc, got {old_discs:?}");
        };
        assert_eq!(
            *old_disc,
            HitBox {
                card: Card {
                    identity: "ST-060".parse().unwrap(),
                    instance: 45
                },
                number: 1
            }
        );

        play_and_refresh(&mut app, Seat::NewYork, 48);
        let replacement_discs = visible_discs(&mut app);
        let replacement = HitBox {
            card: Card {
                identity: "ST-011".parse().unwrap(),
                instance: 118,
            },
            number: 1,
        };
        assert_eq!(
            replacement_discs
                .iter()
                .map(|(_, disc)| *disc)
                .collect::<Vec<_>>(),
            [replacement]
        );
        assert!(app.world().get_entity(*old_entity).is_err());

        step_app(&mut app, 0.01);
        assert_eq!(visible_discs(&mut app), replacement_discs);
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

        // Advance past Box 1 (~2.55 s single route + 0.24 s INTER_BOX_GAP) into Beat 1 (Box 3).
        for _ in 0..30 {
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

        // Finish Beat 1 and verify the opponent's settled pins on 1B and 2B.
        for _ in 0..35 {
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
                .query::<&OwnershipCollar>()
                .iter(app.world())
                .count(),
            0,
            "The SF viewer sees both NY pins without an ownership collar"
        );
    }

    #[test]
    fn single_keeps_surviving_disc_until_contact_clears_at_0_600s_reveals_batter_and_plays_props_through_return()
     {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("single-beats.json");
        let game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let mut app = setup_motion_app(game, Seat::SanFrancisco);

        // Cancel Maris's HomeRun (box 2) so his Single (box 1) survives.
        let (box1, box2) = {
            let mut writer = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
            let sf = writer.observe(Seat::SanFrancisco);
            let Some(Decision::Glove { targets }) = sf.decision.clone() else {
                panic!("expected Glove");
            };
            writer
                .submit(sf.submission(Action::CancelHit {
                    target: targets[1].target,
                }))
                .unwrap();
            (targets[0].target, targets[1].target)
        };
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();

        // Advance to t = 0.25 s (mid-pitch, before 0.600 s contact).
        // First step detects the revision jump (elapsed = 0.0); second steps Time by 0.25 s.
        step_app(&mut app, 0.016);
        step_app(&mut app, 0.25);
        assert!(app.world().resource::<Playback>().moving());

        let route = app
            .world()
            .resource::<Playback>()
            .current_route()
            .expect("Surviving Single must attach a HitRoute")
            .clone();

        // Cancelled box 2 is already gone; surviving box 1 stays visible on NY's shelf before contact!
        let discs_before: Vec<(HitBox, Visibility)> = app
            .world_mut()
            .query::<(&AnimatedDisc, &Visibility)>()
            .iter(app.world())
            .map(|(d, v)| (d.hit_box, *v))
            .collect();
        assert_eq!(discs_before.len(), 1);
        assert_eq!(discs_before[0], (box1, Visibility::Visible));
        assert!(!discs_before.iter().any(|(b, _)| *b == box2));

        // Batter Turned pin (Runner(1), start_station = 0) stays hidden before 0.600 s contact.
        let batter_vis_before = app
            .world_mut()
            .query::<(&AnimatedPin, &Visibility)>()
            .iter(app.world())
            .find_map(|(pin, vis)| matches!(pin, AnimatedPin::Runner(1)).then_some(*vis))
            .expect("batter pin spawned");
        assert_eq!(batter_vis_before, Visibility::Hidden);

        // Bat, pitched Ball and ground Shadow are all visible before contact.
        let prop_vis = |app: &mut App, kind: AnimatedProp| -> Visibility {
            app.world_mut()
                .query::<(&AnimatedProp, &Visibility)>()
                .iter(app.world())
                .find_map(|(p, v)| (*p == kind).then_some(*v))
                .expect("prop spawned")
        };
        assert_eq!(prop_vis(&mut app, AnimatedProp::Bat), Visibility::Visible);
        assert_eq!(prop_vis(&mut app, AnimatedProp::Ball), Visibility::Visible);
        assert_eq!(
            prop_vis(&mut app, AnimatedProp::Shadow),
            Visibility::Visible
        );

        // Step past 0.600 s contact (to t = 0.63 s): surviving disc clears & batter reveals!
        step_app(&mut app, 0.38);
        let disc_after_contact = app
            .world_mut()
            .query::<(&AnimatedDisc, &Visibility)>()
            .iter(app.world())
            .find_map(|(d, v)| (d.hit_box == box1).then_some(*v))
            .expect("surviving disc entity");
        assert_eq!(
            disc_after_contact,
            Visibility::Hidden,
            "Surviving disc must clear at 0.600 s contact"
        );
        let batter_vis_after = app
            .world_mut()
            .query::<(&AnimatedPin, &Visibility)>()
            .iter(app.world())
            .find_map(|(pin, vis)| matches!(pin, AnimatedPin::Runner(1)).then_some(*vis))
            .expect("batter pin spawned");
        assert_eq!(
            batter_vis_after,
            Visibility::Visible,
            "Batter Turned pin must reveal at contact"
        );

        // Advance into glove pocket occlusion window (~pickup_time + 0.05 s):
        // fielding glove is visible and ball is briefly occluded inside its pocket!
        let pickup_t = route.pickup_time.expect("single has pickup");
        let target_occ = pickup_t + hit_route::POCKET_HOLD_SECS * 0.5;
        step_app(&mut app, target_occ - 0.63);
        assert_eq!(
            prop_vis(&mut app, AnimatedProp::Glove(0)),
            Visibility::Visible
        );
        assert_eq!(
            prop_vis(&mut app, AnimatedProp::Ball),
            Visibility::Hidden,
            "Ball must be occluded inside recessed glove pocket"
        );

        // Advance into the return throw (past occlusion), then press Space (Skip) mid-return!
        step_app(&mut app, hit_route::POCKET_HOLD_SECS + 0.12);
        assert_eq!(
            prop_vis(&mut app, AnimatedProp::Ball),
            Visibility::Visible,
            "Ball must reappear for the return throw from the pickup pocket"
        );
        assert_eq!(
            prop_vis(&mut app, AnimatedProp::Shadow),
            Visibility::Visible
        );

        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        step_app(&mut app, 0.016);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::Space);

        assert!(!app.world().resource::<Playback>().moving());
        assert_eq!(
            app.world_mut()
                .query::<&AnimatedProp>()
                .iter(app.world())
                .count(),
            0,
            "Skip mid-return must despawn every equipment prop and shadow"
        );
        assert_eq!(
            app.world_mut()
                .query::<&AnimatedDisc>()
                .iter(app.world())
                .count(),
            0
        );
        assert_eq!(settled_pins(&mut app).len(), 1);
    }

    #[test]
    fn both_seats_replay_identical_single_route_without_touching_card_rng() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seat-parity.json");
        let sf_game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let ny_game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let mut sf_app = setup_motion_app(sf_game, Seat::SanFrancisco);
        let mut ny_app = setup_motion_app(ny_game, Seat::NewYork);

        {
            let mut writer = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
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
        let save_after_commit = std::fs::read(&path).unwrap();

        for app in [&mut sf_app, &mut ny_app] {
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .refresh()
                .unwrap();
            step_app(app, 0.016);
            step_app(app, 0.25);
        }

        let sf_route = sf_app
            .world()
            .resource::<Playback>()
            .current_route()
            .cloned()
            .expect("SF single route");
        let ny_route = ny_app
            .world()
            .resource::<Playback>()
            .current_route()
            .cloned()
            .expect("NY single route");
        assert_eq!(
            sf_route, ny_route,
            "Both seats must replay the exact same single route for the same public occurrence"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            save_after_commit,
            "Presentation-only route RNG must never touch authoritative save or card RNG"
        );
    }

    #[test]
    fn cancelled_lone_threat_plays_no_pitch_bat_ball_or_runner() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lone-cancel.json");
        // Find a legal opening pair where SF threatens one Single and NY cancels it cleanly.
        let mut chosen = None;
        'seeds: for seed in 1_u64..40 {
            let probe_path = dir.path().join(format!("probe-{seed}.json"));
            let mut g = Game::open_game_one(&probe_path, Some(seed)).unwrap();
            for seat in [Seat::SanFrancisco, Seat::NewYork] {
                g.submit(g.observe(seat).submission(Action::KeepSix))
                    .unwrap();
            }
            let sf_view = g.observe(Seat::SanFrancisco);
            let Some(Decision::PlayCard { hand: sf_hand, .. }) = sf_view.decision.clone() else {
                continue;
            };
            let Some(sf_card) = sf_hand
                .iter()
                .find(|p| p.threatened_hits == ["Single"])
                .map(|p| p.card)
            else {
                continue;
            };
            g.submit(sf_view.submission(Action::PlayCard { card: sf_card }))
                .unwrap();
            let ny_view = g.observe(Seat::NewYork);
            let Some(Decision::PlayCard { hand: ny_hand, .. }) = ny_view.decision.clone() else {
                continue;
            };
            for cand in ny_hand {
                let test_path = dir
                    .path()
                    .join(format!("try-{seed}-{}.json", cand.card.instance));
                std::fs::copy(&probe_path, &test_path).unwrap();
                let mut check_g = Game::open_game_one(&test_path, Some(seed)).unwrap();
                let before_res = check_g
                    .observe(Seat::SanFrancisco)
                    .field
                    .unwrap()
                    .resolutions
                    .len();
                let before_ev = check_g.observe(Seat::SanFrancisco).events.len();
                if check_g
                    .submit(
                        check_g
                            .observe(Seat::NewYork)
                            .submission(Action::PlayCard { card: cand.card }),
                    )
                    .is_ok()
                {
                    let after = check_g.observe(Seat::SanFrancisco);
                    let after_res = after.field.as_ref().unwrap().resolutions.len();
                    let cancelled = after.events[before_ev..].iter().any(|ev| {
                        matches!(
                            ev,
                            baseball_highlights_unfolded::Event::GloveCancelled { .. }
                                | baseball_highlights_unfolded::Event::FastballCancelled { .. }
                        )
                    });
                    if cancelled && after_res == before_res {
                        chosen = Some((seed, sf_card, cand.card));
                        break 'seeds;
                    }
                }
            }
        }
        let (seed, sf_card, ny_card) =
            chosen.expect("expected a legal opening pair that cancels a lone Single");

        let mut writer = Game::open_game_one(&path, Some(seed)).unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            writer
                .submit(writer.observe(seat).submission(Action::KeepSix))
                .unwrap();
        }
        let sf_v = writer.observe(Seat::SanFrancisco);
        writer
            .submit(sf_v.submission(Action::PlayCard { card: sf_card }))
            .unwrap();

        let observer_game = Game::open_game_one(&path, Some(seed)).unwrap();
        let mut app = setup_motion_app(observer_game, Seat::SanFrancisco);

        // NY cancels SF's lone threatened single with zero surviving hits!
        let ny_v = writer.observe(Seat::NewYork);
        writer
            .submit(ny_v.submission(Action::PlayCard { card: ny_card }))
            .unwrap();
        app.world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        step_app(&mut app, 0.016);
        step_app(&mut app, 0.25);

        assert!(
            !app.world().resource::<Playback>().moving(),
            "Cancelled lone hit must not animate pitch, bat swing, ball flight, or batter"
        );
        assert_eq!(
            app.world_mut()
                .query::<&AnimatedProp>()
                .iter(app.world())
                .count(),
            0
        );
        assert_eq!(
            app.world_mut()
                .query::<&AnimatedPin>()
                .iter(app.world())
                .count(),
            0
        );
        assert_eq!(settled_pins(&mut app).len(), 0);
    }

    #[test]
    fn wiffle_equal_single_boxes_vary_across_occurrences_and_match_across_seats_skip_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wiffle-variety.json");
        let sf_game = Game::open_glove_review(&path, GloveReview::Rulebook).unwrap();
        let ny_game = Game::open_glove_review(&path, GloveReview::Rulebook).unwrap();
        let mut sf_app = setup_motion_app(sf_game, Seat::SanFrancisco);
        let mut ny_app = setup_motion_app(ny_game, Seat::NewYork);

        // Cancel Wiffle box 2 so equal single boxes 1 and 3 resolve sequentially in one commit.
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
        let save_after_commit = std::fs::read(&path).unwrap();

        for app in [&mut sf_app, &mut ny_app] {
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .refresh()
                .unwrap();
            step_app(app, 0.016);
        }

        let sf_routes: Vec<HitRoute> = sf_app
            .world()
            .resource::<Playback>()
            .sequence
            .as_ref()
            .expect("SF Wiffle sequence")
            .beats
            .iter()
            .map(|beat| beat.route.clone().expect("single route"))
            .collect();
        let ny_routes: Vec<HitRoute> = ny_app
            .world()
            .resource::<Playback>()
            .sequence
            .as_ref()
            .expect("NY Wiffle sequence")
            .beats
            .iter()
            .map(|beat| beat.route.clone().expect("single route"))
            .collect();
        assert_eq!(sf_routes.len(), 2);
        assert_eq!(
            sf_routes, ny_routes,
            "Both seats must replay identical routes across multi-box equal singles"
        );
        assert_ne!(
            sf_routes[0], sf_routes[1],
            "Successive equal single boxes must produce distinct trajectories"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            save_after_commit,
            "Single route sampling must never modify authoritative save or card RNG"
        );

        // Now verify cross-commit history parity: splitting a sequence of resolutions
        // across separate commits (as happens after Skip or mid-game reopen) must yield
        // the exact same routes as planning the sequence from the beginning.
        let wiffle = make_runner("FA-096", 1, RunnerSpeed::Slow);
        let mk_single = |occ: u32, box_num: u8| PlayResolution {
            occurrence: occ,
            seat: Seat::NewYork,
            kind: ResolutionKind::Hit {
                threat: Threat {
                    target: HitBox {
                        card: wiffle.card,
                        number: box_num,
                    },
                    hit: Hit::Single,
                    batter: wiffle,
                },
            },
            advances: vec![RunnerAdvance {
                runner: wiffle,
                from_base: None,
                to_base: Some(1),
            }],
            removed: [None; 3],
            runs: 0,
            diamonds: [Diamond::default(); 2],
        };
        let mut walk = mk_single(2, 1);
        walk.kind = ResolutionKind::ImmediateHit {
            card: wiffle.card,
            hit: Hit::Walk,
            clutch: false,
        };
        let history = vec![mk_single(1, 1), walk, mk_single(3, 2), mk_single(4, 3)];

        let continuous = plan_beats_with_previous(2, [Diamond::default(); 2], &history, None);
        // Simulate a seat that reopened at index 2 (after occurrence 1 + walk) and now plans [2..].
        let prior = previous_route_from_history(2, &history[..2]);
        assert!(
            prior.is_some(),
            "Walk between singles must preserve the prior batted-ball route for repeat avoidance"
        );
        let resumed = plan_beats_with_previous(2, [Diamond::default(); 2], &history[2..], prior);

        assert_eq!(resumed.len(), 2);
        assert_eq!(
            resumed[0].route, continuous[2].route,
            "Reopened/skipped seat must plan the exact same route as a continuous viewer"
        );
        assert_eq!(resumed[1].route, continuous[3].route);
        assert_ne!(continuous[0].route, continuous[2].route);
        assert_ne!(continuous[2].route, continuous[3].route);
    }

    #[test]
    fn triple_replays_live_chase_and_cutoff_relay_identically_across_seats_skip_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let seed = 3;
        let path = dir.path().join("triple-live.json");
        let mut writer = seed_3_after_visitor_opener(&path);
        play_serial(&mut writer, Seat::NewYork, 60);

        let sf_game = Game::open_game_one(&path, Some(seed)).unwrap();
        let ny_game = Game::open_game_one(&path, Some(seed)).unwrap();
        let mut sf_app = setup_motion_app(sf_game, Seat::SanFrancisco);
        let mut ny_app = setup_motion_app(ny_game, Seat::NewYork);

        // SF commits the reply that resolves NY's Triple!
        play_serial(&mut writer, Seat::SanFrancisco, 11);
        let save_after_commit = std::fs::read(&path).unwrap();

        for app in [&mut sf_app, &mut ny_app] {
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .refresh()
                .unwrap();
            step_app(app, 0.016);
            // The Clutch Double plays before the Triple in this seed.
            let first_beat_remaining = {
                let playback = app.world().resource::<Playback>();
                let (beat, elapsed) = playback.sequence.as_ref().unwrap().current().unwrap();
                beat.total_duration() - elapsed
            };
            step_app(app, first_beat_remaining + 0.001);
        }

        let sf_route = sf_app
            .world()
            .resource::<Playback>()
            .current_route()
            .cloned()
            .expect("SF triple route");
        let ny_route = ny_app
            .world()
            .resource::<Playback>()
            .current_route()
            .cloned()
            .expect("NY triple route");
        assert_eq!(
            sf_route, ny_route,
            "Both seats must replay the exact same triple route and cutoff relay"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            save_after_commit,
            "Triple presentation RNG must never modify authoritative save or card RNG"
        );

        let prop_vis = |app: &mut App, kind: AnimatedProp| -> Visibility {
            app.world_mut()
                .query::<(&AnimatedProp, &Visibility)>()
                .iter(app.world())
                .find_map(|(p, v)| (*p == kind).then_some(*v))
                .unwrap_or_else(|| panic!("expected prop {kind:?} to be spawned"))
        };

        // Step into live chase (between first bounce/carom and outfielder pickup): ball is visible!
        let first_t = sf_route.first_bounce_time.unwrap();
        let pickup_t = sf_route.pickup_time.unwrap();
        let chase_t = 0.5 * (first_t + pickup_t);
        step_app(&mut sf_app, chase_t);
        assert_eq!(
            prop_vis(&mut sf_app, AnimatedProp::Ball),
            Visibility::Visible,
            "Ball must remain live and visible during the outfield chase before pickup"
        );

        // Step into outfielder pocket occlusion -> Glove(0) visible, Ball occluded.
        let occ0_t = pickup_t + hit_route::POCKET_HOLD_SECS * 0.5;
        step_app(&mut sf_app, occ0_t - chase_t);
        assert_eq!(
            prop_vis(&mut sf_app, AnimatedProp::Glove(0)),
            Visibility::Visible
        );
        assert_eq!(
            prop_vis(&mut sf_app, AnimatedProp::Ball),
            Visibility::Hidden,
            "Ball must occlude briefly in the outfielder's glove pocket"
        );

        // Step into cutoff pocket occlusion -> Glove(1) visible, Ball occluded.
        let throws: Vec<_> = sf_route
            .legs
            .iter()
            .filter(|l| l.kind == hit_route::LegKind::Throw)
            .collect();
        assert_eq!(throws.len(), 2);
        let (beat, _) = sf_app
            .world()
            .resource::<Playback>()
            .sequence
            .as_ref()
            .unwrap()
            .current()
            .unwrap();
        let batter = beat.runners.iter().find(|r| r.start_station == 0).unwrap();
        assert_eq!(batter.advance.runner.card.identity.serial(), 60);
        assert_eq!(batter.advance.runner.card.instance, 45);
        assert_eq!(sf_route.family, "Corner carom");
        assert!((batter.finish_time - 3.7200).abs() < 1e-4);
        assert!((throws[1].end_time() - 4.0659).abs() < 1e-4);
        let occ1_t = throws[0].end_time() + hit_route::POCKET_HOLD_SECS * 0.5;
        step_app(&mut sf_app, occ1_t - occ0_t);
        assert_eq!(
            prop_vis(&mut sf_app, AnimatedProp::Glove(1)),
            Visibility::Visible
        );
        assert_eq!(
            prop_vis(&mut sf_app, AnimatedProp::Ball),
            Visibility::Hidden,
            "Ball must occlude briefly in the cutoff relay glove pocket"
        );

        // Step into the final relay throw toward 3B, then press Space (Skip) mid-relay!
        let relay_mid_t = throws[1].start_time + throws[1].duration * 0.4;
        step_app(&mut sf_app, relay_mid_t - occ1_t);
        assert_eq!(
            prop_vis(&mut sf_app, AnimatedProp::Ball),
            Visibility::Visible,
            "Ball must be visible in flight during the cutoff-to-3B relay throw"
        );

        sf_app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        step_app(&mut sf_app, 0.016);
        sf_app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::Space);

        assert!(!sf_app.world().resource::<Playback>().moving());
        assert_eq!(
            sf_app
                .world_mut()
                .query::<&AnimatedProp>()
                .iter(sf_app.world())
                .count(),
            0,
            "Skip mid-relay must despawn all gloves, ball, bat, and shadow"
        );

        // Compare settled pins after Skip against a freshly reopened Game!
        let reopened_game = Game::open_game_one(&path, Some(seed)).unwrap();
        let mut reopened_app = setup_motion_app(reopened_game, Seat::SanFrancisco);
        step_app(&mut reopened_app, 0.016);
        let skipped_pins = settled_pins(&mut sf_app);
        let reopened_pins = settled_pins(&mut reopened_app);
        assert_eq!(skipped_pins, reopened_pins);
        assert!(
            skipped_pins
                .iter()
                .any(|&(seat, base, _, _)| seat == Seat::NewYork && base == 2),
            "Settled board must place NY's triple batter on third base: {skipped_pins:?}"
        );

        // Verify consecutive triple occurrences vary and match across Skip/reopen history.
        let slow_batter = make_runner("ST-060", 1, RunnerSpeed::Slow);
        let mk_triple = |occ: u32| PlayResolution {
            occurrence: occ,
            seat: Seat::NewYork,
            kind: ResolutionKind::Hit {
                threat: Threat {
                    target: HitBox {
                        card: slow_batter.card,
                        number: 1,
                    },
                    hit: baseball_highlights_unfolded::Hit::Triple,
                    batter: slow_batter,
                },
            },
            advances: vec![RunnerAdvance {
                runner: slow_batter,
                from_base: None,
                to_base: Some(3),
            }],
            removed: [None; 3],
            runs: 0,
            diamonds: [Diamond::default(); 2],
        };
        let history = vec![mk_triple(1), mk_triple(2), mk_triple(3)];
        let continuous = plan_beats_with_previous(2, [Diamond::default(); 2], &history, None);
        let prior = previous_route_from_history(2, &history[..1]);
        let resumed = plan_beats_with_previous(2, [Diamond::default(); 2], &history[1..], prior);
        assert_eq!(resumed[0].route, continuous[1].route);
        assert_eq!(resumed[1].route, continuous[2].route);
        assert_ne!(continuous[0].route, continuous[1].route);
        assert_ne!(continuous[1].route, continuous[2].route);
    }

    #[test]
    fn committed_double_replays_identically_across_seats_varies_across_occurrences_and_settles_via_skip_or_reopen()
     {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("double-parity.json");
        let mut writer = Game::open_game_one(&path, Some(3)).unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            writer
                .submit(writer.observe(seat).submission(Action::KeepSix))
                .unwrap();
        }
        let play_serial = |g: &mut Game, seat: Seat, serial: u8| {
            let v = g.observe(seat);
            let Some(Decision::PlayCard { hand, .. }) = &v.decision else {
                panic!("expected PlayCard");
            };
            let card = hand
                .iter()
                .find(|p| p.card.identity.serial() == serial)
                .unwrap()
                .card;
            g.submit(v.submission(Action::PlayCard { card })).unwrap();
        };

        // Play 1: SF plays card 8 (Double threat).
        play_serial(&mut writer, Seat::SanFrancisco, 8);
        let pre_resolve_bytes = std::fs::read(&path).unwrap();

        let sf_game = Game::open_game_one(&path, Some(3)).unwrap();
        let ny_game = Game::open_game_one(&path, Some(3)).unwrap();
        let mut sf_app = setup_motion_app(sf_game, Seat::SanFrancisco);
        let mut ny_app = setup_motion_app(ny_game, Seat::NewYork);

        // Play 2: NY plays card 60 -> resolves SF's Double!
        play_serial(&mut writer, Seat::NewYork, 60);
        let save_after_double = std::fs::read(&path).unwrap();

        for app in [&mut sf_app, &mut ny_app] {
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .refresh()
                .unwrap();
            step_app(app, 0.016);
            step_app(app, 0.25);
        }

        let sf_route = sf_app
            .world()
            .resource::<Playback>()
            .current_route()
            .cloned()
            .expect("Committed Double must attach a HitRoute");
        let ny_route = ny_app
            .world()
            .resource::<Playback>()
            .current_route()
            .cloned()
            .expect("Opponent seat must attach the same Double HitRoute");
        assert_eq!(
            sf_route, ny_route,
            "Both seats must replay the exact same Double route"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            save_after_double,
            "Double route sampling must never touch authoritative save or card RNG"
        );

        // Surviving Double disc stays visible before 0.600 s contact, then clears at contact.
        let disc_before = sf_app
            .world_mut()
            .query::<(&AnimatedDisc, &Visibility)>()
            .iter(sf_app.world())
            .next()
            .map(|(_, v)| *v)
            .expect("Surviving Double disc spawned");
        assert_eq!(disc_before, Visibility::Visible);

        step_app(&mut sf_app, 0.40);
        let disc_after = sf_app
            .world_mut()
            .query::<(&AnimatedDisc, &Visibility)>()
            .iter(sf_app.world())
            .next()
            .map(|(_, v)| *v)
            .expect("Surviving Double disc entity");
        assert_eq!(disc_after, Visibility::Hidden);

        // Finish uninterrupted playback on SF seat.
        for _ in 0..45 {
            step_app(&mut sf_app, 0.1);
        }
        assert!(!sf_app.world().resource::<Playback>().moving());
        let uninterrupted_pins = settled_pins(&mut sf_app);
        let uninterrupted_obs = sf_app
            .world()
            .resource::<Session>()
            .game
            .observe(Seat::SanFrancisco);
        assert_eq!(uninterrupted_pins.len(), 1);
        assert_eq!(uninterrupted_pins[0].1, 1); // SF batter settled on 2B

        // Skip mid-motion on a fresh copy from pre-resolution state -> exact same decision & pins.
        let skip_path = dir.path().join("double-skip.json");
        std::fs::write(&skip_path, &pre_resolve_bytes).unwrap();
        let mut skip_app = setup_motion_app(
            Game::open_game_one(&skip_path, Some(3)).unwrap(),
            Seat::SanFrancisco,
        );
        let mut skip_writer = Game::open_game_one(&skip_path, Some(3)).unwrap();
        play_serial(&mut skip_writer, Seat::NewYork, 60);
        skip_app
            .world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        step_app(&mut skip_app, 0.016);
        step_app(&mut skip_app, 0.35);
        assert!(skip_app.world().resource::<Playback>().moving());
        skip_app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Space);
        step_app(&mut skip_app, 0.016);
        skip_app
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::Space);
        assert!(!skip_app.world().resource::<Playback>().moving());
        assert_eq!(settled_pins(&mut skip_app), uninterrupted_pins);
        assert_eq!(
            skip_app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco),
            uninterrupted_obs
        );

        // Same-build reopen lands identically with zero motion.
        let mut reopen_app = setup_motion_app(
            Game::open_game_one(&path, Some(3)).unwrap(),
            Seat::SanFrancisco,
        );
        assert!(!reopen_app.world().resource::<Playback>().moving());
        assert_eq!(settled_pins(&mut reopen_app), uninterrupted_pins);
        assert_eq!(
            reopen_app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco),
            uninterrupted_obs
        );

        // Play 3 commits a second Double (SF 11 Clutch Double) -> distinct occurrence sample!
        play_serial(&mut writer, Seat::SanFrancisco, 11);
        sf_app
            .world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        step_app(&mut sf_app, 0.016);
        step_app(&mut sf_app, 0.20);
        let second_double = sf_app
            .world()
            .resource::<Playback>()
            .current_route()
            .cloned()
            .expect("Second committed Double must attach a HitRoute");
        assert_ne!(
            sf_route.bearing_deg, second_double.bearing_deg,
            "Distinct Double occurrences should produce distinct route samples"
        );
    }

    #[test]
    fn double_ecs_props_distinguish_below_cap_wall_carom_from_bounce_into_seats_award() {
        let batter = make_runner("FA-065", 1, RunnerSpeed::Slow);
        let before = [Diamond::default(); 2];
        let mut after = [Diamond::default(); 2];
        after[0].bases[1] = Some(batter);

        let make_double = |occurrence: u32| PlayResolution {
            occurrence,
            seat: Seat::SanFrancisco,
            kind: ResolutionKind::Hit {
                threat: Threat {
                    target: HitBox {
                        card: batter.card,
                        number: 1,
                    },
                    hit: Hit::Double,
                    batter,
                },
            },
            advances: vec![RunnerAdvance {
                runner: batter,
                from_base: None,
                to_base: Some(2),
            }],
            removed: [None; 3],
            runs: 0,
            diamonds: after,
        };

        let find_family = |family: &str| {
            (1_u32..=2000)
                .find_map(|occ| {
                    let res = make_double(occ);
                    let route = hit_route::plan_route(RouteContext {
                        game_number: 1,
                        resolution: &res,
                        before_diamonds: &before,
                    })?;
                    (route.family == family).then_some(res)
                })
                .unwrap_or_else(|| panic!("Expected family {family} within 2000 occurrences"))
        };

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("double-props.json");
        let prop_vis = |app: &mut App, kind: AnimatedProp| -> Option<Visibility> {
            app.world_mut()
                .query::<(&AnimatedProp, &Visibility)>()
                .iter(app.world())
                .find_map(|(p, v)| (*p == kind).then_some(*v))
        };

        // 1. Bounce into the seats: ZERO gloves, ball clears above WALL_CAP_FT then fades hidden.
        let bounce_res = find_family("Bounce into the seats");
        let bounce_beats = plan_beats(1, before, &[bounce_res]);
        let bounce_route = bounce_beats[0].route.clone().unwrap();
        let mut app_bounce = setup_motion_app(
            Game::open_game_one(&path, Some(3)).unwrap(),
            Seat::SanFrancisco,
        );
        app_bounce
            .world_mut()
            .resource_mut::<Playback>()
            .start(PendingPlay {
                beats: bounce_beats,
                shelves: Vec::new(),
                prior_events: 0,
            });
        step_app(&mut app_bounce, 0.01);
        let glove_count = app_bounce
            .world_mut()
            .query::<&AnimatedProp>()
            .iter(app_bounce.world())
            .filter(|p| matches!(p, AnimatedProp::Glove(_)))
            .count();
        assert_eq!(
            glove_count, 0,
            "Bounce into the seats must spawn zero fielding gloves"
        );

        let wall_exit_t = bounce_route.legs[1].end_time();
        step_app(&mut app_bounce, wall_exit_t - 0.01);
        let (ball_tf, ball_vis) = app_bounce
            .world_mut()
            .query::<(&AnimatedProp, &Transform, &Visibility)>()
            .iter(app_bounce.world())
            .find_map(|(p, tf, vis)| (*p == AnimatedProp::Ball).then_some((*tf, *vis)))
            .expect("Ball entity spawned");
        assert_eq!(ball_vis, Visibility::Visible);
        assert!(
            ball_tf.translation.y
                > hit_route::geometry::WALL_CAP_FT * hit_route::geometry::FEET_TO_METERS,
            "Bounce-out ball must be visibly above WALL_CAP_FT at wall crossing"
        );
        let (_, fade_end) = bounce_route.fence_fade.unwrap();
        step_app(&mut app_bounce, fade_end - wall_exit_t + 0.05);
        assert_eq!(
            prop_vis(&mut app_bounce, AnimatedProp::Ball),
            Some(Visibility::Hidden),
            "Bounce-out ball must fade out hidden beyond the wall"
        );

        // 2. Off the wall: 2 gloves, below-cap wall contact, carom inward, pocket occlusion & return!
        let wall_res = find_family("Off the wall");
        let wall_beats = plan_beats(1, before, &[wall_res]);
        let wall_route = wall_beats[0].route.clone().unwrap();
        let mut app_wall = setup_motion_app(
            Game::open_game_one(&path, Some(3)).unwrap(),
            Seat::SanFrancisco,
        );
        app_wall
            .world_mut()
            .resource_mut::<Playback>()
            .start(PendingPlay {
                beats: wall_beats,
                shelves: Vec::new(),
                prior_events: 0,
            });
        let wall_t = wall_route.first_bounce_time.unwrap();
        step_app(&mut app_wall, wall_t);
        let wall_gloves = app_wall
            .world_mut()
            .query::<&AnimatedProp>()
            .iter(app_wall.world())
            .filter(|p| matches!(p, AnimatedProp::Glove(_)))
            .count();
        assert_eq!(
            wall_gloves, 2,
            "Off the wall must spawn primary + cutoff gloves"
        );
        let wall_ball_y = app_wall
            .world_mut()
            .query::<(&AnimatedProp, &Transform)>()
            .iter(app_wall.world())
            .find_map(|(p, tf)| (*p == AnimatedProp::Ball).then_some(tf.translation.y))
            .expect("Ball entity spawned");
        assert!(
            wall_ball_y < hit_route::geometry::WALL_CAP_FT * hit_route::geometry::FEET_TO_METERS,
            "Off the wall ball must strike strictly below WALL_CAP_FT"
        );

        let pickup_t = wall_route.pickup_time.unwrap();
        let occ_t = pickup_t + hit_route::POCKET_HOLD_SECS * 0.5;
        step_app(&mut app_wall, occ_t - wall_t);
        assert_eq!(
            prop_vis(&mut app_wall, AnimatedProp::Glove(0)),
            Some(Visibility::Visible)
        );
        assert_eq!(
            prop_vis(&mut app_wall, AnimatedProp::Ball),
            Some(Visibility::Hidden),
            "Ball must occlude inside primary glove pocket after wall carom"
        );
        step_app(&mut app_wall, hit_route::POCKET_HOLD_SECS + 0.08);
        assert_eq!(
            prop_vis(&mut app_wall, AnimatedProp::Ball),
            Some(Visibility::Visible),
            "Ball must reappear from pocket on return throw"
        );
    }

    #[test]
    fn homer_ecs_props_render_wall_clearance_foul_pole_carom_and_inside_the_park_relay() {
        let batter = make_runner("FA-082", 1, RunnerSpeed::Fast);
        let before = [Diamond::default(); 2];
        let mut after = [Diamond::default(); 2];
        after[0].score = 1;
        let make_hr = |occ: u32| PlayResolution {
            occurrence: occ,
            seat: Seat::SanFrancisco,
            kind: ResolutionKind::Hit {
                threat: Threat {
                    target: HitBox {
                        card: batter.card,
                        number: 1,
                    },
                    hit: Hit::HomeRun,
                    batter,
                },
            },
            advances: vec![RunnerAdvance {
                runner: batter,
                from_base: None,
                to_base: None,
            }],
            removed: [None; 3],
            runs: 1,
            diamonds: after,
        };

        let find_family = |family: &str| {
            (1_u32..=3000)
                .find_map(|occ| {
                    let res = make_hr(occ);
                    let route = hit_route::plan_route(RouteContext {
                        game_number: 1,
                        resolution: &res,
                        before_diamonds: &before,
                    })?;
                    (route.family == family).then_some(res)
                })
                .unwrap_or_else(|| panic!("Expected homer family '{family}' within 3000 draws"))
        };

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("homer-props.json");
        let prop_vis = |app: &mut App, kind: AnimatedProp| -> Option<Visibility> {
            app.world_mut()
                .query::<(&AnimatedProp, &Visibility)>()
                .iter(app.world())
                .find_map(|(p, v)| (*p == kind).then_some(*v))
        };
        let prop_tf_vis = |app: &mut App, kind: AnimatedProp| -> Option<(Transform, Visibility)> {
            app.world_mut()
                .query::<(&AnimatedProp, &Transform, &Visibility)>()
                .iter(app.world())
                .find_map(|(p, tf, vis)| (*p == kind).then_some((*tf, *vis)))
        };

        // 1. Just over the wall: 0 gloves, visible at full scale above WALL_CAP_FT at wall_t, then fades hidden.
        let scrape_beats = plan_beats(1, before, &[find_family("Just over the wall")]);
        let scrape_route = scrape_beats[0].route.clone().unwrap();
        let mut app_scrape = setup_motion_app(
            Game::open_game_one(&path, Some(3)).unwrap(),
            Seat::SanFrancisco,
        );
        app_scrape
            .world_mut()
            .resource_mut::<Playback>()
            .start(PendingPlay {
                beats: scrape_beats,
                shelves: Vec::new(),
                prior_events: 0,
            });
        step_app(&mut app_scrape, 0.01);
        assert_eq!(
            app_scrape
                .world_mut()
                .query::<&AnimatedProp>()
                .iter(app_scrape.world())
                .filter(|p| matches!(p, AnimatedProp::Glove(_)))
                .count(),
            0
        );
        let wall_t = scrape_route.legs[0].end_time();
        step_app(&mut app_scrape, wall_t - 0.01);
        let (ball_tf, ball_vis) = prop_tf_vis(&mut app_scrape, AnimatedProp::Ball).unwrap();
        assert_eq!(ball_vis, Visibility::Visible);
        assert!((ball_tf.scale.x - 1.0).abs() < 1e-4);
        assert!(
            ball_tf.translation.y
                > hit_route::geometry::WALL_CAP_FT * hit_route::geometry::FEET_TO_METERS
        );
        let (_, fade_end) = scrape_route.fence_fade.unwrap();
        step_app(&mut app_scrape, fade_end - wall_t + 0.05);
        assert_eq!(
            prop_vis(&mut app_scrape, AnimatedProp::Ball),
            Some(Visibility::Hidden)
        );

        // 2. Off the foul pole: 0 gloves, visible strictly between WALL_CAP_FT and POLE_HEIGHT_FT, then fades hidden.
        let pole_beats = plan_beats(1, before, &[find_family("Off the foul pole")]);
        let pole_route = pole_beats[0].route.clone().unwrap();
        let mut app_pole = setup_motion_app(
            Game::open_game_one(&path, Some(3)).unwrap(),
            Seat::SanFrancisco,
        );
        app_pole
            .world_mut()
            .resource_mut::<Playback>()
            .start(PendingPlay {
                beats: pole_beats,
                shelves: Vec::new(),
                prior_events: 0,
            });
        let pole_t = pole_route.first_bounce_time.unwrap();
        step_app(&mut app_pole, pole_t);
        let (pole_tf, pole_vis) = prop_tf_vis(&mut app_pole, AnimatedProp::Ball).unwrap();
        assert_eq!(pole_vis, Visibility::Visible);
        let pole_y_ft = pole_tf.translation.y / hit_route::geometry::FEET_TO_METERS;
        assert!(
            pole_y_ft > hit_route::geometry::WALL_CAP_FT
                && pole_y_ft < hit_route::geometry::POLE_HEIGHT_FT
        );
        let (_, pole_fade_end) = pole_route.fence_fade.unwrap();
        step_app(&mut app_pole, pole_fade_end - pole_t + 0.05);
        assert_eq!(
            prop_vis(&mut app_pole, AnimatedProp::Ball),
            Some(Visibility::Hidden)
        );

        // 3. Inside the park: 4 gloves (outfielder, cutoff, catcher, diving miss), zero fade,
        //    pocket occlusion, and catcher glove receives relay strictly after batter scores.
        let inside_beats = plan_beats(1, before, &[find_family("Inside the park")]);
        let inside_route = inside_beats[0].route.clone().unwrap();
        let batter_finish = inside_beats[0].runners[0].finish_time;
        let mut app_inside = setup_motion_app(
            Game::open_game_one(&path, Some(3)).unwrap(),
            Seat::SanFrancisco,
        );
        app_inside
            .world_mut()
            .resource_mut::<Playback>()
            .start(PendingPlay {
                beats: inside_beats,
                shelves: Vec::new(),
                prior_events: 0,
            });
        let pickup_t = inside_route.pickup_time.unwrap();
        let occ_t = pickup_t + hit_route::POCKET_HOLD_SECS * 0.5;
        step_app(&mut app_inside, occ_t);
        assert_eq!(
            app_inside
                .world_mut()
                .query::<&AnimatedProp>()
                .iter(app_inside.world())
                .filter(|p| matches!(p, AnimatedProp::Glove(_)))
                .count(),
            4
        );
        assert_eq!(
            prop_vis(&mut app_inside, AnimatedProp::Ball),
            Some(Visibility::Hidden),
            "Inside-the-park ball must occlude in outfielder glove pocket"
        );
        let home_catch_t = inside_route.legs.last().unwrap().end_time();
        assert!((batter_finish - 3.9600).abs() < 1e-4);
        assert!((home_catch_t - 4.2968).abs() < 1e-4);
        assert!(
            home_catch_t > batter_finish + 0.15,
            "Inside-the-park home relay ({home_catch_t:.2}s) must arrive after batter finishes ({batter_finish:.2}s)"
        );
        step_app(&mut app_inside, hit_route::POCKET_HOLD_SECS + 0.08);
        assert_eq!(
            prop_vis(&mut app_inside, AnimatedProp::Ball),
            Some(Visibility::Visible),
            "Inside-the-park ball must reappear from pocket for relay throw"
        );
    }

    #[test]
    fn maris_homer_replays_identically_across_seats_and_skip_reopen_preserves_committed_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("maris-homer.json");
        let path_skip = dir.path().join("maris-homer-skip.json");

        let sf_game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let ny_game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let mut sf_app = setup_motion_app(sf_game, Seat::SanFrancisco);
        let mut ny_app = setup_motion_app(ny_game, Seat::NewYork);

        // Cancel Maris's Single (box 1) so his HomeRun (box 2) survives!
        let mut writer = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let sf_before = writer.observe(Seat::SanFrancisco);
        let single_target = sf_before
            .field
            .as_ref()
            .unwrap()
            .threatened
            .iter()
            .find(|t| t.hit == Hit::Single)
            .unwrap()
            .target;
        writer
            .submit(sf_before.submission(Action::CancelHit {
                target: single_target,
            }))
            .unwrap();
        let committed_after = writer.observe(Seat::SanFrancisco);
        assert_eq!(committed_after.field.as_ref().unwrap().diamonds[1].score, 4);
        assert_eq!(
            committed_after.field.as_ref().unwrap().diamonds[1].bases,
            [None; 3]
        );
        sf_app
            .world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        ny_app
            .world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();

        step_app(&mut sf_app, 0.01);
        step_app(&mut ny_app, 0.01);
        let sf_route = sf_app
            .world()
            .resource::<Playback>()
            .current_route()
            .expect("SF must play Maris's HomeRun route")
            .clone();
        let ny_route = ny_app
            .world()
            .resource::<Playback>()
            .current_route()
            .expect("NY must play Maris's HomeRun route")
            .clone();
        assert_eq!(
            sf_route, ny_route,
            "Both seats must replay the exact same HomeRun route"
        );

        // Verify lead runner (2B) clears home before batter (Maris), and motion settles cleanly.
        {
            let pb = sf_app.world().resource::<Playback>();
            let beat = &pb.sequence.as_ref().unwrap().beats[0];
            assert_eq!(beat.runners.len(), 2);
            assert!(beat.runners[0].finish_time < beat.runners[1].finish_time);
        }
        step_app(&mut sf_app, 6.5);
        step_app(&mut ny_app, 6.5);
        assert!(!sf_app.world().resource::<Playback>().moving());
        assert!(!ny_app.world().resource::<Playback>().moving());

        // Skip path lands on the exact same committed runs & empty bases without double-scoring.
        let skip_game = Game::open_glove_review(&path_skip, GloveReview::Maris).unwrap();
        let mut skip_app = setup_motion_app(skip_game, Seat::SanFrancisco);
        let mut skip_writer = Game::open_glove_review(&path_skip, GloveReview::Maris).unwrap();
        let skip_before = skip_writer.observe(Seat::SanFrancisco);
        let skip_single_target = skip_before
            .field
            .as_ref()
            .unwrap()
            .threatened
            .iter()
            .find(|t| t.hit == Hit::Single)
            .unwrap()
            .target;
        skip_writer
            .submit(skip_before.submission(Action::CancelHit {
                target: skip_single_target,
            }))
            .unwrap();
        skip_app
            .world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        step_app(&mut skip_app, 0.01);
        assert!(skip_app.world().resource::<Playback>().moving());
        skip_app.world_mut().resource_mut::<Playback>().skip();
        step_app(&mut skip_app, 0.01);
        assert!(!skip_app.world().resource::<Playback>().moving());

        // Reopen lands immediately on committed position with zero playback and identical runs.
        let reopened = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let reopened_obs = reopened.observe(Seat::SanFrancisco);
        assert_eq!(reopened_obs.field, committed_after.field);
        let mut reopen_app = setup_motion_app(reopened, Seat::SanFrancisco);
        step_app(&mut reopen_app, 0.01);
        assert!(!reopen_app.world().resource::<Playback>().moving());
    }

    fn seed_61_tied_regulation(path: &std::path::Path) -> Game {
        let mut game = Game::open_game_one(path, Some(61)).unwrap();
        let held = |game: &Game, seat: Seat, serial: u8| -> Card {
            game.observe(seat).rosters[seat_index(seat)]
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

    fn seed_61_pending_regulation_glove(path: &std::path::Path) -> Game {
        // Real ordinary Game 1 (seed 61) where SF holds ST-005 (Glove) for NY's ST-054 (1B/1B)
        // with runners already on base, private hands still held by both clubs, and NY's real
        // next PlayCard decision waiting immediately after SF commits Glove.
        let mut game = Game::open_game_one(path, Some(61)).unwrap();
        let held = |game: &Game, seat: Seat, serial: u8| -> Card {
            game.observe(seat).rosters[seat_index(seat)]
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
        for (sf, ny) in [(3, 52), (2, 47), (10, 54)] {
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
        // SF plays ST-005 (Glove) against NY's ST-054 (two threatened singles).
        let sf_glove = held(&game, Seat::SanFrancisco, 5);
        game.submit(
            game.observe(Seat::SanFrancisco)
                .submission(Action::PlayCard { card: sf_glove }),
        )
        .unwrap();
        assert!(matches!(
            game.observe(Seat::SanFrancisco).decision,
            Some(Decision::Glove { ref targets }) if targets.len() == 2
        ));
        game
    }

    fn settled_shelves(app: &mut App) -> Vec<(Seat, HitBox)> {
        let mut out: Vec<_> = app
            .world_mut()
            .query::<&shelves::ThreatDisc>()
            .iter(app.world())
            .map(|disc| (disc.slot.seat, disc.slot.threat.target))
            .collect();
        out.sort_by_key(|(seat, hit_box)| {
            (
                seat_index(*seat),
                hit_box.card.identity.serial(),
                hit_box.number,
            )
        });
        out
    }

    fn pin_collar_flags(app: &mut App) -> Vec<(Seat, u8, bool)> {
        let mut out = Vec::new();
        let world = app.world_mut();
        let mut q = world.query::<(Entity, &RunnerPin)>();
        let pins: Vec<(Entity, Seat, u8)> = q
            .iter(world)
            .map(|(entity, pin)| (entity, pin.seat, pin.base))
            .collect();
        for (entity, seat, base) in pins {
            let has_collar = world.get::<Children>(entity).is_some_and(|children| {
                children
                    .iter()
                    .any(|child| world.get::<OwnershipCollar>(child).is_some())
            });
            out.push((seat, base, has_collar));
        }
        out.sort_by_key(|(seat, base, _)| (seat_index(*seat), *base));
        out
    }

    #[test]
    fn integrated_match_glove_playback_skip_at_contact_mid_relay_interruption_and_reopen_match_from_both_seats()
     {
        let dir = tempfile::tempdir().unwrap();
        let base_path = dir.path().join("pre-glove.json");
        let base_game = seed_61_pending_regulation_glove(&base_path);
        let pre_glove_bytes = std::fs::read(&base_path).unwrap();

        // Confirm local Glove preview leaves live board, save file, and opponent seat untouched.
        let sf_before = base_game.observe(Seat::SanFrancisco);
        let ny_before = base_game.observe(Seat::NewYork);
        assert!(sf_before.rosters[0].hand.is_some());
        assert!(sf_before.rosters[1].hand.is_none());
        assert!(ny_before.rosters[0].hand.is_none());
        assert!(ny_before.rosters[1].hand.is_some());
        let Some(Decision::Glove { targets }) = &sf_before.decision else {
            panic!("Expected real regulation Glove decision");
        };
        let cancel_target = targets[0].target;

        let preview_path = dir.path().join("preview.json");
        std::fs::write(&preview_path, &pre_glove_bytes).unwrap();
        let mut sf_preview_app = setup_motion_app(
            Game::open_game_one(&preview_path, Some(61)).unwrap(),
            Seat::SanFrancisco,
        );
        let mut ny_preview_app = setup_motion_app(
            Game::open_game_one(&preview_path, Some(61)).unwrap(),
            Seat::NewYork,
        );
        let pins_before = settled_pins(&mut sf_preview_app);
        let glove_focus_target =
            card_focus::Target::new(&sf_before, card_focus::Source::GloveBox(cancel_target));
        sf_preview_app
            .world_mut()
            .resource_mut::<Interface>()
            .inspect(controls::Selection::Glove(glove_focus_target));
        step_app(&mut sf_preview_app, 0.05);
        step_app(&mut ny_preview_app, 0.05);
        assert_eq!(
            sf_preview_app.world().resource::<Interface>().glove_target,
            Some(glove_focus_target),
            "Local Glove preview must arm the choosing seat's local target"
        );
        assert_eq!(
            std::fs::read(&preview_path).unwrap(),
            pre_glove_bytes,
            "Local Glove preview must never mutate the committed save"
        );
        assert_eq!(
            settled_pins(&mut sf_preview_app),
            pins_before,
            "Local Glove preview must keep live stadium pins untouched"
        );
        assert_eq!(
            ny_preview_app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::NewYork),
            ny_before,
            "Local Glove preview must leave opponent observation untouched"
        );
        assert!(
            ny_preview_app
                .world()
                .resource::<Interface>()
                .glove_target
                .is_none()
                && ny_preview_app
                    .world()
                    .resource::<Interface>()
                    .selection
                    .is_none(),
            "Local Glove preview must stay private to the choosing seat"
        );

        // From the exact same committed Glove action, compare:
        //   (a) uninterrupted playback,
        //   (b) Skip at contact (~0.60 s),
        //   (c) Skip mid-relay (during active Throw leg), and
        //   (d) same-build reopen,
        // verifying ordered advances, score, bases, private hands, legal actions, exact next
        // decision, settled pins with ownership collars, and settled shelves from both seats.
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let run_path = dir
                .path()
                .join(format!("uninterrupted-{}.json", seat_index(seat)));
            std::fs::write(&run_path, &pre_glove_bytes).unwrap();
            let mut app = setup_motion_app(Game::open_game_one(&run_path, Some(61)).unwrap(), seat);
            {
                let mut writer = Game::open_game_one(&run_path, Some(61)).unwrap();
                let sf = writer.observe(Seat::SanFrancisco);
                writer
                    .submit(sf.submission(Action::CancelHit {
                        target: cancel_target,
                    }))
                    .unwrap();
            }
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .refresh()
                .unwrap();
            step_app(&mut app, 0.016);
            assert!(
                app.world().resource::<Playback>().moving(),
                "Committed Glove resolution with surviving single must animate on {seat:?}"
            );
            let world = app.world_mut();
            let mut query = world.query::<(&AnimatedPin, &Children)>();
            let (_, children) = query
                .iter(world)
                .find(|(pin, _)| matches!(pin, AnimatedPin::Runner(_)))
                .expect("The surviving New York single must spawn a moving runner");
            let has_collar = children
                .iter()
                .any(|child| world.get::<OwnershipCollar>(child).is_some());
            assert_eq!(has_collar, seat == Seat::NewYork);
            let route = app
                .world()
                .resource::<Playback>()
                .current_route()
                .expect("Surviving single must carry a planned HitRoute")
                .clone();
            let throw_leg = route
                .legs
                .iter()
                .find(|leg| leg.kind == hit_route::LegKind::Throw)
                .expect("Surviving single must include a return throw leg");
            let mid_relay_secs = throw_leg.start_time + throw_leg.duration * 0.5;

            // (a) Uninterrupted playback to completion.
            for _ in 0..80 {
                if !app.world().resource::<Playback>().moving() {
                    break;
                }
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
            assert_eq!(
                app.world_mut()
                    .query::<&AnimatedProp>()
                    .iter(app.world())
                    .count(),
                0
            );
            let expected_obs = app.world().resource::<Session>().game.observe(seat);
            let expected_pins = settled_pins(&mut app);
            let expected_collars = pin_collar_flags(&mut app);
            let expected_shelves = settled_shelves(&mut app);
            let expected_save = std::fs::read(&run_path).unwrap();

            // Verify legitimate private information and exact next decision per seat.
            assert_eq!(expected_obs.acting_manager, Some(Seat::NewYork));
            match seat {
                Seat::SanFrancisco => {
                    assert!(expected_obs.rosters[0].hand.is_some());
                    assert!(
                        expected_obs.rosters[1].hand.is_none(),
                        "SF must never observe NY's private hand"
                    );
                    assert!(expected_obs.decision.is_none());
                }
                Seat::NewYork => {
                    assert!(
                        expected_obs.rosters[0].hand.is_none(),
                        "NY must never observe SF's private hand"
                    );
                    assert!(expected_obs.rosters[1].hand.is_some());
                    assert!(matches!(
                        expected_obs.decision,
                        Some(Decision::PlayCard { ref hand, .. }) if !hand.is_empty()
                    ));
                }
            }
            // Verify the collar assignment on every settled pin.
            for &(pin_seat, _, has_collar) in &expected_collars {
                assert_eq!(
                    has_collar,
                    pin_seat == seat,
                    "The collar marks the viewing manager's runners"
                );
            }

            // (b) Skip at contact (~0.60 s) and (c) Skip mid-relay.
            for (label, skip_at_secs) in [
                ("skip-contact", hit_route::CONTACT_SECS),
                ("skip-relay", mid_relay_secs),
            ] {
                let skip_path = dir
                    .path()
                    .join(format!("{label}-{}.json", seat_index(seat)));
                std::fs::write(&skip_path, &pre_glove_bytes).unwrap();
                let mut skip_app =
                    setup_motion_app(Game::open_game_one(&skip_path, Some(61)).unwrap(), seat);
                {
                    let mut writer = Game::open_game_one(&skip_path, Some(61)).unwrap();
                    let sf = writer.observe(Seat::SanFrancisco);
                    writer
                        .submit(sf.submission(Action::CancelHit {
                            target: cancel_target,
                        }))
                        .unwrap();
                }
                skip_app
                    .world_mut()
                    .resource_mut::<Session>()
                    .game
                    .refresh()
                    .unwrap();
                step_app(&mut skip_app, 0.016);
                step_app(&mut skip_app, skip_at_secs);
                assert!(
                    skip_app.world().resource::<Playback>().moving(),
                    "{label} ({skip_at_secs:.2}s) must still be in motion before Space skip on {seat:?}"
                );
                skip_app
                    .world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .press(KeyCode::Space);
                step_app(&mut skip_app, 0.016);
                skip_app
                    .world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .release(KeyCode::Space);
                assert!(!skip_app.world().resource::<Playback>().moving());
                assert_eq!(
                    skip_app
                        .world_mut()
                        .query::<&AnimatedProp>()
                        .iter(skip_app.world())
                        .count(),
                    0
                );
                assert_eq!(
                    skip_app.world().resource::<Session>().game.observe(seat),
                    expected_obs,
                    "{label} must land on exact same observation/advances/score/bases/decision on {seat:?}"
                );
                assert_eq!(settled_pins(&mut skip_app), expected_pins);
                assert_eq!(pin_collar_flags(&mut skip_app), expected_collars);
                assert_eq!(settled_shelves(&mut skip_app), expected_shelves);
                assert_eq!(std::fs::read(&skip_path).unwrap(), expected_save);
            }

            // (d) Same-build reopen.
            let mut reopen_app =
                setup_motion_app(Game::open_game_one(&run_path, Some(61)).unwrap(), seat);
            assert!(!reopen_app.world().resource::<Playback>().moving());
            assert_eq!(
                reopen_app.world().resource::<Session>().game.observe(seat),
                expected_obs
            );
            assert_eq!(settled_pins(&mut reopen_app), expected_pins);
            assert_eq!(pin_collar_flags(&mut reopen_app), expected_collars);
            assert_eq!(settled_shelves(&mut reopen_app), expected_shelves);
        }

        // (e) Another real play arriving during motion from BOTH seats.
        let interrupt_path = dir.path().join("interrupt-mid-motion.json");
        std::fs::write(&interrupt_path, &pre_glove_bytes).unwrap();
        let mut sf_app = setup_motion_app(
            Game::open_game_one(&interrupt_path, Some(61)).unwrap(),
            Seat::SanFrancisco,
        );
        let mut ny_app = setup_motion_app(
            Game::open_game_one(&interrupt_path, Some(61)).unwrap(),
            Seat::NewYork,
        );
        // Play A: SF commits Glove cancellation -> surviving single enters motion on BOTH seats.
        {
            let mut writer = Game::open_game_one(&interrupt_path, Some(61)).unwrap();
            let sf = writer.observe(Seat::SanFrancisco);
            writer
                .submit(sf.submission(Action::CancelHit {
                    target: cancel_target,
                }))
                .unwrap();
        }
        for app in [&mut sf_app, &mut ny_app] {
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .refresh()
                .unwrap();
            step_app(app, 0.016);
            step_app(app, 0.45);
            assert!(app.world().resource::<Playback>().moving());
        }
        // Play B: WHILE Play A is still in motion, NY commits its real next PlayCard!
        {
            let mut writer = Game::open_game_one(&interrupt_path, Some(61)).unwrap();
            let ny = writer.observe(Seat::NewYork);
            let Some(Decision::PlayCard { hand, .. }) = &ny.decision else {
                panic!("Expected NY next real PlayCard decision");
            };
            let ny_card = hand[0].card;
            writer
                .submit(ny.submission(Action::PlayCard { card: ny_card }))
                .unwrap();
        }
        for (seat, app) in [
            (Seat::SanFrancisco, &mut sf_app),
            (Seat::NewYork, &mut ny_app),
        ] {
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .refresh()
                .unwrap();
            step_app(app, 0.016);
            for _ in 0..120 {
                if !app.world().resource::<Playback>().moving() {
                    break;
                }
                step_app(app, 0.1);
            }
            assert!(!app.world().resource::<Playback>().moving());
            let mut reopen_app = setup_motion_app(
                Game::open_game_one(&interrupt_path, Some(61)).unwrap(),
                seat,
            );
            assert_eq!(
                app.world().resource::<Session>().game.observe(seat),
                reopen_app.world().resource::<Session>().game.observe(seat),
                "Mid-motion second play must match reopen identically on {seat:?}"
            );
            assert_eq!(settled_pins(app), settled_pins(&mut reopen_app));
            assert_eq!(pin_collar_flags(app), pin_collar_flags(&mut reopen_app));
            assert_eq!(settled_shelves(app), settled_shelves(&mut reopen_app));
        }
    }

    #[test]
    fn integrated_edge_cases_crowded_base_repeated_boxes_blocked_runner_scorers_sealed_extra_and_cancelled_hit()
     {
        use baseball_highlights_unfolded::PinchHitSource;

        let dir = tempfile::tempdir().unwrap();

        // 1. Crowded base (seed 61 tied regulation: SF and NY share 1B, 2B, and 3B!)
        //    Verify offset footprints, ownership collars, and independent Scorekeeper tickets.
        let crowded_path = dir.path().join("crowded.json");
        let mut tied = seed_61_tied_regulation(&crowded_path);
        let tied_field = tied.observe(Seat::SanFrancisco).field.unwrap();
        assert!(
            (0..3).all(|b| {
                tied_field.diamonds[0].bases[b].is_some()
                    && tied_field.diamonds[1].bases[b].is_some()
            }),
            "Seed 61 tied regulation must crowd all three bases with both clubs"
        );
        for viewer in [Seat::SanFrancisco, Seat::NewYork] {
            let mut app = setup_motion_app(
                Game::open_game_one(&crowded_path, Some(61)).unwrap(),
                viewer,
            );
            let pins = settled_pins(&mut app);
            assert_eq!(
                pins.len(),
                6,
                "All 6 runners across 3 shared bases must spawn"
            );
            let collars = pin_collar_flags(&mut app);
            for base in 0_u8..3 {
                let sf_pin = pins
                    .iter()
                    .find(|p| p.0 == Seat::SanFrancisco && p.1 == base)
                    .unwrap();
                let ny_pin = pins
                    .iter()
                    .find(|p| p.0 == Seat::NewYork && p.1 == base)
                    .unwrap();
                assert!(
                    sf_pin.3.x < ny_pin.3.x && (ny_pin.3.x - sf_pin.3.x) > 2.0,
                    "Shared base {base} must offset SF and NY footprints clearly"
                );
                let sf_collar = collars
                    .iter()
                    .find(|r| r.0 == Seat::SanFrancisco && r.1 == base)
                    .unwrap()
                    .2;
                let ny_collar = collars
                    .iter()
                    .find(|r| r.0 == Seat::NewYork && r.1 == base)
                    .unwrap()
                    .2;
                assert_eq!(sf_collar, viewer == Seat::SanFrancisco);
                assert_eq!(ny_collar, viewer == Seat::NewYork);
            }
            // Independent Scorekeeper tickets on shared 2B for SF and NY pins.
            let view = app.world().resource::<Session>().game.observe(viewer);
            for club in [Seat::SanFrancisco, Seat::NewYork] {
                let runner =
                    view.field.as_ref().unwrap().diamonds[seat_index(club)].bases[1].unwrap();
                let region = card_focus::Region {
                    target: card_focus::Target::new(
                        &view,
                        card_focus::Source::RunnerPin(club, 1, runner.card),
                    ),
                    part: card_focus::Part::Face,
                };
                app.world_mut()
                    .resource_mut::<card_focus::Interaction>()
                    .focus_accessible(region);
                step_app(&mut app, 0.05);
                let tickets: Vec<(Seat, u8, Card, bool)> = app
                    .world_mut()
                    .query::<&ScorekeeperTicket>()
                    .iter(app.world())
                    .map(|t| (t.seat, t.base, t.card, t.shared_base))
                    .collect();
                assert_eq!(
                    tickets,
                    vec![(club, 1, runner.card, true)],
                    "Focusing {club:?}'s pin on shared 2B from {viewer:?}'s seat must open its own Scorekeeper ticket"
                );
            }
        }

        // 2. Extra-inning sealed wait (zero shelf/threat disclosure) and joint reveal.
        let save_view = tied.observe(Seat::SanFrancisco);
        tied.submit(save_view.submission(Action::DeclineVisitorSave))
            .unwrap();
        let ny_view = tied.observe(Seat::NewYork);
        let ny_card = ny_view.rosters[1]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .copied()
            .find(|c| c.identity.serial() == 59)
            .unwrap();
        tied.submit(ny_view.submission(Action::PinchHit {
            card: ny_card,
            source: PinchHitSource::OnDeck,
        }))
        .unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let obs = tied.observe(seat);
            assert_eq!(obs.extra_commitments, Some([false, true]));
            let field = obs.field.as_ref().unwrap();
            assert!(field.extra_pair.is_none());
            assert!(
                shelves::queues(field).is_empty(),
                "Sealed wait must disclose zero threat shelves or discs to {seat:?}"
            );
        }
        // SF seals ST-009 (1B/1B) -> joint reveal!
        let sf_view = tied.observe(Seat::SanFrancisco);
        let sf_card = sf_view.rosters[0]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .copied()
            .find(|c| c.identity.serial() == 9)
            .unwrap();
        tied.submit(sf_view.submission(Action::PlayCard { card: sf_card }))
            .unwrap();
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let obs = tied.observe(seat);
            let field = obs.field.as_ref().unwrap();
            assert!(field.extra_pair.is_some());
            let queues = shelves::queues(field);
            assert_eq!(queues.len(), 1);
            assert_eq!(queues[0].seat, Seat::SanFrancisco);
            assert_eq!(queues[0].discs.len(), 2);
            assert!(queues[0].discs.iter().all(|d| d.repeated));
        }
        // When both revealed cards threaten hits at joint reveal, both club shelves appear
        // simultaneously on their stable sides with an open home channel between them.
        let mut two_shelf_reveal = tied.observe(Seat::SanFrancisco).field.unwrap();
        let ny_homer_card = Card {
            identity: "ST-059".parse().unwrap(),
            instance: 202,
        };
        let sf_revealed_card = two_shelf_reveal.extra_pair.unwrap()[0];
        two_shelf_reveal.extra_pair = Some([sf_revealed_card, ny_homer_card]);
        two_shelf_reveal.threatened.push(Threat {
            target: HitBox {
                card: ny_homer_card,
                number: 1,
            },
            hit: Hit::HomeRun,
            batter: Runner {
                card: ny_homer_card,
                speed: RunnerSpeed::Average,
            },
        });
        let both_queues = shelves::queues(&two_shelf_reveal);
        assert_eq!(both_queues.len(), 2);
        assert_eq!(both_queues[0].seat, Seat::SanFrancisco);
        assert_eq!(both_queues[1].seat, Seat::NewYork);
        assert!(both_queues[0].left_x + both_queues[0].width <= -9.0);
        assert!(both_queues[1].left_x >= 9.0);

        // 3. Repeated boxes (Wiffle 3 singles: #1/#2/#3 ordinals, cancelled box #2 produces
        //    zero swing/ball/batter, surviving boxes #1 and #3 take distinct routes).
        let wiffle_path = dir.path().join("wiffle.json");
        let wiffle_game = Game::open_glove_review(&wiffle_path, GloveReview::Rulebook).unwrap();
        let wiffle_before = wiffle_game.observe(Seat::SanFrancisco);
        let wiffle_shelves = shelves::queues(wiffle_before.field.as_ref().unwrap());
        assert_eq!(wiffle_shelves.len(), 1);
        assert_eq!(wiffle_shelves[0].discs.len(), 3);
        assert!(wiffle_shelves[0].discs.iter().all(|d| d.repeated));
        assert_eq!(
            wiffle_shelves[0]
                .discs
                .iter()
                .map(|d| d.threat.target.number)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        let mut wiffle_app = setup_motion_app(wiffle_game, Seat::SanFrancisco);
        {
            let mut writer = Game::open_glove_review(&wiffle_path, GloveReview::Rulebook).unwrap();
            let sf = writer.observe(Seat::SanFrancisco);
            let Some(Decision::Glove { targets }) = &sf.decision else {
                panic!("Expected Wiffle 3-target Glove");
            };
            assert_eq!(targets.len(), 3);
            writer
                .submit(sf.submission(Action::CancelHit {
                    target: targets[1].target, // Cancel box #2!
                }))
                .unwrap();
        }
        wiffle_app
            .world_mut()
            .resource_mut::<Session>()
            .game
            .refresh()
            .unwrap();
        step_app(&mut wiffle_app, 0.016);
        {
            let pb = wiffle_app.world().resource::<Playback>();
            let seq = pb
                .sequence
                .as_ref()
                .expect("Two surviving boxes must animate");
            assert_eq!(
                seq.beats.len(),
                2,
                "Cancelled box #2 must produce zero beat, pitch, bat swing, ball flight, or batter"
            );
            let box_numbers: Vec<u8> = seq
                .beats
                .iter()
                .map(|b| match b.resolution.kind {
                    ResolutionKind::Hit { threat } => threat.target.number,
                    other => panic!("Expected Hit beat, got {other:?}"),
                })
                .collect();
            assert_eq!(box_numbers, vec![1, 3]);
            let route1 = seq.beats[0].route.as_ref().unwrap();
            let route3 = seq.beats[1].route.as_ref().unwrap();
            assert_ne!(
                route1, route3,
                "Repeated equal single boxes #1 and #3 should sample distinct routes"
            );
        }

        // 4. Cancelled lone hit produces ZERO pitch, bat swing, ball flight, or batter runner.
        let lone_path = dir.path().join("lone.json");
        let mut lone = Game::open_glove_review(&lone_path, GloveReview::Lone).unwrap();
        let lone_field = lone.observe(Seat::SanFrancisco).field.unwrap();
        assert!(
            lone_field.resolutions.is_empty(),
            "Auto-cancelled lone hit must record zero resolved hits or runner advances"
        );
        assert_eq!(lone_field.diamonds[1].bases, [None; 3]);
        let _ = &mut lone;

        // 5. Blocked trailing runner (non-passing invariant) + several scorers on one play.
        let slow_lead = make_runner("ST-001", 1, RunnerSpeed::Slow);
        let fast_trail = make_runner("FA-063", 2, RunnerSpeed::Fast);
        let avg_batter = make_runner("FA-067", 3, RunnerSpeed::Average);
        let mut before_block = [Diamond::default(); 2];
        before_block[0].bases = [Some(fast_trail), Some(slow_lead), None];
        let mut after_block = [Diamond::default(); 2];
        after_block[0].score = 2;
        after_block[0].bases = [None, Some(avg_batter), None];
        let multi_scorer = PlayResolution {
            occurrence: 10,
            seat: Seat::SanFrancisco,
            kind: ResolutionKind::Hit {
                threat: Threat {
                    target: HitBox {
                        card: avg_batter.card,
                        number: 1,
                    },
                    hit: Hit::Double,
                    batter: avg_batter,
                },
            },
            advances: vec![
                RunnerAdvance {
                    runner: slow_lead,
                    from_base: Some(2),
                    to_base: None,
                },
                RunnerAdvance {
                    runner: fast_trail,
                    from_base: Some(1),
                    to_base: None,
                },
                RunnerAdvance {
                    runner: avg_batter,
                    from_base: None,
                    to_base: Some(2),
                },
            ],
            removed: [None; 3],
            runs: 2,
            diamonds: after_block,
        };
        let beats = plan_beats(1, before_block, &[multi_scorer]);
        assert_eq!(beats.len(), 1);
        let beat = &beats[0];
        assert_eq!(beat.runners.len(), 3);
        let mut t = 0.0_f32;
        while t <= beat.duration + 0.02 {
            let lead_s = beat.runner_station(0, t);
            let trail_s = beat.runner_station(1, t);
            let bat_s = beat.runner_station(2, t);
            assert!(
                trail_s <= lead_s - MIN_RUNNER_SEPARATION + 1e-3 || lead_s >= 4.0 - 1e-3,
                "Fast trailing runner ({trail_s:.3}) must never pass Slow lead runner ({lead_s:.3}) at t={t:.2}"
            );
            assert!(
                bat_s <= trail_s - MIN_RUNNER_SEPARATION + 1e-3 || trail_s >= 4.0 - 1e-3,
                "Batter ({bat_s:.3}) must never pass trailing runner ({trail_s:.3}) at t={t:.2}"
            );
            t += 0.02;
        }
        assert!(
            beat.runners[0].finish_time < beat.runners[1].finish_time,
            "Lead scorer must clear home strictly before trailing scorer"
        );
    }

    #[test]
    fn stolen_base_beat_animates_scoring_runner_without_hit_route_and_keeps_blocked_runners_stationary()
     {
        let first_avg = make_runner("ST-004", 1, RunnerSpeed::Average);
        let second_slow = make_runner("ST-007", 2, RunnerSpeed::Slow);
        let third_avg = make_runner("ST-003", 3, RunnerSpeed::Average);
        let speedo = Card {
            identity: "FA-104".parse().unwrap(),
            instance: 4,
        };
        let mut before = [Diamond::default(); 2];
        before[0].bases = [Some(first_avg), Some(second_slow), Some(third_avg)];
        let mut after = [Diamond::default(); 2];
        after[0].score = 1;
        after[0].bases = [Some(first_avg), Some(second_slow), None];

        let resolution = PlayResolution {
            occurrence: 1,
            seat: Seat::SanFrancisco,
            kind: ResolutionKind::StolenBase { card: speedo },
            advances: vec![RunnerAdvance {
                runner: third_avg,
                from_base: Some(3),
                to_base: None,
            }],
            removed: [None; 3],
            runs: 1,
            diamonds: after,
        };

        let beats = plan_beats(2, before, &[resolution]);
        assert_eq!(beats.len(), 1);
        let beat = &beats[0];
        assert_eq!(beat.label(), "Speedo 42 - Stolen Base");
        assert!(
            beat.route.is_none(),
            "Stolen Base must not spawn a batted-ball hit route"
        );
        assert_eq!(beat.lead_in, 0.0);
        assert_eq!(beat.runners.len(), 1);
        assert_eq!(beat.runners[0].start_station, 3);
        assert_eq!(beat.runners[0].end_station, 4);
        assert!(beat.duration > 0.0);
        assert_eq!(
            beat.stationary.len(),
            2,
            "Slow blocker on 2nd and blocked runner on 1st must remain stationary"
        );
        // At t = 0 the scoring runner is visible at 3rd; after finish_time it vanishes cleanly at home.
        assert!(beat.sample_runner(0, 0.0).visible);
        assert!(!beat.sample_runner(0, beat.duration + 0.01).visible);
    }

    /// Reusable seed-61 Game 1 pre-reveal checkpoint at SF 13 - NY 13 (matching
    /// `tools/src/game_one/late.rs` `Late::Finish` before `FINISH_PAIRS[6] = [ST-015, ST-058]`).
    /// Both seats have legal extra-inning choices ready to seal and reveal the deciding pair.
    pub(crate) fn seed_61_deciding_extra_pair_checkpoint(path: &std::path::Path) -> Game {
        use baseball_highlights_unfolded::PinchHitSource;

        let mut game = Game::open_game_one(path, Some(61)).unwrap();
        let held = |game: &Game, seat: Seat, serial: u8| -> Card {
            game.observe(seat).rosters[seat_index(seat)]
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
        game.submit(game.observe(Seat::NewYork).submission(Action::KeepSix))
            .unwrap();
        for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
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
        game.submit(
            game.observe(Seat::SanFrancisco)
                .submission(Action::DeclineVisitorSave),
        )
        .unwrap();
        let extra_play =
            |game: &mut Game, seat: Seat, serial: u8, pinch: Option<PinchHitSource>| {
                let card = held(game, seat, serial);
                let action = match pinch {
                    Some(source) => Action::PinchHit { card, source },
                    None => Action::PlayCard { card },
                };
                game.submit(game.observe(seat).submission(action)).unwrap();
            };
        // Pair 1: SF ST-015, NY ST-059 (lineup PH) -> NY removes runner on 2B.
        extra_play(&mut game, Seat::SanFrancisco, 15, None);
        extra_play(&mut game, Seat::NewYork, 59, Some(PinchHitSource::Lineup));
        game.submit(
            game.observe(Seat::NewYork)
                .submission(Action::RemoveRunners {
                    bases: [false, true, false],
                }),
        )
        .unwrap();
        // Pairs through 7-7 refill.
        for (sf, ny) in [(9, 57), (13, 51), (8, 55), (14, 49), (1, 58)] {
            extra_play(
                &mut game,
                Seat::SanFrancisco,
                sf,
                (sf == 14).then_some(PinchHitSource::Lineup),
            );
            extra_play(
                &mut game,
                Seat::NewYork,
                ny,
                (ny == 58).then_some(PinchHitSource::Lineup),
            );
        }
        // Pair to 10-10 checkpoint.
        extra_play(
            &mut game,
            Seat::SanFrancisco,
            6,
            Some(PinchHitSource::OnDeck),
        );
        extra_play(&mut game, Seat::NewYork, 59, None);
        // Six finish pairs to reach SF 13 - NY 13 right before the deciding pair [ST-015, ST-058].
        for (sf, ny) in [(12, 58), (14, 60), (13, 49), (9, 57), (8, 46), (1, 60)] {
            extra_play(&mut game, Seat::SanFrancisco, sf, None);
            extra_play(&mut game, Seat::NewYork, ny, None);
        }
        let field = game.observe(Seat::SanFrancisco).field.unwrap();
        assert_eq!([field.diamonds[0].score, field.diamonds[1].score], [13, 13]);
        assert_eq!(
            game.observe(Seat::SanFrancisco).extra_commitments,
            Some([false, false])
        );
        game
    }

    fn held_card(game: &Game, seat: Seat, serial: u8) -> Card {
        game.observe(seat).rosters[seat_index(seat)]
            .hand
            .as_ref()
            .unwrap()
            .iter()
            .copied()
            .find(|c| c.identity.serial() == serial)
            .unwrap()
    }

    #[test]
    fn deciding_extra_pair_timeline_tracks_each_arrival_tally_and_event_gating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deciding-13-13.json");
        let base = seed_61_deciding_extra_pair_checkpoint(&path);
        let pre_reveal_bytes = std::fs::read(&path).unwrap();

        for viewer in [Seat::SanFrancisco, Seat::NewYork] {
            let run_path = dir
                .path()
                .join(format!("run-{}.json", viewer.abbreviation()));
            std::fs::write(&run_path, &pre_reveal_bytes).unwrap();
            let game = Game::open_game_one(&run_path, Some(61)).unwrap();
            assert_eq!(game.revision(), base.revision());
            let mut app = setup_motion_app(game, viewer);

            // 1. Seal SF ST-015 first: must stay sealed with no playback and score 13-13.
            let sf_card = held_card(
                &app.world().resource::<Session>().game,
                Seat::SanFrancisco,
                15,
            );
            let sub = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco)
                .submission(Action::PlayCard { card: sf_card });
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .submit(sub)
                .unwrap();
            app.update();
            {
                let pb = app.world().resource::<Playback>();
                let view = app.world().resource::<Session>().game.observe(viewer);
                assert!(!pb.moving());
                assert!(!pb.holds_outcome());
                assert_eq!(pb.visible_scores(view.field.as_ref().unwrap()), [13, 13]);
                assert!(pb.score_cue().is_none());
            }

            // 2. Seal NY ST-058: triggers joint reveal and deciding pair playback!
            let ny_card = held_card(&app.world().resource::<Session>().game, Seat::NewYork, 58);
            let sub = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::NewYork)
                .submission(Action::PlayCard { card: ny_card });
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .submit(sub)
                .unwrap();
            app.update();

            // Measure exact arrival times and total duration from the planned sequence.
            let (arrivals, total_duration) = {
                let pb = app.world().resource::<Playback>();
                assert!(pb.moving(), "Deciding pair must start playback");
                assert!(pb.holds_outcome(), "Deciding pair must hold final outcome");
                let seq = pb.sequence.as_ref().unwrap();
                let mut offset = 0.0_f32;
                let mut arrivals = Vec::new();
                for beat in &seq.beats {
                    for track in &beat.runners {
                        if track.scores() {
                            arrivals.push((beat.resolution.seat, offset + track.finish_time));
                        }
                    }
                    offset += beat.total_duration();
                }
                (arrivals, offset)
            };
            assert_eq!(
                arrivals.len(),
                4,
                "Deciding pair must have 4 scoring arrivals (NY +1, SF +1, SF +1, SF +2); total_duration={total_duration:.3}s"
            );

            // Step through each of the 4 arrivals: frame-before keeps previous score;
            // first rendered frame at/after arrival updates score & tally identically.
            let expected = [
                ([13_u16, 13], [13_u16, 14], Seat::NewYork, 1_u16),
                ([13, 14], [14, 14], Seat::SanFrancisco, 1),
                ([14, 14], [15, 14], Seat::SanFrancisco, 1),
                ([15, 14], [16, 14], Seat::SanFrancisco, 2),
            ];
            let mut clock = 0.0_f32;
            for (idx, ((seat, arrival_t), (prev_score, next_score, exp_seat, exp_tally))) in
                arrivals.iter().zip(expected).enumerate()
            {
                assert_eq!(*seat, exp_seat);
                let before_t = (arrival_t - 0.02).max(clock + 0.001);
                step_app(&mut app, before_t - clock);
                clock = before_t;
                {
                    let pb = app.world().resource::<Playback>();
                    let view = app.world().resource::<Session>().game.observe(viewer);
                    let field = view.field.as_ref().unwrap();
                    assert_eq!(
                        pb.visible_scores(field),
                        prev_score,
                        "Seat {:?} frame before arrival #{idx} must still show {:?}",
                        viewer,
                        prev_score
                    );
                    assert!(
                        pb.holds_outcome(),
                        "Outcome must stay held before arrival #{idx}"
                    );
                    let limit = pb.visible_event_limit(&view.events);
                    assert!(
                        limit < view.events.len(),
                        "Summaries must withhold uncrossed scoring events before arrival #{idx}"
                    );
                }

                // Cross arrival_t cleanly on the next rendered frame.
                let at_t = arrival_t + 0.005;
                step_app(&mut app, at_t - clock);
                clock = at_t;
                {
                    let pb = app.world().resource::<Playback>();
                    let view = app.world().resource::<Session>().game.observe(viewer);
                    let field = view.field.as_ref().unwrap();
                    assert_eq!(
                        pb.visible_scores(field),
                        next_score,
                        "Seat {:?} first frame at arrival #{idx} must show {:?}",
                        viewer,
                        next_score
                    );
                    let cue = pb
                        .score_cue()
                        .expect("Score cue must be active on arrival frame");
                    assert_eq!(cue.runs, next_score);
                    assert_eq!(cue.scorer, exp_seat);
                    assert_eq!(cue.tally, exp_tally);
                    assert!((cue.opacity - 1.0).abs() < 1e-4);
                }
            }

            // Finish remaining playback (if any) without adding any cue hold.
            if clock < total_duration + 0.05 {
                step_app(&mut app, (total_duration + 0.05 - clock).max(0.01));
            }
            {
                let pb = app.world().resource::<Playback>();
                let view = app.world().resource::<Session>().game.observe(viewer);
                assert!(!pb.moving(), "Playback must settle with zero added hold");
                assert!(
                    !pb.holds_outcome(),
                    "Final outcome must release at settlement"
                );
                assert_eq!(pb.visible_scores(view.field.as_ref().unwrap()), [16, 14]);
                assert_eq!(pb.visible_event_limit(&view.events), view.events.len());
            }

            // Advance past decay tail and confirm ribbon clears cleanly.
            step_app(&mut app, 2.0);
            assert!(
                app.world().resource::<Playback>().score_cue().is_none(),
                "Cue must decay smoothly to hidden after settlement"
            );
        }
    }

    #[test]
    fn deciding_extra_pair_ui_sync_anti_spoiler_and_layout_match_from_both_seats() {
        use crate::tabletop::{
            score_ribbon::{HeaderRuns, RibbonRoot, RibbonText},
            test_support::assert_supported_ui_glyphs,
        };

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deciding-ui-13-13.json");
        let _base = seed_61_deciding_extra_pair_checkpoint(&path);
        let pre_reveal_bytes = std::fs::read(&path).unwrap();

        let all_ui_texts = |app: &mut App| -> Vec<String> {
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .map(|t| t.0.clone())
                .collect()
        };
        let header_scores = |app: &mut App| -> [String; 2] {
            let mut out = [String::new(), String::new()];
            for (HeaderRuns(team), text) in app
                .world_mut()
                .query::<(&HeaderRuns, &Text)>()
                .iter(app.world())
            {
                out[seat_index(*team)] = text.0.clone();
            }
            out
        };
        let ribbon_state = |app: &mut App| -> (Visibility, String, String, String, Color, Color) {
            let vis = *app
                .world_mut()
                .query_filtered::<&Visibility, With<RibbonRoot>>()
                .single(app.world())
                .expect("RibbonRoot must exist on match field");
            let mut sf = String::new();
            let mut ny = String::new();
            let mut tally = String::new();
            let mut sf_color = Color::NONE;
            let mut ny_color = Color::NONE;
            for (slot, text, color) in app
                .world_mut()
                .query::<(&RibbonText, &Text, &TextColor)>()
                .iter(app.world())
            {
                match slot {
                    RibbonText::SfRuns => {
                        sf = text.0.clone();
                        sf_color = color.0;
                    }
                    RibbonText::NyRuns => {
                        ny = text.0.clone();
                        ny_color = color.0;
                    }
                    RibbonText::Tally => tally = text.0.clone(),
                    _ => {}
                }
            }
            (vis, sf, tally, ny, sf_color, ny_color)
        };

        for viewer in [Seat::SanFrancisco, Seat::NewYork] {
            let run_path = dir
                .path()
                .join(format!("ui-run-{}.json", viewer.abbreviation()));
            std::fs::write(&run_path, &pre_reveal_bytes).unwrap();
            let game = Game::open_game_one(&run_path, Some(61)).unwrap();
            let mut app = setup_motion_app(game, viewer);

            // Resize primary window to 1080x720 to test compact canonical layout too.
            app.world_mut()
                .query::<&mut Window>()
                .single_mut(app.world_mut())
                .unwrap()
                .resolution
                .set(1080., 720.);
            app.update();

            // 1. Seal SF ST-015: commitments stay sealed, header stays 13-13, ribbon hidden.
            let sf_card = held_card(
                &app.world().resource::<Session>().game,
                Seat::SanFrancisco,
                15,
            );
            let sub = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco)
                .submission(Action::PlayCard { card: sf_card });
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .submit(sub)
                .unwrap();
            app.update();
            assert_eq!(header_scores(&mut app), ["SF  13", "NY  13"]);
            assert_eq!(ribbon_state(&mut app).0, Visibility::Hidden);

            // 2. Seal NY ST-058: triggers joint reveal.
            let ny_card = held_card(&app.world().resource::<Session>().game, Seat::NewYork, 58);
            let sub = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::NewYork)
                .submission(Action::PlayCard { card: ny_card });
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .submit(sub)
                .unwrap();
            app.update();

            // Verify ribbon geometry is below stadium, disjoint from stadium, Joint reveal, and faces,
            // and SF is strictly left of NY for both viewing seats.
            {
                let layout = *app
                    .world_mut()
                    .query::<&field::Layout>()
                    .single(app.world())
                    .unwrap();
                let stadium = layout.stadium();
                let ribbon = layout.score_ribbon().expect("match layout has ribbon");
                assert!(
                    ribbon.min.y >= stadium.max.y + 3.0,
                    "Ribbon top ({}) must leave >= 3px BOARD clearance below stadium ({})",
                    ribbon.min.y,
                    stadium.max.y
                );
                let (root_node, root_pick) = app
                    .world_mut()
                    .query_filtered::<(&Node, &Pickable), With<RibbonRoot>>()
                    .single(app.world())
                    .unwrap();
                assert_eq!(*root_pick, Pickable::IGNORE);
                assert_eq!(root_node.left, Val::Px(ribbon.min.x));
                assert_eq!(root_node.top, Val::Px(ribbon.min.y));

                // Verify SF stays left and NY stays right in the ribbon for either viewing seat,
                // and verify disjointness against Joint reveal, draw_faces, and the right panel.
                let mut slot_lefts = [0.0_f32; 5];
                for (slot, parent) in app
                    .world_mut()
                    .query::<(&RibbonText, &ChildOf)>()
                    .iter(app.world())
                {
                    let cell = app.world().get::<Node>(parent.parent()).unwrap();
                    let Val::Px(left) = cell.left else {
                        panic!("Ribbon slot must have pixel left offset");
                    };
                    let idx = match slot {
                        RibbonText::SfLabel => 0,
                        RibbonText::SfRuns => 1,
                        RibbonText::Tally => 2,
                        RibbonText::NyLabel => 3,
                        RibbonText::NyRuns => 4,
                    };
                    slot_lefts[idx] = left;
                }
                assert!(
                    slot_lefts.windows(2).all(|w| w[0] < w[1]),
                    "SF must stay left of tally and NY right for seat {:?}: {slot_lefts:?}",
                    viewer
                );
                let joint_reveal = layout.rect(39., 784., 260., 30.);
                let faces_panel = layout.rect(39., 820., 1034., 254.);
                let right_panel = layout.rect(1109., 130., 789., 910.);
                assert!(
                    joint_reveal.max.x < ribbon.min.x,
                    "Joint reveal ({joint_reveal:?}) must clear ribbon ({ribbon:?})"
                );
                assert!(
                    ribbon.max.y < faces_panel.min.y,
                    "Ribbon ({ribbon:?}) must clear draw_faces ({faces_panel:?})"
                );
                assert!(
                    ribbon.max.x < right_panel.min.x,
                    "Ribbon ({ribbon:?}) must clear right panel ({right_panel:?})"
                );
            }

            let (arrivals, total_duration) = {
                let pb = app.world().resource::<Playback>();
                let seq = pb.sequence.as_ref().unwrap();
                let mut offset = 0.0_f32;
                let mut arrivals = Vec::new();
                for beat in &seq.beats {
                    for track in &beat.runners {
                        if track.scores() {
                            arrivals.push((beat.resolution.seat, offset + track.finish_time));
                        }
                    }
                    offset += beat.total_duration();
                }
                (arrivals, offset)
            };
            assert!(
                total_duration > 8.0 && total_duration < 10.0,
                "Expected seed-61 deciding pair duration near 8.83s, got {total_duration:.3}s"
            );

            let expected = [
                ([13_u16, 13], [13_u16, 14], "NY +1", Seat::NewYork),
                ([13, 14], [14, 14], "SF +1", Seat::SanFrancisco),
                ([14, 14], [15, 14], "SF +1", Seat::SanFrancisco),
                ([15, 14], [16, 14], "SF +2", Seat::SanFrancisco),
            ];
            let lit = Color::srgb_u8(0xFF, 0xD4, 0x7C);
            let idle = Color::srgb_u8(0xFD, 0xF0, 0xDC);

            let mut clock = 0.0_f32;
            for (idx, ((_, arrival_t), (prev, next, exp_tally, exp_seat))) in
                arrivals.iter().zip(expected).enumerate()
            {
                let before_t = (arrival_t - 0.02).max(clock + 0.001);
                step_app(&mut app, before_t - clock);
                clock = before_t;

                // Frame before arrival: previous score in header (and ribbon once visible),
                // zero outcome spoilers!
                assert_eq!(
                    header_scores(&mut app),
                    [format!("SF  {}", prev[0]), format!("NY  {}", prev[1])],
                    "seat {:?} header before arrival #{idx}",
                    viewer
                );
                let (vis, r_sf, _, r_ny, _, _) = ribbon_state(&mut app);
                if idx == 0 {
                    assert_eq!(
                        vis,
                        Visibility::Hidden,
                        "Ribbon hidden before first crossing"
                    );
                } else {
                    assert_eq!(vis, Visibility::Visible);
                    assert_eq!(r_sf, prev[0].to_string());
                    assert_eq!(r_ny, prev[1].to_string());
                }
                let texts = all_ui_texts(&mut app);
                assert!(
                    texts.iter().any(|t| t == "SF  0     NY  0"),
                    "SERIES WINS must stay 0-0 before settlement (arrival #{idx}): {texts:?}"
                );
                assert!(
                    !texts.iter().any(|t| t.contains("wins game one")
                        || t == "Game one final"
                        || t == "1 series win"),
                    "Final Scorebook / winner must not appear before settlement (arrival #{idx}): {texts:?}"
                );
                if idx < 3 {
                    assert!(
                        !texts.iter().any(|t| t.contains("scoring 2 runs")),
                        "2-run summary must wait until both runs cross (arrival #{idx}): {texts:?}"
                    );
                }

                // Exact first rendered frame at/after arrival!
                let at_t = arrival_t + 0.005;
                step_app(&mut app, at_t - clock);
                clock = at_t;

                assert_eq!(
                    header_scores(&mut app),
                    [format!("SF  {}", next[0]), format!("NY  {}", next[1])],
                    "seat {:?} header on arrival #{idx}",
                    viewer
                );
                let (vis, r_sf, r_tally, r_ny, sf_c, ny_c) = ribbon_state(&mut app);
                assert_eq!(vis, Visibility::Visible);
                assert_eq!(r_sf, next[0].to_string());
                assert_eq!(r_ny, next[1].to_string());
                assert_eq!(r_tally, exp_tally);
                if exp_seat == Seat::SanFrancisco {
                    assert_eq!(sf_c, lit);
                    assert_eq!(ny_c, idle);
                } else {
                    assert_eq!(sf_c, idle);
                    assert_eq!(ny_c, lit);
                }
                assert_supported_ui_glyphs(app.world_mut());
            }

            // Settle remaining sequence (if any) without added cue hold.
            if clock < total_duration + 0.05 {
                step_app(&mut app, (total_duration + 0.05 - clock).max(0.01));
            }
            let settled_texts = all_ui_texts(&mut app);
            assert_eq!(header_scores(&mut app), ["SF  16", "NY  14"]);
            assert!(
                settled_texts.iter().any(|t| t == "SF  1     NY  0"),
                "SERIES WINS must tick to 1-0 at settlement: {settled_texts:?}"
            );
            assert!(
                settled_texts
                    .iter()
                    .any(|t| t == "San Francisco wins game one."),
                "Winner wording must appear at settlement: {settled_texts:?}"
            );
            assert!(
                settled_texts.iter().any(|t| t == "Game one final"),
                "Game one final prompt must appear at settlement: {settled_texts:?}"
            );
            assert!(
                settled_texts.iter().any(|t| t == "16 runs")
                    && settled_texts.iter().any(|t| t == "14 runs"),
                "Final Scorebook rows must appear at settlement: {settled_texts:?}"
            );
            assert_supported_ui_glyphs(app.world_mut());

            // Exact-replay reopen lands on the exact committed score/result with ribbon hidden.
            let reopened = Game::open_game_one(&run_path, Some(61)).unwrap();
            let mut reopen_app = setup_motion_app(reopened, viewer);
            assert_eq!(header_scores(&mut reopen_app), ["SF  16", "NY  14"]);
            assert_eq!(ribbon_state(&mut reopen_app).0, Visibility::Hidden);
            let reopen_texts = all_ui_texts(&mut reopen_app);
            assert!(reopen_texts.iter().any(|t| t == "SF  1     NY  0"));
            assert!(
                reopen_texts
                    .iter()
                    .any(|t| t == "San Francisco wins game one.")
            );
        }
    }

    #[test]
    fn single_frame_jump_crossing_multiple_beats_and_arrivals_credits_each_run_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jump-13-13.json");
        let _ = seed_61_deciding_extra_pair_checkpoint(&path);
        let game = Game::open_game_one(&path, Some(61)).unwrap();
        let mut app = setup_motion_app(game, Seat::SanFrancisco);

        for (seat, serial) in [(Seat::SanFrancisco, 15), (Seat::NewYork, 58)] {
            let card = held_card(&app.world().resource::<Session>().game, seat, serial);
            let sub = app
                .world()
                .resource::<Session>()
                .game
                .observe(seat)
                .submission(Action::PlayCard { card });
            app.world_mut()
                .resource_mut::<Session>()
                .game
                .submit(sub)
                .unwrap();
            app.update();
        }

        // Single huge frame crossing NY's 13-14 AND SF's 14-14 across two beats.
        step_app(&mut app, 6.0);
        {
            let pb = app.world().resource::<Playback>();
            let view = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco);
            assert_eq!(pb.visible_scores(view.field.as_ref().unwrap()), [14, 14]);
            let cue = pb.score_cue().expect("cue visible after multi-beat jump");
            assert_eq!(cue.runs, [14, 14]);
            assert_eq!(cue.scorer, Seat::SanFrancisco);
            assert_eq!(cue.tally, 1);
        }

        // Single huge frame crossing BOTH runs of SF's final 2-run hit (14-14 -> 16-14) to settlement.
        step_app(&mut app, 4.0);
        {
            let pb = app.world().resource::<Playback>();
            let view = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco);
            assert!(!pb.moving());
            assert_eq!(pb.visible_scores(view.field.as_ref().unwrap()), [16, 14]);
            let cue = pb.score_cue().expect("final cue visible on arrival frame");
            assert_eq!(cue.runs, [16, 14]);
            assert_eq!(cue.scorer, Seat::SanFrancisco);
            assert_eq!(cue.tally, 2);
        }
    }
}
