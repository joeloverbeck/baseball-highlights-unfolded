//! Triple hit routes across all four triple families (#88):
//! long chase in the alley, drive past a diving glove, corner carom,
//! and grounder to the corner, with deep retrieval, two-throw cutoff relay
//! (outfielder -> cutoff -> third base), and batter-speed timing fit.
use super::{
    BallLeg, CONTACT_SECS, GloveAppearance, HitRoute, LegKind, POCKET_HOLD_SECS, PresentationRng,
    RouteContext, geometry,
};
use crate::tabletop::{
    equipment::{BALL_RADIUS_M, GLOVE_POCKET_Y_M},
    play_motion,
};
use baseball_highlights_unfolded::RunnerSpeed;
use bevy::prelude::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TripleKind {
    LongAlleyChase,
    DrivePastDivingGlove,
    CornerCarom,
    GrounderToCorner,
}

#[derive(Clone, Copy)]
struct TripleFamily {
    name: &'static str,
    weight: f32,
    kind: TripleKind,
    land_frac: (f32, f32),
    field_frac: (f32, f32),
}

/// Four triple families matching `spray-study.js` weights and depth/retrieval fractions.
const FAMILIES: [TripleFamily; 4] = [
    TripleFamily {
        name: "Long chase in the alley",
        weight: 40.0,
        kind: TripleKind::LongAlleyChase,
        land_frac: (0.42, 0.975),
        field_frac: (0.87, 0.992),
    },
    TripleFamily {
        name: "Drive past a diving glove",
        weight: 21.0,
        kind: TripleKind::DrivePastDivingGlove,
        land_frac: (0.12, 0.77),
        field_frac: (0.79, 0.992),
    },
    TripleFamily {
        name: "Corner carom",
        weight: 23.0,
        kind: TripleKind::CornerCarom,
        land_frac: (1.0, 1.0),
        field_frac: (0.75, 0.96),
    },
    TripleFamily {
        name: "Grounder to the corner",
        weight: 16.0,
        kind: TripleKind::GrounderToCorner,
        land_frac: (0.002, 0.30),
        field_frac: (0.87, 0.992),
    },
];

/// Minimum advance in feet from first turf contact to glove pickup on drop/line plays.
const MIN_ROLL_FT: f32 = 8.0;
/// Minimum sustained live chase duration (seconds) between first bounce/carom and pickup.
const MIN_CHASE_SECS: f32 = 0.78;
/// Clearance added to batter arrival at third base so the relay never beats the batter.
const RELAY_MARGIN_MIN_SECS: f32 = 0.22;
const RELAY_MARGIN_MAX_SECS: f32 = 0.52;

fn clamp_to_fence_section(bearing_deg: f32, drifted_deg: f32) -> f32 {
    let a = bearing_deg.clamp(-45.0, 45.0);
    for pair in geometry::FENCE_STATIONS.windows(2) {
        let (lo, _) = pair[0];
        let (hi, _) = pair[1];
        if a <= hi {
            return drifted_deg.clamp(lo, hi);
        }
    }
    drifted_deg.clamp(-45.0, 45.0)
}

fn clamp_fair_infield_point(raw: Vec3, min_ft: f32, wall_margin_ft: f32, y_m: f32) -> Vec3 {
    let bearing = raw.x.atan2(-raw.z).to_degrees().clamp(-44.0, 44.0);
    let max_ft = (geometry::wall_distance_ft(bearing) - wall_margin_ft).max(min_ft);
    let dist_ft = (raw.x.hypot(raw.z) / geometry::FEET_TO_METERS).clamp(min_ft, max_ft);
    let mut pt = geometry::field_point(bearing, dist_ft, 0.0);
    pt.y = y_m;
    pt
}

fn clamp_inside_wall(raw: Vec3, wall_margin_ft: f32, y_m: f32) -> Vec3 {
    let bearing = raw.x.atan2(-raw.z).to_degrees().clamp(-44.5, 44.5);
    let max_ft = (geometry::wall_distance_ft(bearing) - wall_margin_ft).max(10.0);
    let dist_ft = (raw.x.hypot(raw.z) / geometry::FEET_TO_METERS).min(max_ft);
    let mut pt = geometry::field_point(bearing, dist_ft, 0.0);
    pt.y = y_m;
    pt
}

