//! Modular hit-route planning and presentation-only RNG for batted balls,
//! bat swings and defensive glove returns.
//!
//! Each hit kind owns its own submodule (`singles`, `doubles`, `triples`, `homers`)
//! so Wave 4 tickets (#86–#89) can extend families independently on top of the
//! shared `HitRoute`, `BallLeg`, `GloveAppearance`, `PresentationRng` and
//! `geometry` primitives.
pub(in crate::tabletop) mod doubles;
pub(in crate::tabletop) mod geometry;
pub(in crate::tabletop) mod homers;
pub(in crate::tabletop) mod singles;
pub(in crate::tabletop) mod triples;

use crate::tabletop::equipment::{BALL_RADIUS_M, BAT_STRIKE_OFFSET_M};
use baseball_highlights_unfolded::{Diamond, Hit, PlayResolution, ResolutionKind, Runner, Seat};
use bevy::prelude::*;
use std::f32::consts::PI;

/// Contact tick in seconds from beat start (frame 18 at 30 fps in the corrected study).
pub(in crate::tabletop) const CONTACT_SECS: f32 = 0.600;
/// Pitch release time from the mound in seconds.
pub(in crate::tabletop) const PITCH_START_SECS: f32 = 0.150;
/// Bat follow-through hide time in seconds.
pub(in crate::tabletop) const BAT_END_SECS: f32 = 0.870;
/// Brief occlusion while the ball sits inside the recessed glove pocket.
pub(in crate::tabletop) const POCKET_HOLD_SECS: f32 = 0.110;
/// Ball elevation over home plate at bat contact, in Harbor Arcade meters.
pub(in crate::tabletop) const BALL_CONTACT_Y_M: f32 = 3.20;
/// Pitch release elevation at the mound, in Harbor Arcade meters.
pub(in crate::tabletop) const PITCH_RELEASE_Y_M: f32 = 4.40;
/// Ground shadow disc elevation above turf to prevent z-fighting.
const SHADOW_Y_M: f32 = 0.08;

/// Deterministic presentation-only PRNG seeded solely from stable public play
/// identity so both seats see the exact same batted-ball play without touching
/// authoritative card RNG.
#[derive(Clone, Copy, Debug)]
pub(in crate::tabletop) struct PresentationRng {
    state: u64,
}

impl PresentationRng {
    pub(in crate::tabletop) fn from_seed(seed: u64) -> Self {
        let state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state }
    }

    pub(in crate::tabletop) fn from_occurrence(
        game_number: u8,
        resolution: &PlayResolution,
    ) -> Self {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x1000_0000_01B3);
        };
        mix(u64::from(game_number));
        mix(u64::from(resolution.occurrence));
        mix(u64::from(resolution.seat == Seat::NewYork));
        match resolution.kind {
            ResolutionKind::Hit { threat } => {
                mix(1);
                mix(u64::from(threat.target.card.identity.serial()));
                mix(u64::from(threat.target.card.instance));
                mix(u64::from(threat.target.number));
                mix(hit_discriminant(threat.hit));
            }
            ResolutionKind::ImmediateHit { card, hit, clutch } => {
                mix(2);
                mix(u64::from(card.identity.serial()));
                mix(u64::from(card.instance));
                mix(u64::from(clutch));
                mix(hit_discriminant(hit));
            }
            ResolutionKind::RunnersRemoved { .. } => {
                mix(3);
            }
        }
        Self::from_seed(h)
    }

    pub(in crate::tabletop) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform sample in `[0.0, 1.0)`.
    pub(in crate::tabletop) fn unit(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1_u32 << 24) as f32)
    }

    /// Uniform sample in `[lo, hi]`.
    pub(in crate::tabletop) fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    pub(in crate::tabletop) fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }

    pub(in crate::tabletop) fn weighted_index(&mut self, weights: &[f32]) -> usize {
        let total: f32 = weights.iter().copied().sum();
        if total <= 0.0 {
            return 0;
        }
        let draw = self.unit() * total;
        let mut acc = 0.0;
        for (idx, &w) in weights.iter().enumerate() {
            acc += w;
            if draw < acc {
                return idx;
            }
        }
        weights.len().saturating_sub(1)
    }
}