/// Compute the batter's actual arrival time at third base from `ctx.resolution.advances`,
/// matching `play_motion`'s speed durations, lead-runner stagger, and non-passing clearance.
fn batter_arrival_secs(ctx: RouteContext<'_>) -> f32 {
    let mut ordered = ctx.resolution.advances.clone();
    if ordered.is_empty() {
        let speed = ctx.batter().map_or(RunnerSpeed::Average, |b| b.speed);
        return CONTACT_SECS + 3.0 * play_motion::base_duration(speed);
    }
    ordered.sort_by_key(|a| std::cmp::Reverse(a.from_base.unwrap_or(0)));

    let mut finishes: Vec<(usize, usize, f32, f32, f32)> = Vec::with_capacity(ordered.len());
    let mut batter_finish = None;

    for (idx, adv) in ordered.iter().enumerate() {
        let start_s = adv.from_base.unwrap_or(0);
        let end_s = adv.to_base.unwrap_or(4);
        let bases = end_s.saturating_sub(start_s) as f32;
        let start_t = CONTACT_SECS + idx as f32 * play_motion::LEAD_STAGGER_SECS;
        let nat_dur = bases * play_motion::base_duration(adv.runner.speed);
        let mut finish = start_t + nat_dur;

        // If a runner directly ahead is slower, the trailing runner cannot reach `end_s`
        // until the lead runner passes `end_s + MIN_RUNNER_SEPARATION`.
        if let Some(&(p_start, p_end, p_t0, p_dur, p_finish)) = finishes.last() {
            let needed = end_s as f32 + play_motion::MIN_RUNNER_SEPARATION;
            let blocker_clear_t = if needed >= p_end as f32 {
                // Virtual continuation past home plate for scoring lead runner.
                let extra_bases = (needed - p_end as f32).max(0.0);
                p_finish + extra_bases * play_motion::base_duration(ordered[idx - 1].runner.speed)
            } else {
                let p_bases = (p_end - p_start).max(1) as f32;
                let frac = ((needed - p_start as f32) / p_bases).clamp(0.0, 1.0);
                // Account conservatively for cascading blocks and trapezoid cruise (+0.08 s margin).
                let p_eff_start = p_t0.max(p_finish - p_dur);
                p_eff_start + p_dur * frac + 0.08
            };
            finish = finish.max(blocker_clear_t);
        }

        finishes.push((start_s, end_s, start_t, nat_dur, finish));
        if adv.from_base.is_none() {
            batter_finish = Some(finish);
        }
    }

    batter_finish.unwrap_or_else(|| {
        let speed = ctx.batter().map_or(RunnerSpeed::Average, |b| b.speed);
        CONTACT_SECS + 3.0 * play_motion::base_duration(speed)
    })
}