fn hit_discriminant(hit: Hit) -> u64 {
    match hit {
        Hit::Single => 1,
        Hit::Double => 2,
        Hit::Triple => 3,
        Hit::HomeRun => 4,
        Hit::Walk => 5,
    }
}

/// Public context available when sampling a hit route for a committed box.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // `before_diamonds` / `after_diamonds` used by #87/#89 eligibility checks.
pub(in crate::tabletop) struct RouteContext<'a> {
    pub(in crate::tabletop) game_number: u8,
    pub(in crate::tabletop) resolution: &'a PlayResolution,
    pub(in crate::tabletop) before_diamonds: &'a [Diamond; 2],
    pub(in crate::tabletop) after_diamonds: &'a [Diamond; 2],
}

impl RouteContext<'_> {
    pub(in crate::tabletop) fn hit(&self) -> Option<Hit> {
        match self.resolution.kind {
            ResolutionKind::Hit { threat } => Some(threat.hit),
            ResolutionKind::ImmediateHit { hit, .. } => Some(hit),
            ResolutionKind::RunnersRemoved { .. } => None,
        }
    }

    #[allow(dead_code)] // Consumed by Wave 4 (#87/#89) eligibility checks.
    pub(in crate::tabletop) fn batter(&self) -> Option<Runner> {
        self.resolution
            .advances
            .iter()
            .find(|a| a.from_base.is_none())
            .map(|a| a.runner)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // `Carom` consumed by #87/#88/#89 wall/pole hits.
pub(in crate::tabletop) enum LegKind {
    /// Initial batted flight from home plate to first interaction.
    Flight,
    /// Turf hop or ground roll between bounces and pickup.
    Bounce,
    /// Rebound off the outfield wall or foul pole.
    Carom,
    /// Fielder throw to cutoff, relay or base glove.
    Throw,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tabletop) struct BallLeg {
    pub(in crate::tabletop) kind: LegKind,
    pub(in crate::tabletop) start: Vec3,
    pub(in crate::tabletop) end: Vec3,
    /// Parabolic vertical lift above the linear chord, in meters (`4 * lift * u * (1 - u)`).
    pub(in crate::tabletop) lift_m: f32,
    pub(in crate::tabletop) start_time: f32,
    pub(in crate::tabletop) duration: f32,
}

impl BallLeg {
    pub(in crate::tabletop) fn end_time(&self) -> f32 {
        self.start_time + self.duration
    }

    pub(in crate::tabletop) fn sample(&self, t: f32) -> Vec3 {
        let u = if self.duration > 1e-6 {
            ((t - self.start_time) / self.duration).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let base = self.start.lerp(self.end, u);
        base + Vec3::Y * (4.0 * self.lift_m * u * (1.0 - u))
    }
}

/// One defensive glove appearance (primary fielder, relay/cutoff fielder, or 1B receiver).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tabletop) struct GloveAppearance {
    pub(in crate::tabletop) approach_from: Vec3,
    /// Exact pocket anchor point where the ball enters and (on pickup) originates its return.
    pub(in crate::tabletop) pocket_pos: Vec3,
    pub(in crate::tabletop) face_target: Vec3,
    pub(in crate::tabletop) appear_time: f32,
    pub(in crate::tabletop) catch_time: f32,
    pub(in crate::tabletop) hide_time: f32,
    /// If `Some(until)`, the ball is occluded inside this glove's recessed pocket on `[catch_time, until)`.
    pub(in crate::tabletop) pocket_occlude_until: Option<f32>,
}

/// Complete presentation route for one batted ball (pitch -> contact -> legs -> gloves).
#[derive(Clone, Debug, PartialEq)]
pub(in crate::tabletop) struct HitRoute {
    pub(in crate::tabletop) family: &'static str,
    /// Outgoing fair bearing in degrees from center (`-45` LF line .. `+45` RF line).
    pub(in crate::tabletop) bearing_deg: f32,
    /// Beat time when barrel meets pitched ball over home (`0.600` s).
    pub(in crate::tabletop) contact_time: f32,
    /// Beat time when ball first contacts turf, wall, or pole (`None` for over-fence HRs).
    pub(in crate::tabletop) first_bounce_time: Option<f32>,
    /// Beat time when the primary fielder collects the ball (`None` for over-fence / award balls).
    pub(in crate::tabletop) pickup_time: Option<f32>,
    /// Exact world-space pickup pocket point (`None` for over-fence / award balls).
    pub(in crate::tabletop) pickup_pocket: Option<Vec3>,
    /// Optional time range `(fade_start, fade_end)` for fence-clearing homers (#89).
    pub(in crate::tabletop) fence_fade: Option<(f32, f32)>,
    pub(in crate::tabletop) legs: Vec<BallLeg>,
    pub(in crate::tabletop) gloves: Vec<GloveAppearance>,
    pub(in crate::tabletop) end_time: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tabletop) struct BallSample {
    pub(in crate::tabletop) transform: Transform,
    pub(in crate::tabletop) visible: bool,
    pub(in crate::tabletop) shadow_transform: Transform,
    pub(in crate::tabletop) shadow_visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tabletop) struct BatSample {
    pub(in crate::tabletop) transform: Transform,
    /// World-space center of the thick outer honey-maple barrel striking region.
    pub(in crate::tabletop) strike_point: Vec3,
    pub(in crate::tabletop) visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tabletop) struct GloveSample {
    pub(in crate::tabletop) transform: Transform,
    pub(in crate::tabletop) visible: bool,
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl HitRoute {
    pub(in crate::tabletop) fn home_contact_pos() -> Vec3 {
        Vec3::new(0.0, BALL_CONTACT_Y_M, 0.0)
    }

    pub(in crate::tabletop) fn pitch_start_pos() -> Vec3 {
        let mut p = geometry::field_point(0.0, geometry::MOUND_DIST_FT, 0.0);
        p.y = PITCH_RELEASE_Y_M;
        p
    }

    /// Sample the baseball and its ground shadow at beat time `t`.
    pub(in crate::tabletop) fn sample_ball(&self, t: f32) -> BallSample {
        let hidden = |pos: Vec3| BallSample {
            transform: Transform::from_translation(pos),
            visible: false,
            shadow_transform: Transform::from_xyz(pos.x, SHADOW_Y_M, pos.z),
            shadow_visible: false,
        };

        if t < PITCH_START_SECS {
            return hidden(Self::pitch_start_pos());
        }

        // Pitch from mound to home plate meeting the barrel at `contact_time`.
        if t < self.contact_time {
            let u = ((t - PITCH_START_SECS) / (self.contact_time - PITCH_START_SECS).max(1e-4))
                .clamp(0.0, 1.0);
            let start = Self::pitch_start_pos();
            let end = Self::home_contact_pos();
            let pos = start.lerp(end, u) + Vec3::Y * (0.65 * 4.0 * u * (1.0 - u));
            let spin = Quat::from_rotation_x(-u * 6.0 * PI);
            return ball_with_shadow(pos, spin, 1.0);
        }

        // Brief occlusion inside any glove's recessed pocket.
        for glove in &self.gloves {
            if let Some(until) = glove.pocket_occlude_until
                && t >= glove.catch_time
                && t < until
            {
                return hidden(glove.pocket_pos);
            }
        }

        // Active outgoing / bounce / throw leg.
        let Some(last) = self.legs.last() else {
            return hidden(Self::home_contact_pos());
        };
        if t >= last.end_time() {
            return hidden(last.end);
        }

        let leg = self
            .legs
            .iter()
            .find(|leg| t >= leg.start_time && t <= leg.end_time())
            .or_else(|| self.legs.iter().rfind(|leg| t >= leg.start_time))
            .unwrap_or(last);
        let pos = leg.sample(t);

        let scale = if let Some((fade_start, fade_end)) = self.fence_fade {
            if t >= fade_end {
                return hidden(pos);
            }
            if t > fade_start {
                let remain = 1.0 - ((t - fade_start) / (fade_end - fade_start)).clamp(0.0, 1.0);
                if remain <= 0.04 {
                    return hidden(pos);
                }
                remain
            } else {
                1.0
            }
        } else {
            1.0
        };

        let elapsed_since_contact = (t - self.contact_time).max(0.0);
        let spin = Quat::from_euler(
            EulerRot::XYZ,
            elapsed_since_contact * 14.0,
            elapsed_since_contact * 5.0,
            0.0,
        );
        ball_with_shadow(pos, spin, scale)
    }

    /// Sample the honey-maple bat pose at beat time `t`.
    /// The bat is posed strictly from `self.bearing_deg` so the thick outer barrel
    /// meets the ball over home at `self.contact_time` and sweeps outward toward
    /// the sampled outgoing direction (never backwards toward the viewer).
    pub(in crate::tabletop) fn sample_bat(&self, t: f32) -> BatSample {
        let a = self.bearing_deg.to_radians();
        // Right-handed batter (3B box) for left/center spray; left-handed (1B box) for right spray.
        let (phi_contact, swing_sign) = if self.bearing_deg <= 0.0 {
            (-a, 1.0_f32)
        } else {
            (PI - a, -1.0_f32)
        };

        let contact_pos = Self::home_contact_pos();
        let barrel_at_contact = Vec3::new(phi_contact.cos(), 0.0, -phi_contact.sin());
        let grip_pos = contact_pos - barrel_at_contact * BAT_STRIKE_OFFSET_M;

        // Angle offset relative to `phi_contact` (in radians):
        //   load: [-76 deg .. -84 deg] -> swing: accelerates to 0 deg at contact_time -> follow-through to +68 deg.
        let load_end = 0.28_f32.min(self.contact_time * 0.5);
        let delta_deg = if t < load_end {
            let u = smoothstep(0.0, load_end, t);
            -76.0 - 8.0 * u
        } else if t <= self.contact_time {
            let u = ((t - load_end) / (self.contact_time - load_end).max(1e-4)).clamp(0.0, 1.0);
            // Smooth acceleration into peak barrel speed right at contact (u = 1 -> 0 deg).
            let swing = u * u * (2.0 - u * 0.65) / 1.35;
            -84.0 * (1.0 - swing)
        } else {
            let u = ((t - self.contact_time) / (BAT_END_SECS - self.contact_time).max(1e-4))
                .clamp(0.0, 1.0);
            // Smooth deceleration into follow-through matching outgoing momentum.
            let follow = 1.0 - (1.0 - u) * (1.0 - u);
            68.0 * follow
        };

        let phi = phi_contact + swing_sign * delta_deg.to_radians();
        // Subtle barrel elevation tilt during load/follow-through; perfectly level (0 rad) at contact!
        let tilt = if t <= self.contact_time {
            let u = ((t - load_end) / (self.contact_time - load_end).max(1e-4)).clamp(0.0, 1.0);
            0.16 * (1.0 - u)
        } else {
            let u = ((t - self.contact_time) / (BAT_END_SECS - self.contact_time).max(1e-4))
                .clamp(0.0, 1.0);
            0.22 * u
        };

        let rotation = Quat::from_rotation_y(phi) * Quat::from_rotation_z(tilt);
        let strike_point = grip_pos + rotation * Vec3::new(BAT_STRIKE_OFFSET_M, 0.0, 0.0);
        let visible = (0.0..BAT_END_SECS).contains(&t);
        BatSample {
            transform: Transform {
                translation: grip_pos,
                rotation,
                scale: Vec3::ONE,
            },
            strike_point,
            visible,
        }
    }

    /// Sample defensive glove `index` at beat time `t`.
    pub(in crate::tabletop) fn sample_glove(&self, index: usize, t: f32) -> GloveSample {
        let Some(glove) = self.gloves.get(index) else {
            return GloveSample {
                transform: Transform::IDENTITY,
                visible: false,
            };
        };
        if t < glove.appear_time || t >= glove.hide_time {
            return GloveSample {
                transform: Transform::from_translation(glove.pocket_pos),
                visible: false,
            };
        }
        let u = smoothstep(glove.appear_time, glove.catch_time, t);
        let pos = glove.approach_from.lerp(glove.pocket_pos, u);
        // Glove palm faces +Z in local Bevy space; rotate around Y to face `face_target`.
        let to_target = Vec3::new(
            glove.face_target.x - pos.x,
            0.0,
            glove.face_target.z - pos.z,
        );
        let yaw = if to_target.length_squared() > 1e-6 {
            to_target.x.atan2(to_target.z)
        } else {
            0.0
        };
        // Slight backward tilt (-14 deg) so the open H-web & dark recessed pocket read crisply
        // to the elevated home-side camera.
        let rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-14.0_f32.to_radians());
        GloveSample {
            transform: Transform {
                translation: pos,
                rotation,
                scale: Vec3::ONE,
            },
            visible: true,
        }
    }
}

fn ball_with_shadow(pos: Vec3, rotation: Quat, scale: f32) -> BallSample {
    let height_above_turf = (pos.y - BALL_RADIUS_M).max(0.0);
    let shadow_s = (1.0 / (1.0 + 0.036 * height_above_turf)).clamp(0.42, 1.12) * scale;
    BallSample {
        transform: Transform {
            translation: pos,
            rotation,
            scale: Vec3::splat(scale),
        },
        visible: true,
        shadow_transform: Transform {
            translation: Vec3::new(pos.x, SHADOW_Y_M, pos.z),
            rotation: Quat::IDENTITY,
            scale: Vec3::splat(shadow_s),
        },
        shadow_visible: true,
    }
}

/// Summary of the immediately preceding routed hit in public game history,
/// used for deterministic mild repeat avoidance across consecutive batted balls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tabletop) struct PreviousRoute {
    pub(in crate::tabletop) family: &'static str,
    pub(in crate::tabletop) bearing_deg: f32,
}

impl PreviousRoute {
    pub(in crate::tabletop) fn from_route(route: &HitRoute) -> Self {
        Self {
            family: route.family,
            bearing_deg: route.bearing_deg,
        }
    }

    /// Ten-degree bearing sector index `0..=8` covering `[-45, -35) .. [+35, +45]`.
    pub(in crate::tabletop) fn bearing_sector(bearing_deg: f32) -> usize {
        (((bearing_deg.clamp(-45.0, 45.0) + 45.0) / 10.0).floor() as usize).min(8)
    }

    /// True when `candidate` repeats both the same family and the same
    /// ten-degree bearing sector as the prior routed hit.
    pub(in crate::tabletop) fn repeats(self, candidate: &HitRoute) -> bool {
        self.family == candidate.family
            && Self::bearing_sector(self.bearing_deg) == Self::bearing_sector(candidate.bearing_deg)
    }
}

fn plan_for_hit(hit: Hit, ctx: RouteContext<'_>, rng: &mut PresentationRng) -> Option<HitRoute> {
    match hit {
        Hit::Single => singles::plan(ctx, rng),
        Hit::Double => doubles::plan(ctx, rng),
        Hit::Triple => triples::plan(ctx, rng),
        Hit::HomeRun => homers::plan(ctx, rng),
        Hit::Walk => None,
    }
}