/// Plan one triple across all four triple families: mound pitch -> bat contact at
/// `0.600 s` -> long live chase (alley drop, drive past diving glove, sub-cap wall
/// carom, or corner grounder with legal post-base foul roll) -> outfielder pickup &
/// brief pocket occlusion -> cutoff/relay throw & brief pocket occlusion -> relay
/// throw to third base fitted to actual batter speed and committed advances.
pub(super) fn plan(ctx: RouteContext<'_>, rng: &mut PresentationRng) -> Option<HitRoute> {
    let weights = FAMILIES.map(|f| f.weight);
    let family = FAMILIES[rng.weighted_index(&weights)];

    let bearing_deg = match family.kind {
        TripleKind::LongAlleyChase | TripleKind::DrivePastDivingGlove => {
            if rng.chance(0.52) {
                let side = if rng.chance(0.28) { -1.0 } else { 1.0 };
                side * rng.range(10.0, 31.0)
            } else {
                rng.range(-45.0, 45.0)
            }
        }
        TripleKind::CornerCarom => {
            if rng.chance(0.42) {
                let side = if rng.chance(0.5) { -1.0 } else { 1.0 };
                side * rng.range(28.0, 45.0)
            } else {
                rng.range(-45.0, 45.0)
            }
        }
        TripleKind::GrounderToCorner => {
            if rng.chance(0.91) {
                let side = if rng.chance(0.5) { -1.0 } else { 1.0 };
                side * rng.range(36.0, 45.0)
            } else {
                rng.range(-45.0, 45.0)
            }
        }
    };

    let wall_ft = geometry::wall_distance_ft(bearing_deg);
    let drifts_foul =
        family.kind == TripleKind::GrounderToCorner && bearing_deg.abs() > 43.0 && rng.chance(0.5);

    let (first_contact, first_ft, pickup_bearing, pickup_pocket, past_bag) = match family.kind {
        TripleKind::CornerCarom => {
            // Strike the actual directional wall strictly below WALL_CAP_FT (10.6 ft).
            let wall_hit_ft = wall_ft - 2.0;
            let wall_z_ft = rng.range(3.2, 9.6);
            let wall_pt = geometry::field_point(bearing_deg, wall_hit_ft, wall_z_ft);

            let kick_mag = rng.range(3.0, 8.0);
            let kick_dir = if bearing_deg.abs() > 36.0 {
                -bearing_deg.signum()
            } else if rng.chance(0.5) {
                -1.0
            } else {
                1.0
            };
            let pick_bearing = (bearing_deg + kick_dir * kick_mag).clamp(-44.0, 44.0);
            let pick_wall_ft = geometry::wall_distance_ft(pick_bearing);
            let recovery_frac = rng.range(family.field_frac.0, family.field_frac.1);
            let pick_ft = (pick_wall_ft * recovery_frac).min(wall_hit_ft - 12.0);
            let mut pick_pt = geometry::field_point(pick_bearing, pick_ft, 0.0);
            pick_pt.y = GLOVE_POCKET_Y_M;
            (wall_pt, wall_hit_ft, pick_bearing, pick_pt, None)
        }
        TripleKind::GrounderToCorner if drifts_foul => {
            // Legal post-base foul roll: passes 1B/3B fair (>= 96 ft) before drifting foul.
            let first_ft =
                (wall_ft * rng.range(family.land_frac.0, family.land_frac.1)).clamp(3.0, 88.0);
            let mut first_pt = geometry::field_point(bearing_deg, first_ft, 0.0);
            first_pt.y = BALL_RADIUS_M;

            let past_bag_ft = (first_ft + 2.0).max(96.0);
            let mut bag_pt = geometry::field_point(bearing_deg, past_bag_ft, 0.0);
            bag_pt.y = BALL_RADIUS_M;

            let pick_bearing = bearing_deg.signum() * rng.range(45.15, 46.0);
            let line_wall_ft = geometry::wall_distance_ft(45.0 * bearing_deg.signum());
            let recovery_frac = rng
                .range(family.field_frac.0, family.field_frac.1)
                .min(0.94);
            let pick_ft = (line_wall_ft * recovery_frac).max(past_bag_ft + MIN_ROLL_FT);
            let mut pick_pt = geometry::field_point(pick_bearing, pick_ft, 0.0);
            pick_pt.y = GLOVE_POCKET_Y_M;
            (first_pt, first_ft, pick_bearing, pick_pt, Some(bag_pt))
        }
        TripleKind::LongAlleyChase
        | TripleKind::DrivePastDivingGlove
        | TripleKind::GrounderToCorner => {
            let drift_span = if family.kind == TripleKind::GrounderToCorner {
                3.5
            } else {
                5.0
            };
            let pick_bearing = clamp_to_fence_section(
                bearing_deg,
                bearing_deg + rng.range(-drift_span, drift_span),
            );
            let pick_wall_ft = geometry::wall_distance_ft(pick_bearing);
            let first_ft = (wall_ft * rng.range(family.land_frac.0, family.land_frac.1))
                .max(3.0)
                .min(pick_wall_ft * 0.975);
            let recovery_frac = rng.range(family.field_frac.0, family.field_frac.1);
            let pick_ft = (pick_wall_ft * recovery_frac)
                .max(first_ft + MIN_ROLL_FT)
                .min(pick_wall_ft * 0.992);

            let mut first_pt = geometry::field_point(bearing_deg, first_ft, 0.0);
            first_pt.y = BALL_RADIUS_M;
            let mut pick_pt = geometry::field_point(pick_bearing, pick_ft, 0.0);
            pick_pt.y = GLOVE_POCKET_Y_M;
            (first_pt, first_ft, pick_bearing, pick_pt, None)
        }
    };

    let home_contact = HitRoute::home_contact_pos();

    // Cutoff man lines up between the deep retrieval and third base.
    let cutoff_bearing =
        (pickup_bearing.clamp(-45.0, 45.0) * 0.35 + rng.range(-10.0, 10.0)).clamp(-22.0, 22.0);
    let cutoff_ft = rng.range(115.0, 175.0);
    let mut cutoff_pocket = geometry::field_point(cutoff_bearing, cutoff_ft, 0.0);
    cutoff_pocket.y = GLOVE_POCKET_Y_M + 0.30;

    // Third-base receiver stands slightly to the infield/cutoff side of 3B bag.
    let third_bag = geometry::field_point(-45.0, 90.0, 0.0);
    let to_cutoff = Vec3::new(
        cutoff_pocket.x - third_bag.x,
        0.0,
        cutoff_pocket.z - third_bag.z,
    )
    .try_normalize()
    .unwrap_or(Vec3::X);
    let third_base_pocket =
        clamp_fair_infield_point(third_bag + to_cutoff * 1.5, 82.0, 20.0, GLOVE_POCKET_Y_M);

    let first_m = first_ft * geometry::FEET_TO_METERS;
    let (flight_lift, flight_dur, hop_lifts) = match family.kind {
        TripleKind::LongAlleyChase => (
            (first_m * rng.range(0.075, 0.16)).clamp(6.5, 18.5),
            (0.55 + first_ft / 460.0 + rng.range(-0.06, 0.10)).clamp(0.70, 1.35),
            [
                rng.range(1.8, 2.8),
                rng.range(0.95, 1.45),
                rng.range(0.45, 0.75),
            ],
        ),
        TripleKind::DrivePastDivingGlove => (
            (first_m * rng.range(0.045, 0.115)).clamp(2.2, 11.5),
            (0.32 + first_ft / 440.0 + rng.range(-0.04, 0.08)).clamp(0.42, 1.08),
            [
                rng.range(1.5, 2.4),
                rng.range(0.85, 1.30),
                rng.range(0.40, 0.68),
            ],
        ),
        TripleKind::CornerCarom => (
            rng.range(13.0, 36.0) * geometry::FEET_TO_METERS,
            (0.68 + first_ft / 480.0 + rng.range(-0.06, 0.10)).clamp(0.92, 1.45),
            [
                rng.range(2.2, 3.6),
                rng.range(1.05, 1.65),
                rng.range(0.45, 0.80),
            ],
        ),
        TripleKind::GrounderToCorner => (
            rng.range(0.12, 0.65),
            (0.16 + first_ft / 290.0 + rng.range(-0.02, 0.05)).clamp(0.18, 0.48),
            [
                rng.range(1.15, 1.75),
                rng.range(0.60, 1.00),
                rng.range(0.32, 0.58),
            ],
        ),
    };

    let throw1_dist_m = pickup_pocket.distance(cutoff_pocket);
    let throw1_speed = rng.range(92.0, 112.0);
    let throw1_dur = (throw1_dist_m / throw1_speed).clamp(0.46, 0.82);
    let throw1_lift = rng.range(2.2, 4.6);

    let throw2_dist_m = cutoff_pocket.distance(third_base_pocket);
    let throw2_speed = rng.range(88.0, 108.0);
    let throw2_dur = (throw2_dist_m / throw2_speed).clamp(0.34, 0.58);
    let throw2_lift = rng.range(1.2, 2.8);

    // Fit total chase + pickup + relay timing to actual batter arrival at 3B.
    let batter_arrive = batter_arrival_secs(ctx);
    let target_third_catch =
        batter_arrive + rng.range(RELAY_MARGIN_MIN_SECS, RELAY_MARGIN_MAX_SECS);
    let relay_total = 2.0 * POCKET_HOLD_SECS + throw1_dur + throw2_dur;
    let t_first = CONTACT_SECS + flight_dur;
    let chase_dur = (target_third_catch - relay_total - t_first).max(MIN_CHASE_SECS);

    let mut legs = Vec::with_capacity(7);
    legs.push(BallLeg {
        kind: LegKind::Flight,
        start: home_contact,
        end: first_contact,
        lift_m: flight_lift,
        start_time: CONTACT_SECS,
        duration: flight_dur,
    });

    let (roll_start, t_roll_start, roll_dur) = if let Some(bag_pt) = past_bag {
        let bag_dur = (chase_dur * 0.24).clamp(0.22, 0.58);
        legs.push(BallLeg {
            kind: LegKind::Bounce,
            start: first_contact,
            end: bag_pt,
            lift_m: rng.range(0.42, 0.78),
            start_time: t_first,
            duration: bag_dur,
        });
        (bag_pt, t_first + bag_dur, (chase_dur - bag_dur).max(0.54))
    } else {
        (first_contact, t_first, chase_dur)
    };

    let hop_point = |frac: f32| -> Vec3 {
        let mut p = roll_start.lerp(pickup_pocket, frac);
        p.y = BALL_RADIUS_M;
        if family.kind == TripleKind::CornerCarom {
            p = clamp_inside_wall(p, 2.5, BALL_RADIUS_M);
        }
        p
    };
    let hop1_pt = hop_point(1.0 / 3.0);
    let hop2_pt = hop_point(2.0 / 3.0);
    let hop_durs = [roll_dur * 0.44, roll_dur * 0.32, roll_dur * 0.24];

    let t_hop1 = t_roll_start + hop_durs[0];
    let t_hop2 = t_hop1 + hop_durs[1];
    let t_pickup = t_hop2 + hop_durs[2];
    let t_outfield_release = t_pickup + POCKET_HOLD_SECS;
    let t_cutoff_catch = t_outfield_release + throw1_dur;
    let t_relay_release = t_cutoff_catch + POCKET_HOLD_SECS;
    let t_third_catch = t_relay_release + throw2_dur;
    let end_time = t_third_catch + 0.18;

    let first_chase_kind = if family.kind == TripleKind::CornerCarom {
        LegKind::Carom
    } else {
        LegKind::Bounce
    };
    legs.push(BallLeg {
        kind: first_chase_kind,
        start: roll_start,
        end: hop1_pt,
        lift_m: hop_lifts[0],
        start_time: t_roll_start,
        duration: hop_durs[0],
    });
    legs.push(BallLeg {
        kind: LegKind::Bounce,
        start: hop1_pt,
        end: hop2_pt,
        lift_m: hop_lifts[1],
        start_time: t_hop1,
        duration: hop_durs[1],
    });
    legs.push(BallLeg {
        kind: LegKind::Bounce,
        start: hop2_pt,
        end: pickup_pocket,
        lift_m: hop_lifts[2],
        start_time: t_hop2,
        duration: hop_durs[2],
    });
    legs.push(BallLeg {
        kind: LegKind::Throw,
        start: pickup_pocket,
        end: cutoff_pocket,
        lift_m: throw1_lift,
        start_time: t_outfield_release,
        duration: throw1_dur,
    });
    legs.push(BallLeg {
        kind: LegKind::Throw,
        start: cutoff_pocket,
        end: third_base_pocket,
        lift_m: throw2_lift,
        start_time: t_relay_release,
        duration: throw2_dur,
    });

    // Outfielder starts strictly inside fair territory and in front of the wall.
    let fair_pick_bearing = pickup_bearing.clamp(-44.0, 44.0);
    let out_dir = geometry::bearing_dir(fair_pick_bearing);
    let side_dir = Vec3::new(-out_dir.z, 0.0, out_dir.x);
    let lateral = if fair_pick_bearing < 0.0 { 8.5 } else { -8.5 };
    let fielder_start = clamp_fair_infield_point(
        pickup_pocket - out_dir * 9.0 + side_dir * lateral,
        120.0,
        8.0,
        GLOVE_POCKET_Y_M,
    );
    let cutoff_start = clamp_fair_infield_point(
        cutoff_pocket + Vec3::new(if cutoff_bearing < 0.0 { 2.5 } else { -2.5 }, 0.0, -3.5),
        85.0,
        20.0,
        cutoff_pocket.y,
    );
    let third_start = clamp_fair_infield_point(
        third_base_pocket + Vec3::new(2.4, 0.0, -1.6),
        75.0,
        20.0,
        GLOVE_POCKET_Y_M,
    );

    let mut gloves = vec![
        GloveAppearance {
            approach_from: fielder_start,
            pocket_pos: pickup_pocket,
            face_target: Vec3::ZERO,
            appear_time: (t_pickup - 0.85).max(t_first),
            catch_time: t_pickup,
            hide_time: t_outfield_release + 0.24,
            pocket_occlude_until: Some(t_outfield_release),
        },
        GloveAppearance {
            approach_from: cutoff_start,
            pocket_pos: cutoff_pocket,
            face_target: pickup_pocket,
            appear_time: (t_cutoff_catch - 0.38).max(t_outfield_release),
            catch_time: t_cutoff_catch,
            hide_time: t_relay_release + 0.24,
            pocket_occlude_until: Some(t_relay_release),
        },
        GloveAppearance {
            approach_from: third_start,
            pocket_pos: third_base_pocket,
            face_target: cutoff_pocket,
            appear_time: (t_third_catch - 0.30).max(t_relay_release),
            catch_time: t_third_catch,
            hide_time: end_time,
            pocket_occlude_until: Some(end_time),
        },
    ];

    if family.kind == TripleKind::DrivePastDivingGlove {
        // Diving fielder lunges laterally near the first-bounce zone and misses cleanly
        // without occluding the ball as it rolls deep into the outfield.
        let dive_ft = (first_ft + 6.0).clamp(40.0, wall_ft - 18.0);
        let dive_dir = geometry::bearing_dir(bearing_deg);
        let dive_side = Vec3::new(-dive_dir.z, 0.0, dive_dir.x);
        let inward = if bearing_deg <= 0.0 { 1.0 } else { -1.0 };
        let dive_anchor = geometry::field_point(bearing_deg, dive_ft, 0.0);
        let dive_end = clamp_fair_infield_point(
            dive_anchor + dive_side * (inward * rng.range(3.8, 5.2)),
            35.0,
            12.0,
            GLOVE_POCKET_Y_M,
        );
        let dive_start = clamp_fair_infield_point(
            dive_end + dive_side * (inward * 7.5),
            35.0,
            12.0,
            GLOVE_POCKET_Y_M,
        );
        let t_dive = t_first + hop_durs[0] * 0.18;
        gloves.push(GloveAppearance {
            approach_from: dive_start,
            pocket_pos: dive_end,
            face_target: Vec3::ZERO,
            appear_time: (t_dive - 0.42).max(CONTACT_SECS + 0.10),
            catch_time: t_dive,
            hide_time: (t_dive + 0.42).min(t_pickup),
            pocket_occlude_until: None,
        });
    }

    Some(HitRoute {
        family: family.name,
        bearing_deg,
        contact_time: CONTACT_SECS,
        first_bounce_time: Some(t_first),
        pickup_time: Some(t_pickup),
        pickup_pocket: Some(pickup_pocket),
        fence_fade: None,
        legs,
        gloves,
        end_time,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabletop::hit_route::{LegKind, POCKET_HOLD_SECS, geometry, plan_route};
    use crate::tabletop::play_motion;
    use baseball_highlights_unfolded::{
        Card, Diamond, Hit, HitBox, PlayResolution, ResolutionKind, Runner, RunnerAdvance,
        RunnerSpeed, Seat, Threat,
    };

    fn make_triple(
        occurrence: u32,
        seat: Seat,
        speed: RunnerSpeed,
        extra_advances: Vec<RunnerAdvance>,
    ) -> PlayResolution {
        let batter = Runner {
            card: Card {
                identity: "ST-060".parse().unwrap(),
                instance: 1,
            },
            speed,
        };
        let mut advances = extra_advances;
        advances.push(RunnerAdvance {
            runner: batter,
            from_base: None,
            to_base: Some(3),
        });
        PlayResolution {
            occurrence,
            seat,
            kind: ResolutionKind::Hit {
                threat: Threat {
                    target: HitBox {
                        card: batter.card,
                        number: 1,
                    },
                    hit: Hit::Triple,
                    batter,
                },
            },
            advances,
            removed: [None; 3],
            runs: 0,
            diamonds: [Diamond::default(); 2],
        }
    }

    #[test]
    fn triple_plans_live_chase_cutoff_relay_and_fits_batter_speed_timing() {
        let before = [Diamond::default(); 2];
        let after = [Diamond::default(); 2];
        let third_base_xz = geometry::field_point(-45.0, 90.0, 0.0);

        let mut finish_by_speed = [0.0_f32; 3];
        for (idx, speed) in [RunnerSpeed::Fast, RunnerSpeed::Average, RunnerSpeed::Slow]
            .into_iter()
            .enumerate()
        {
            let res = make_triple(1, Seat::NewYork, speed, Vec::new());
            let route = plan_route(RouteContext {
                game_number: 1,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .expect("Triple must plan a complete HitRoute");

            // Ball stays live through bounce/carom strictly before pickup.
            let first_contact = route
                .first_bounce_time
                .expect("Triple must record first bounce or wall carom");
            let pickup_t = route.pickup_time.expect("Triple must record pickup time");
            let pickup_pos = route
                .pickup_pocket
                .expect("Triple must record pickup pocket");
            assert!(
                first_contact > route.contact_time && pickup_t - first_contact >= 0.70,
                "Triple must sustain a live chase before pickup (first={first_contact}, pickup={pickup_t})"
            );

            // Cutoff relay: at least 2 throw legs (outfielder -> cutoff -> 3B) and >= 3 gloves.
            let throws: Vec<_> = route
                .legs
                .iter()
                .filter(|leg| leg.kind == LegKind::Throw)
                .collect();
            assert!(
                throws.len() >= 2,
                "Triple must include a two-throw cutoff relay, got {} throws",
                throws.len()
            );
            assert!(
                route.gloves.len() >= 3,
                "Triple must stage outfielder, cutoff, and 3B receiver gloves, got {}",
                route.gloves.len()
            );

            // Outfielder pocket occlusion and exact origin of first throw.
            assert!(!route.sample_ball(pickup_t + POCKET_HOLD_SECS * 0.5).visible);
            assert!(throws[0].start.distance(pickup_pos) < 1e-4);
            assert!(throws[0].start_time >= pickup_t + POCKET_HOLD_SECS - 1e-4);

            // Cutoff pocket occlusion and exact origin of second throw to 3B.
            let cutoff_catch = throws[0].end_time();
            let cutoff_pos = throws[0].end;
            assert!(
                !route
                    .sample_ball(cutoff_catch + POCKET_HOLD_SECS * 0.5)
                    .visible
            );
            assert!(throws[1].start.distance(cutoff_pos) < 1e-4);
            assert!(throws[1].start_time >= cutoff_catch + POCKET_HOLD_SECS - 1e-4);

            // Relay finishes near third base.
            let relay_end = throws[1].end;
            let dx = relay_end.x - third_base_xz.x;
            let dz = relay_end.z - third_base_xz.z;
            assert!(
                dx.hypot(dz) < 3.0,
                "Relay throw must target third base, landed {:.2} m away at {:?}",
                dx.hypot(dz),
                relay_end
            );

            // Relay MUST NOT beat the batter to third base!
            let batter_arrive = route.contact_time + 3.0 * play_motion::base_duration(speed);
            let relay_arrive = throws[1].end_time();
            assert!(
                relay_arrive > batter_arrive + 0.10,
                "{speed:?} batter reaches 3B at {batter_arrive:.2} s, but relay arrived at {relay_arrive:.2} s"
            );
            finish_by_speed[idx] = relay_arrive;
        }

        // Slower batters get proportionally longer chase/relay timing.
        assert!(
            finish_by_speed[0] < finish_by_speed[1] && finish_by_speed[1] < finish_by_speed[2],
            "Relay arrival should scale with batter speed (Fast < Average < Slow): {finish_by_speed:?}"
        );
    }

    fn horiz_ft(p: Vec3) -> f32 {
        p.x.hypot(p.z) / geometry::FEET_TO_METERS
    }

    fn bearing_from_xz(p: Vec3) -> f32 {
        p.x.atan2(-p.z).to_degrees()
    }

    #[test]
    fn fixed_seed_exercises_all_four_triple_families_and_distinct_physical_signatures() {
        let before = [Diamond::default(); 2];
        let after = [Diamond::default(); 2];
        let mut found: std::collections::BTreeMap<&'static str, HitRoute> =
            std::collections::BTreeMap::new();
        let mut saw_foul_roll_past_bag = false;

        for occ in 1_u32..=600 {
            let res = make_triple(occ, Seat::NewYork, RunnerSpeed::Average, Vec::new());
            let route = plan_route(RouteContext {
                game_number: 2,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .unwrap();

            // Every fielder starts inside Harbor Arcade's fair ground and in front of the wall.
            for (g_idx, glove) in route.gloves.iter().enumerate() {
                let b = bearing_from_xz(glove.approach_from);
                let d = horiz_ft(glove.approach_from);
                assert!(
                    (-45.5..=45.5).contains(&b),
                    "{} glove {g_idx} started out of fair fan at {b:.1} deg",
                    route.family
                );
                assert!(
                    d < geometry::wall_distance_ft(b),
                    "{} glove {g_idx} started behind wall ({d:.1} >= {:.1})",
                    route.family,
                    geometry::wall_distance_ft(b)
                );
            }

            if route.family == "Grounder to the corner" {
                let pickup = route.pickup_pocket.unwrap();
                if bearing_from_xz(pickup).abs() > 45.0 {
                    // Must pass 1B/3B bag fair (>= 96 ft at |bearing| <= 45) before drifting foul.
                    let past_bag_leg = &route.legs[1];
                    assert_eq!(past_bag_leg.kind, LegKind::Bounce);
                    assert!(
                        horiz_ft(past_bag_leg.end) >= 95.5,
                        "Foul-drifting corner grounder must pass the 90 ft bag fair first, got {:.1} ft",
                        horiz_ft(past_bag_leg.end)
                    );
                    assert!(
                        bearing_from_xz(past_bag_leg.end).abs() <= 45.05,
                        "Past-bag waypoint must remain fair"
                    );
                    saw_foul_roll_past_bag = true;
                }
            }

            found.entry(route.family).or_insert(route);
        }

        for expected in [
            "Long chase in the alley",
            "Drive past a diving glove",
            "Corner carom",
            "Grounder to the corner",
        ] {
            let route = found
                .get(expected)
                .unwrap_or_else(|| panic!("expected deterministic sample for '{expected}'"));
            let first_pt = route.legs[0].end;
            let first_ft = horiz_ft(first_pt);
            let wall_ft = geometry::wall_distance_ft(route.bearing_deg);

            match expected {
                "Long chase in the alley" => {
                    assert!(first_ft / wall_ft >= 0.41);
                    assert_eq!(route.gloves.len(), 3);
                }
                "Drive past a diving glove" => {
                    assert!(first_ft / wall_ft <= 0.78);
                    // Includes diving-miss glove that never occludes the live ball.
                    assert_eq!(route.gloves.len(), 4);
                    assert!(
                        route.gloves[3].pocket_occlude_until.is_none(),
                        "Diving miss glove must not occlude the ball"
                    );
                }
                "Corner carom" => {
                    let wall_z_ft = first_pt.y / geometry::FEET_TO_METERS;
                    assert!(
                        first_ft >= wall_ft - 3.0 && first_ft <= wall_ft + 0.1,
                        "Corner carom must strike the actual wall at {wall_ft:.1} ft, got {first_ft:.1} ft"
                    );
                    assert!(
                        wall_z_ft > 1.0 && wall_z_ft < geometry::WALL_CAP_FT,
                        "Corner carom wall contact ({wall_z_ft:.2} ft) must be strictly below WALL_CAP_FT"
                    );
                    assert_eq!(
                        route.legs[1].kind,
                        LegKind::Carom,
                        "Corner carom must rebound via LegKind::Carom"
                    );
                }
                "Grounder to the corner" => {
                    assert!(first_ft / wall_ft <= 0.31);
                    assert!(route.legs[0].lift_m <= 0.75);
                }
                _ => unreachable!(),
            }
        }
        assert!(
            saw_foul_roll_past_bag,
            "Grounder to the corner must exercise legal post-base foul rolls past 96 ft"
        );
    }

    #[test]
    fn broad_sweep_covers_all_four_families_nine_sectors_both_alleys_corners_deep_pocket_and_timing()
     {
        let before = [Diamond::default(); 2];
        let after = [Diamond::default(); 2];
        let third_base_xz = geometry::field_point(-45.0, 90.0, 0.0);

        let mut family_counts: std::collections::BTreeMap<&'static str, usize> =
            std::collections::BTreeMap::new();
        let mut sectors = [0_usize; 9];
        let mut left_alley = 0_usize;
        let mut right_alley = 0_usize;
        let mut left_corner = 0_usize;
        let mut right_corner = 0_usize;
        let mut deep_pocket_retrievals = 0_usize;
        let mut foul_roll_count = 0_usize;
        let mut carom_count = 0_usize;
        let mut diving_miss_count = 0_usize;
        let mut distinct_cutoffs: std::collections::BTreeSet<(i32, i32)> =
            std::collections::BTreeSet::new();

        let speeds = [RunnerSpeed::Slow, RunnerSpeed::Average, RunnerSpeed::Fast];
        for seed_idx in 1_u32..=10_000 {
            let game_number = ((seed_idx - 1) % 7) as u8 + 1;
            let seat = if seed_idx % 2 == 0 {
                Seat::NewYork
            } else {
                Seat::SanFrancisco
            };
            let speed = speeds[(seed_idx as usize) % speeds.len()];
            let res = make_triple(seed_idx, seat, speed, Vec::new());
            let route = plan_route(RouteContext {
                game_number,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .expect("every triple plans a route");

            *family_counts.entry(route.family).or_insert(0) += 1;

            // Fair-fan bearing bounds and sector coverage.
            assert!(
                route.bearing_deg.is_finite() && (-45.0..=45.0).contains(&route.bearing_deg),
                "bearing out of fair fan: {}",
                route.bearing_deg
            );
            let sector = (((route.bearing_deg + 45.0) / 10.0).floor() as usize).min(8);
            sectors[sector] += 1;
            if (-31.0..=-10.0).contains(&route.bearing_deg) {
                left_alley += 1;
            }
            if (10.0..=31.0).contains(&route.bearing_deg) {
                right_alley += 1;
            }
            if route.bearing_deg <= -35.0 {
                left_corner += 1;
            }
            if route.bearing_deg >= 35.0 {
                right_corner += 1;
            }

            let first_pt = route.legs[0].end;
            let first_ft = horiz_ft(first_pt);
            let wall_ft = geometry::wall_distance_ft(route.bearing_deg);
            let pickup_t = route.pickup_time.expect("triple has pickup");
            let first_t = route
                .first_bounce_time
                .expect("triple has first bounce/carom");
            let pickup_pos = route.pickup_pocket.expect("triple has pickup pocket");
            let pickup_ft = horiz_ft(pickup_pos);
            let pickup_bearing = bearing_from_xz(pickup_pos);

            // Live ball through sustained chase before pickup.
            assert!(
                first_t > route.contact_time && pickup_t - first_t >= 0.70,
                "{}: chase too short ({first_t:.2} -> {pickup_t:.2})",
                route.family
            );

            // Harbor Arcade's deep +14 deg right-center pocket (~400-412 ft wall).
            if (10.0..=18.0).contains(&pickup_bearing) && pickup_ft >= 380.0 {
                deep_pocket_retrievals += 1;
            }

            match route.family {
                "Corner carom" => {
                    carom_count += 1;
                    let wall_z_ft = first_pt.y / geometry::FEET_TO_METERS;
                    assert!(first_ft >= wall_ft - 3.0 && first_ft <= wall_ft + 0.1);
                    assert!(
                        wall_z_ft > 1.0 && wall_z_ft < geometry::WALL_CAP_FT,
                        "Corner carom hit above WALL_CAP_FT: {wall_z_ft:.2}"
                    );
                    assert_eq!(route.legs[1].kind, LegKind::Carom);
                    assert!((-45.05..=45.05).contains(&pickup_bearing));
                    assert!(
                        pickup_ft < first_ft
                            && pickup_ft < geometry::wall_distance_ft(pickup_bearing)
                    );
                }
                "Grounder to the corner" if pickup_bearing.abs() > 45.0 => {
                    foul_roll_count += 1;
                    assert!(route.bearing_deg.abs() > 43.0);
                    assert!(pickup_bearing.abs() <= 46.1);
                    assert!(horiz_ft(route.legs[1].end) >= 95.5);
                    assert!(bearing_from_xz(route.legs[1].end).abs() <= 45.05);
                }
                _ => {
                    assert!((-45.05..=45.05).contains(&pickup_bearing));
                    let pickup_wall_ft = geometry::wall_distance_ft(pickup_bearing);
                    assert!(
                        first_ft > 0.0 && first_ft < pickup_ft && pickup_ft < pickup_wall_ft,
                        "{}: invalid depths first={first_ft:.1}, pickup={pickup_ft:.1}, wall={pickup_wall_ft:.1}",
                        route.family
                    );
                    if route.family == "Drive past a diving glove" {
                        diving_miss_count += 1;
                        assert_eq!(route.gloves.len(), 4);
                        assert!(route.gloves[3].pocket_occlude_until.is_none());
                    }
                }
            }

            // Every leg finite, valid height, positive duration.
            for leg in &route.legs {
                assert!(leg.start.is_finite() && leg.end.is_finite());
                assert!(leg.start.y >= 0.0 && leg.end.y >= 0.0 && leg.lift_m >= 0.0);
                assert!(leg.duration > 0.0 && leg.start_time.is_finite());
            }

            // Cutoff relay: outfielder -> cutoff -> 3B with occlusion at both pickup and cutoff.
            let throws: Vec<_> = route
                .legs
                .iter()
                .filter(|leg| leg.kind == LegKind::Throw)
                .collect();
            assert_eq!(throws.len(), 2);
            assert!(route.gloves.len() >= 3);
            assert!(!route.sample_ball(pickup_t + POCKET_HOLD_SECS * 0.5).visible);
            assert!(throws[0].start.distance(pickup_pos) < 1e-4);
            let cutoff_t = throws[0].end_time();
            assert!(!route.sample_ball(cutoff_t + POCKET_HOLD_SECS * 0.5).visible);
            assert!(throws[1].start.distance(throws[0].end) < 1e-4);
            let dx = throws[1].end.x - third_base_xz.x;
            let dz = throws[1].end.z - third_base_xz.z;
            assert!(dx.hypot(dz) < 3.0);

            if seed_idx <= 500 {
                distinct_cutoffs.insert((
                    throws[0].end.x.round() as i32,
                    throws[0].end.z.round() as i32,
                ));
                // Bat sweeps strictly outward along sampled bearing on both sides of center.
                let prev = route.sample_bat(route.contact_time - 0.008);
                let next = route.sample_bat(route.contact_time + 0.008);
                let vel = Vec3::new(
                    next.strike_point.x - prev.strike_point.x,
                    0.0,
                    next.strike_point.z - prev.strike_point.z,
                )
                .normalize();
                assert!(vel.dot(geometry::bearing_dir(route.bearing_deg)) > 0.99 && vel.z < 0.0);
            }

            // Relay MUST arrive strictly after batter reaches 3B for Slow, Average, and Fast!
            let batter_arrive = route.contact_time + 3.0 * play_motion::base_duration(speed);
            assert!(
                throws[1].end_time() > batter_arrive + 0.10,
                "{} ({speed:?}): relay {:.2} s beat batter {:.2} s",
                route.family,
                throws[1].end_time(),
                batter_arrive
            );
        }

        for expected in [
            "Long chase in the alley",
            "Drive past a diving glove",
            "Corner carom",
            "Grounder to the corner",
        ] {
            let count = family_counts.get(expected).copied().unwrap_or(0);
            assert!(
                count >= 1200,
                "family '{expected}' underrepresented in 10,000 draws: {count} (all={family_counts:?})"
            );
        }
        for (idx, count) in sectors.iter().enumerate() {
            assert!(
                *count >= 300,
                "bearing sector {idx} underrepresented: {sectors:?}"
            );
        }
        assert!(left_alley >= 1000 && right_alley >= 2000);
        assert!(left_corner >= 800 && right_corner >= 800);
        assert!(
            deep_pocket_retrievals >= 400,
            "Harbor Arcade +14 deg deep pocket underrepresented: {deep_pocket_retrievals}"
        );
        assert!(
            foul_roll_count >= 100,
            "post-base foul roll underrepresented: {foul_roll_count}"
        );
        assert!(carom_count >= 1800 && diving_miss_count >= 1600);
        assert!(
            distinct_cutoffs.len() >= 100,
            "cutoff relay positions should vary continuously, got {} unique bins",
            distinct_cutoffs.len()
        );
    }

    #[test]
    fn relay_never_beats_batter_or_blocked_advances_in_actual_box_beats() {
        let slow_runner = Runner {
            card: Card {
                identity: "FA-096".parse().unwrap(),
                instance: 1,
            },
            speed: RunnerSpeed::Slow,
        };
        let avg_runner = Runner {
            card: Card {
                identity: "ST-060".parse().unwrap(),
                instance: 2,
            },
            speed: RunnerSpeed::Average,
        };

        let cases = [
            // Solo Slow batter awarded a triple
            (RunnerSpeed::Slow, vec![]),
            // Solo Average batter awarded a triple
            (RunnerSpeed::Average, vec![]),
            // Solo Fast batter awarded a triple
            (RunnerSpeed::Fast, vec![]),
            // Fast batter triple held up behind a Slow runner on 1B scoring
            (
                RunnerSpeed::Fast,
                vec![RunnerAdvance {
                    runner: slow_runner,
                    from_base: Some(1),
                    to_base: None,
                }],
            ),
            // Slow batter triple with bases loaded (maximum stagger + lead traffic)
            (
                RunnerSpeed::Slow,
                vec![
                    RunnerAdvance {
                        runner: avg_runner,
                        from_base: Some(3),
                        to_base: None,
                    },
                    RunnerAdvance {
                        runner: slow_runner,
                        from_base: Some(2),
                        to_base: None,
                    },
                    RunnerAdvance {
                        runner: slow_runner,
                        from_base: Some(1),
                        to_base: None,
                    },
                ],
            ),
        ];

        for (case_idx, (speed, extras)) in cases.into_iter().enumerate() {
            for occ in 1_u32..=40 {
                let res = make_triple(occ, Seat::NewYork, speed, extras.clone());
                let beats =
                    play_motion::plan_beats_with_previous(2, [Diamond::default(); 2], &[res], None);
                let beat = &beats[0];
                let route = beat.route.as_ref().expect("triple beat has route");
                let batter_track = beat
                    .runners
                    .iter()
                    .find(|t| t.start_station == 0)
                    .expect("batter track present");
                let final_throw = route
                    .legs
                    .iter()
                    .rfind(|l| l.kind == LegKind::Throw)
                    .expect("relay throw present");
                assert!(
                    final_throw.end_time() > batter_track.finish_time + 0.05,
                    "case {case_idx} occ {occ} ({}): relay {:.3} s beat actual batter finish {:.3} s",
                    route.family,
                    final_throw.end_time(),
                    batter_track.finish_time
                );
            }
        }
    }
}