/// Plan the presentation `HitRoute` for one committed `PlayResolution`,
/// applying mild repeat avoidance against `previous` when present.
/// Walks and runner removals return `None` (no pitch, bat swing or ball flight).
pub(in crate::tabletop) fn plan_route_with_previous(
    ctx: RouteContext<'_>,
    previous: Option<PreviousRoute>,
) -> Option<HitRoute> {
    let hit = ctx.hit()?;
    let mut rng = PresentationRng::from_occurrence(ctx.game_number, ctx.resolution);
    let first = plan_for_hit(hit, ctx, &mut rng)?;
    if let Some(prev) = previous
        && prev.repeats(&first)
        && let Some(resampled) = plan_for_hit(hit, ctx, &mut rng)
    {
        return Some(resampled);
    }
    Some(first)
}

/// Plan the presentation `HitRoute` for one committed `PlayResolution` without
/// prior-hit context.
#[cfg(test)]
pub(in crate::tabletop) fn plan_route(ctx: RouteContext<'_>) -> Option<HitRoute> {
    plan_route_with_previous(ctx, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use baseball_highlights_unfolded::{Card, HitBox, RunnerAdvance, RunnerSpeed, Threat};

    fn single_resolution(occurrence: u32, seat: Seat, box_num: u8) -> PlayResolution {
        let batter = Runner {
            card: Card {
                identity: "FA-067".parse().unwrap(),
                instance: 1,
            },
            speed: RunnerSpeed::Average,
        };
        PlayResolution {
            occurrence,
            seat,
            kind: ResolutionKind::Hit {
                threat: Threat {
                    target: HitBox {
                        card: batter.card,
                        number: box_num,
                    },
                    hit: Hit::Single,
                    batter,
                },
            },
            advances: vec![RunnerAdvance {
                runner: batter,
                from_base: None,
                to_base: Some(1),
            }],
            removed: [None; 3],
            runs: 0,
            diamonds: [Diamond::default(); 2],
        }
    }

    #[test]
    fn single_route_pitches_meets_barrel_at_0_600s_bounces_before_pickup_occludes_and_returns_from_pocket()
     {
        let before = [Diamond::default(); 2];
        let after = [Diamond::default(); 2];
        let res = single_resolution(1, Seat::NewYork, 1);
        let ctx = RouteContext {
            game_number: 2,
            resolution: &res,
            before_diamonds: &before,
            after_diamonds: &after,
        };
        let route = plan_route(ctx).expect("Single must plan a full HitRoute");

        // Exact 0.600 s contact tick.
        assert!((route.contact_time - 0.600).abs() < 1e-6);

        // Pitch starts at mound and arrives at home contact position at 0.600 s.
        let pitch_start = route.sample_ball(PITCH_START_SECS);
        assert!(pitch_start.visible);
        assert!(
            pitch_start
                .transform
                .translation
                .distance(HitRoute::pitch_start_pos())
                < 1e-3
        );
        let at_contact = route.sample_ball(route.contact_time);
        assert!(at_contact.visible);
        assert!(
            at_contact
                .transform
                .translation
                .distance(HitRoute::home_contact_pos())
                < 1e-3
        );

        // Bat thick outer barrel meets the ball over home at 0.600 s and sweeps strictly
        // toward the sampled outgoing bearing (never backwards toward viewer +Z!).
        let bat_contact = route.sample_bat(route.contact_time);
        assert!(bat_contact.visible);
        assert!(
            bat_contact
                .strike_point
                .distance(at_contact.transform.translation)
                < 1e-3,
            "Barrel strike point must meet ball at contact: {:?}",
            bat_contact.strike_point
        );
        let bat_prev = route.sample_bat(route.contact_time - 0.010);
        let bat_next = route.sample_bat(route.contact_time + 0.010);
        let barrel_vel = Vec3::new(
            bat_next.strike_point.x - bat_prev.strike_point.x,
            0.0,
            bat_next.strike_point.z - bat_prev.strike_point.z,
        )
        .normalize();
        let out_dir = geometry::bearing_dir(route.bearing_deg);
        assert!(
            barrel_vel.dot(out_dir) > 0.99,
            "Barrel must sweep toward outgoing flight {out_dir:?}, got {barrel_vel:?}"
        );
        assert!(
            barrel_vel.z < 0.0,
            "Barrel must sweep out into the field (-Z), never backwards toward viewer (+Z)"
        );

        // Bounce occurs strictly BEFORE pickup (never caught on the full!).
        let first_bounce = route
            .first_bounce_time
            .expect("Single must record turf first bounce");
        let pickup_time = route.pickup_time.expect("Single must record glove pickup");
        let pickup_pocket = route
            .pickup_pocket
            .expect("Single must record exact pickup pocket");
        assert!(
            first_bounce > route.contact_time && first_bounce < pickup_time,
            "Bounce ({first_bounce}) must happen after contact and strictly before pickup ({pickup_time})"
        );
        let bounce_sample = route.sample_ball(first_bounce);
        assert!(
            (bounce_sample.transform.translation.y - BALL_RADIUS_M).abs() < 0.15,
            "Ball must touch turf at first bounce: y={}",
            bounce_sample.transform.translation.y
        );

        // At pickup, ball is occluded briefly inside the recessed glove pocket, then
        // reappears at the EXACT pickup pocket point to originate the return throw.
        let occluded = route.sample_ball(pickup_time + POCKET_HOLD_SECS * 0.5);
        assert!(
            !occluded.visible,
            "Ball must be occluded inside recessed glove pocket during hold"
        );
        let fielder = route.sample_glove(0, pickup_time + POCKET_HOLD_SECS * 0.5);
        assert!(fielder.visible);
        assert!(fielder.transform.translation.distance(pickup_pocket) < 1e-3);

        let return_leg = route
            .legs
            .iter()
            .find(|leg| leg.kind == LegKind::Throw)
            .expect("Single must include a return throw leg");
        assert!(
            return_leg.start.distance(pickup_pocket) < 1e-4,
            "Return throw must originate at exact pickup pocket"
        );
        assert!(
            return_leg.start_time >= pickup_time + POCKET_HOLD_SECS - 1e-4,
            "Return throw must start after pocket occlusion"
        );
        let after_release = route.sample_ball(return_leg.start_time + 0.005);
        assert!(after_release.visible);
        assert!(after_release.shadow_visible);
        assert!(after_release.transform.translation.distance(pickup_pocket) < 1.5);
    }

    #[test]
    fn bat_sweeps_toward_sampled_bearing_across_entire_fair_fan() {
        let before = [Diamond::default(); 2];
        let after = [Diamond::default(); 2];
        let res = single_resolution(1, Seat::SanFrancisco, 1);
        let mut route = plan_route(RouteContext {
            game_number: 1,
            resolution: &res,
            before_diamonds: &before,
            after_diamonds: &after,
        })
        .expect("Single plans a route");

        for deg in [-45, -30, -15, 0, 15, 30, 45] {
            route.bearing_deg = deg as f32;
            let c = route.sample_bat(route.contact_time);
            assert!(
                c.strike_point.distance(HitRoute::home_contact_pos()) < 1e-3,
                "Bearing {deg}: barrel strike point missed home plate"
            );
            let prev = route.sample_bat(route.contact_time - 0.008);
            let next = route.sample_bat(route.contact_time + 0.008);
            let vel = Vec3::new(
                next.strike_point.x - prev.strike_point.x,
                0.0,
                next.strike_point.z - prev.strike_point.z,
            )
            .normalize();
            let expected = geometry::bearing_dir(deg as f32);
            assert!(
                vel.dot(expected) > 0.99,
                "Bearing {deg}: barrel velocity {vel:?} diverged from outgoing {expected:?}"
            );
            assert!(vel.z < 0.0, "Bearing {deg}: barrel swept backwards (+Z)");
        }
    }

    #[test]
    fn presentation_rng_is_deterministic_per_occurrence_and_suppresses_walks() {
        let before = [Diamond::default(); 2];
        let after = [Diamond::default(); 2];
        let res_a = single_resolution(4, Seat::NewYork, 1);
        let res_b = single_resolution(5, Seat::NewYork, 2);

        let route_seat1 = plan_route(RouteContext {
            game_number: 2,
            resolution: &res_a,
            before_diamonds: &before,
            after_diamonds: &after,
        })
        .unwrap();
        let route_seat2 = plan_route(RouteContext {
            game_number: 2,
            resolution: &res_a,
            before_diamonds: &before,
            after_diamonds: &after,
        })
        .unwrap();
        assert_eq!(
            route_seat1, route_seat2,
            "Same occurrence must replay identically across both seats"
        );

        let route_next = plan_route(RouteContext {
            game_number: 2,
            resolution: &res_b,
            before_diamonds: &before,
            after_diamonds: &after,
        })
        .unwrap();
        assert_ne!(
            route_seat1.bearing_deg, route_next.bearing_deg,
            "Subsequent occurrences should vary naturally"
        );

        // Walks never get a bat swing or ball flight.
        let mut walk_res = res_a;
        walk_res.kind = ResolutionKind::ImmediateHit {
            card: Card {
                identity: "ST-015".parse().unwrap(),
                instance: 1,
            },
            hit: Hit::Walk,
            clutch: false,
        };
        assert!(
            plan_route(RouteContext {
                game_number: 2,
                resolution: &walk_res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .is_none(),
            "Walk must not plan bat contact or ball flight"
        );
    }

    #[test]
    fn mild_repeat_avoidance_resamples_only_same_family_and_sector_deterministically() {
        let before = [Diamond::default(); 2];
        let after = [Diamond::default(); 2];
        let res = single_resolution(7, Seat::NewYork, 1);
        let ctx = RouteContext {
            game_number: 2,
            resolution: &res,
            before_diamonds: &before,
            after_diamonds: &after,
        };

        let baseline = plan_route_with_previous(ctx, None).expect("single route");
        let base_sector = PreviousRoute::bearing_sector(baseline.bearing_deg);

        // Same family + different bearing sector keeps the baseline draw untouched (mild).
        let other_sector_bearing = if base_sector < 4 { 30.0 } else { -30.0 };
        let same_family_other_sector = PreviousRoute {
            family: baseline.family,
            bearing_deg: other_sector_bearing,
        };
        assert_eq!(
            plan_route_with_previous(ctx, Some(same_family_other_sector)).unwrap(),
            baseline,
            "Same family in a different sector must not trigger resampling"
        );

        // Different family + same bearing sector also keeps the baseline draw untouched.
        let other_family = if baseline.family == "Soft flare" {
            "Clean outfield liner"
        } else {
            "Soft flare"
        };
        let other_family_same_sector = PreviousRoute {
            family: other_family,
            bearing_deg: baseline.bearing_deg,
        };
        assert_eq!(
            plan_route_with_previous(ctx, Some(other_family_same_sector)).unwrap(),
            baseline,
            "Different family in the same sector must not trigger resampling"
        );

        // Exact same family + same 10-degree bearing sector resamples once deterministically.
        let matching_prev = PreviousRoute::from_route(&baseline);
        let avoided_a = plan_route_with_previous(ctx, Some(matching_prev)).unwrap();
        let avoided_b = plan_route_with_previous(ctx, Some(matching_prev)).unwrap();
        assert_eq!(
            avoided_a, avoided_b,
            "Mild repeat avoidance must remain byte-for-byte deterministic"
        );
        assert_ne!(
            avoided_a, baseline,
            "Matching prior (family, sector) must resample once from the occurrence stream"
        );

        // Across 1,000 consecutive singles, consecutive (family, sector) repeats stay very rare.
        let mut prev: Option<PreviousRoute> = None;
        let mut repeats = 0_usize;
        for occ in 1_u32..=1_000 {
            let step = single_resolution(occ, Seat::SanFrancisco, ((occ - 1) % 3) as u8 + 1);
            let route = plan_route_with_previous(
                RouteContext {
                    game_number: 1,
                    resolution: &step,
                    before_diamonds: &before,
                    after_diamonds: &after,
                },
                prev,
            )
            .unwrap();
            if let Some(p) = prev
                && p.repeats(&route)
            {
                repeats += 1;
            }
            prev = Some(PreviousRoute::from_route(&route));
        }
        assert!(
            repeats < 12,
            "Mild repeat avoidance should suppress consecutive (family, sector) repeats, got {repeats}/1000"
        );
    }
}
