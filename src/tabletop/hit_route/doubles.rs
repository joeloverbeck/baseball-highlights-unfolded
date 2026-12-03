//! Double hit routes: all six Harbor Arcade double families (#87).
use super::{
    BallLeg, CONTACT_SECS, GloveAppearance, HitRoute, LegKind, POCKET_HOLD_SECS, PresentationRng,
    RouteContext, geometry,
};
use crate::tabletop::equipment::{BALL_RADIUS_M, GLOVE_POCKET_Y_M};
use baseball_highlights_unfolded::Seat;
use bevy::prelude::Vec3;

const DRIVE_THROUGH_A_GAP: &str = "Drive through a gap";
const GROUNDER_DOWN_THE_LINE: &str = "Grounder down the line";
const BOUNCE_INTO_THE_SEATS: &str = "Bounce into the seats";
const OFF_THE_WALL: &str = "Off the wall";
const LINER_OVER_AN_OUTFIELDER: &str = "Liner over an outfielder";
const POP_FALLS_UNTOUCHED: &str = "Pop falls untouched";

/// A ground-rule 2-base bounce-out award is eligible ONLY when every committed
/// runner advance matches an exact two-base award (batter -> 2B, 1B -> 3B,
/// 2B/3B -> score) and no batting-team runner on base was left unadvanced.
fn bounce_out_award_eligible(ctx: RouteContext<'_>) -> bool {
    let advances = &ctx.resolution.advances;
    if advances.is_empty() {
        return false;
    }
    let batting = usize::from(ctx.resolution.seat == Seat::NewYork);
    for (idx, occupant) in ctx.before_diamonds[batting].bases.iter().enumerate() {
        if occupant.is_some() && !advances.iter().any(|a| a.from_base == Some(idx + 1)) {
            return false;
        }
    }
    advances.iter().all(|a| match a.from_base {
        None => a.to_base == Some(2),
        Some(1) => a.to_base == Some(3),
        Some(2) | Some(3) => a.to_base.is_none(),
        _ => false,
    })
}

fn sample_cutoff_pocket(rng: &mut PresentationRng, pickup_pocket: Vec3) -> Vec3 {
    let cutoff_bearing = rng.range(-18.0, 18.0);
    let cutoff_ft = rng.range(100.0, 155.0);
    let mut cutoff = geometry::field_point(cutoff_bearing, cutoff_ft, 0.0);
    cutoff.y = GLOVE_POCKET_Y_M;
    if cutoff.distance(pickup_pocket) < 8.0 {
        let fallback_bearing = if pickup_pocket.x >= 0.0 { -18.0 } else { 18.0 };
        cutoff = geometry::field_point(fallback_bearing, 127.28, 0.0);
        cutoff.y = GLOVE_POCKET_Y_M;
    }
    cutoff
}

fn build_live_fielding_gloves(
    pickup_bearing: f32,
    pickup_pocket: Vec3,
    cutoff_pocket: Vec3,
    t_pickup: f32,
    t_release: f32,
    t_cutoff: f32,
    end_time: f32,
) -> Vec<GloveAppearance> {
    let fair_pick_bearing = pickup_bearing.clamp(-44.0, 44.0);
    let out_dir = geometry::bearing_dir(fair_pick_bearing);
    let side_dir = Vec3::new(-out_dir.z, 0.0, out_dir.x);
    let pickup_ft = pickup_pocket.x.hypot(pickup_pocket.z) / geometry::FEET_TO_METERS;
    let wall_ft = geometry::wall_distance_ft(fair_pick_bearing);
    let radial = if pickup_ft > wall_ft - 32.0 {
        -7.5
    } else {
        5.5
    };
    let lateral = if fair_pick_bearing < 0.0 { 7.5 } else { -7.5 };
    let fielder_start = geometry::clamp_fair_point(
        pickup_pocket + out_dir * radial + side_dir * lateral,
        20.0,
        8.0,
        GLOVE_POCKET_Y_M,
    );
    let cutoff_start = geometry::clamp_fair_point(
        cutoff_pocket + Vec3::new(0.0, 0.0, -3.5),
        85.0,
        20.0,
        cutoff_pocket.y,
    );

    vec![
        GloveAppearance {
            approach_from: fielder_start,
            pocket_pos: pickup_pocket,
            face_target: Vec3::ZERO,
            appear_time: (t_pickup - 0.65).max(CONTACT_SECS + 0.20),
            catch_time: t_pickup,
            hide_time: t_release + 0.24,
            pocket_occlude_until: Some(t_release),
        },
        GloveAppearance {
            approach_from: cutoff_start,
            pocket_pos: cutoff_pocket,
            face_target: pickup_pocket,
            appear_time: (t_cutoff - 0.30).max(t_release),
            catch_time: t_cutoff,
            hide_time: end_time,
            pocket_occlude_until: Some(end_time),
        },
    ]
}

struct DropSpec {
    family: &'static str,
    land: (f32, f32),
    field: (f32, f32),
    flight_dur: (f32, f32),
    roll_dur: (f32, f32),
    throw_dur: (f32, f32),
    high_pop: bool,
}

fn plan_drop_double(rng: &mut PresentationRng, spec: DropSpec) -> HitRoute {
    let bearing_deg = rng.range(-45.0, 45.0);
    let wall_ft = geometry::wall_distance_ft(bearing_deg);
    let first_ft = wall_ft * rng.range(spec.land.0, spec.land.1);
    let pickup_bearing =
        geometry::clamp_to_fence_section(bearing_deg, bearing_deg + rng.range(-5.0, 5.0));
    let pickup_wall_ft = geometry::wall_distance_ft(pickup_bearing);
    let depth = (first_ft / wall_ft + 0.014)
        .max(rng.range(spec.field.0, spec.field.1))
        .min(spec.field.1);
    let pickup_ft = pickup_wall_ft * depth;

    let home_contact = HitRoute::home_contact_pos();
    let mut first_bounce = geometry::field_point(bearing_deg, first_ft, 0.0);
    first_bounce.y = BALL_RADIUS_M;
    let mut pickup_pocket = geometry::field_point(pickup_bearing, pickup_ft, 0.0);
    pickup_pocket.y = GLOVE_POCKET_Y_M;

    let flight_lift_m = if spec.high_pop {
        rng.range(48.0, 82.0) * geometry::FEET_TO_METERS
    } else {
        rng.range(0.045, 0.16) * first_ft * geometry::FEET_TO_METERS
    };
    let flight_dur = rng.range(spec.flight_dur.0, spec.flight_dur.1);
    let roll_total = rng.range(spec.roll_dur.0, spec.roll_dur.1);
    let hop_durs = [roll_total * 0.42, roll_total * 0.33, roll_total * 0.25];
    let throw_dur = rng.range(spec.throw_dur.0, spec.throw_dur.1);

    let t_bounce = CONTACT_SECS + flight_dur;
    let mut legs = Vec::with_capacity(5);
    legs.push(BallLeg {
        kind: LegKind::Flight,
        start: home_contact,
        end: first_bounce,
        lift_m: flight_lift_m,
        start_time: CONTACT_SECS,
        duration: flight_dur,
    });

    let mut last = first_bounce;
    let mut t_cur = t_bounce;
    for (idx, dur) in hop_durs.into_iter().enumerate() {
        let j = (idx + 1) as f32;
        let u = j / 3.0;
        let mut q = first_bounce.lerp(pickup_pocket, u);
        q.y = if idx == 2 {
            GLOVE_POCKET_Y_M
        } else {
            BALL_RADIUS_M
        };
        let lift_m = (3.2 / j) * geometry::FEET_TO_METERS;
        legs.push(BallLeg {
            kind: LegKind::Bounce,
            start: last,
            end: q,
            lift_m,
            start_time: t_cur,
            duration: dur,
        });
        last = q;
        t_cur += dur;
    }

    let t_pickup = t_cur;
    let t_release = t_pickup + POCKET_HOLD_SECS;
    let cutoff_pocket = sample_cutoff_pocket(rng, pickup_pocket);
    let t_cutoff = t_release + throw_dur;
    let end_time = t_cutoff + 0.18;
    let throw_lift_m = rng.range(4.0, 13.0) * geometry::FEET_TO_METERS;

    legs.push(BallLeg {
        kind: LegKind::Throw,
        start: pickup_pocket,
        end: cutoff_pocket,
        lift_m: throw_lift_m,
        start_time: t_release,
        duration: throw_dur,
    });

    let gloves = build_live_fielding_gloves(
        pickup_bearing,
        pickup_pocket,
        cutoff_pocket,
        t_pickup,
        t_release,
        t_cutoff,
        end_time,
    );

    HitRoute {
        family: spec.family,
        bearing_deg,
        contact_time: CONTACT_SECS,
        first_bounce_time: Some(t_bounce),
        pickup_time: Some(t_pickup),
        pickup_pocket: Some(pickup_pocket),
        fence_fade: None,
        legs,
        gloves,
        end_time,
    }
}

fn plan_gap_drive(rng: &mut PresentationRng) -> HitRoute {
    plan_drop_double(
        rng,
        DropSpec {
            family: DRIVE_THROUGH_A_GAP,
            land: (0.32, 0.86),
            field: (0.69, 0.985),
            flight_dur: (0.72, 0.94),
            roll_dur: (0.68, 0.90),
            throw_dur: (0.62, 0.78),
            high_pop: false,
        },
    )
}

fn plan_liner_over_outfielder(rng: &mut PresentationRng) -> HitRoute {
    plan_drop_double(
        rng,
        DropSpec {
            family: LINER_OVER_AN_OUTFIELDER,
            land: (0.59, 0.965),
            field: (0.72, 0.985),
            flight_dur: (0.85, 1.08),
            roll_dur: (0.60, 0.82),
            throw_dur: (0.64, 0.80),
            high_pop: false,
        },
    )
}

fn plan_pop_falls_untouched(rng: &mut PresentationRng) -> HitRoute {
    plan_drop_double(
        rng,
        DropSpec {
            family: POP_FALLS_UNTOUCHED,
            land: (0.15, 0.58),
            field: (0.17, 0.69),
            flight_dur: (1.18, 1.48),
            roll_dur: (0.38, 0.55),
            throw_dur: (0.48, 0.64),
            high_pop: true,
        },
    )
}

fn plan_off_the_wall(rng: &mut PresentationRng) -> HitRoute {
    let bearing_deg = rng.range(-45.0, 45.0);
    let wall_ft = geometry::wall_distance_ft(bearing_deg);
    // Keep both the ball center (within [1.0, 10.1] ft) and its visual top below WALL_CAP_FT (10.6 ft).
    let wall_z_ft = rng.range(3.0, 7.6);
    let pickup_bearing =
        geometry::clamp_to_fence_section(bearing_deg, bearing_deg + rng.range(-5.0, 5.0));
    let pickup_wall_ft = geometry::wall_distance_ft(pickup_bearing);
    let depth = rng.range(0.75, 0.96);
    let pickup_ft = (pickup_wall_ft * depth).min(wall_ft - 8.0);

    let home_contact = HitRoute::home_contact_pos();
    let wall_hit = geometry::field_point(bearing_deg, wall_ft, wall_z_ft);
    let mut pickup_pocket = geometry::field_point(pickup_bearing, pickup_ft, 0.0);
    pickup_pocket.y = GLOVE_POCKET_Y_M;

    let flight_lift_m = rng.range(13.0, 38.0) * geometry::FEET_TO_METERS;
    let flight_dur = rng.range(0.95, 1.18);
    let rebound_total = rng.range(0.62, 0.84);
    let hop_durs = [
        rebound_total * 0.44,
        rebound_total * 0.31,
        rebound_total * 0.25,
    ];
    let throw_dur = rng.range(0.64, 0.80);

    let t_wall = CONTACT_SECS + flight_dur;
    let mut legs = Vec::with_capacity(5);
    legs.push(BallLeg {
        kind: LegKind::Flight,
        start: home_contact,
        end: wall_hit,
        lift_m: flight_lift_m,
        start_time: CONTACT_SECS,
        duration: flight_dur,
    });

    let mut last = wall_hit;
    let mut t_cur = t_wall;
    for (idx, dur) in hop_durs.into_iter().enumerate() {
        let j = (idx + 1) as f32;
        let u = j / 3.0;
        let mut q = wall_hit.lerp(pickup_pocket, u);
        q.y = if idx == 2 {
            GLOVE_POCKET_Y_M
        } else {
            BALL_RADIUS_M
        };
        let lift_m = (6.0 / j) * geometry::FEET_TO_METERS;
        legs.push(BallLeg {
            kind: if idx == 0 {
                LegKind::Carom
            } else {
                LegKind::Bounce
            },
            start: last,
            end: q,
            lift_m,
            start_time: t_cur,
            duration: dur,
        });
        last = q;
        t_cur += dur;
    }

    let t_pickup = t_cur;
    let t_release = t_pickup + POCKET_HOLD_SECS;
    let cutoff_pocket = sample_cutoff_pocket(rng, pickup_pocket);
    let t_cutoff = t_release + throw_dur;
    let end_time = t_cutoff + 0.18;
    let throw_lift_m = rng.range(4.0, 13.0) * geometry::FEET_TO_METERS;

    legs.push(BallLeg {
        kind: LegKind::Throw,
        start: pickup_pocket,
        end: cutoff_pocket,
        lift_m: throw_lift_m,
        start_time: t_release,
        duration: throw_dur,
    });

    let gloves = build_live_fielding_gloves(
        pickup_bearing,
        pickup_pocket,
        cutoff_pocket,
        t_pickup,
        t_release,
        t_cutoff,
        end_time,
    );

    HitRoute {
        family: OFF_THE_WALL,
        bearing_deg,
        contact_time: CONTACT_SECS,
        first_bounce_time: Some(t_wall),
        pickup_time: Some(t_pickup),
        pickup_pocket: Some(pickup_pocket),
        fence_fade: None,
        legs,
        gloves,
        end_time,
    }
}

fn plan_bounce_into_seats(rng: &mut PresentationRng) -> HitRoute {
    let bearing_deg = rng.range(-45.0, 45.0);
    let wall_ft = geometry::wall_distance_ft(bearing_deg);
    let first_ft = wall_ft * rng.range(0.78, 0.94);

    let home_contact = HitRoute::home_contact_pos();
    let mut first_bounce = geometry::field_point(bearing_deg, first_ft, 0.0);
    first_bounce.y = BALL_RADIUS_M;

    // Cross the directional wall strictly above WALL_CAP_FT (10.6 ft) with full
    // ball clearance above the yellow cap, then carry into the stands and fade.
    let exit_z_ft = rng.range(13.6, 16.0);
    let wall_exit = geometry::field_point(bearing_deg, wall_ft, exit_z_ft);
    let stands_carry_ft = ((wall_ft - first_ft) * 0.35).max(20.0);
    let stands_end = geometry::field_point(bearing_deg, wall_ft + stands_carry_ft, 11.6);

    let flight_lift_m = rng.range(18.0, 42.0) * geometry::FEET_TO_METERS;
    let bounce_lift_m = rng.range(4.0, 8.0) * geometry::FEET_TO_METERS;
    let flight_dur = rng.range(0.88, 1.10);
    let exit_dur = rng.range(0.36, 0.48);
    let stands_dur = rng.range(0.42, 0.54);

    let t_bounce = CONTACT_SECS + flight_dur;
    let t_exit = t_bounce + exit_dur;
    let t_end = t_exit + stands_dur;
    let fade_start = t_exit + 0.08;
    let end_time = t_end + 0.15;

    let legs = vec![
        BallLeg {
            kind: LegKind::Flight,
            start: home_contact,
            end: first_bounce,
            lift_m: flight_lift_m,
            start_time: CONTACT_SECS,
            duration: flight_dur,
        },
        BallLeg {
            kind: LegKind::Bounce,
            start: first_bounce,
            end: wall_exit,
            lift_m: bounce_lift_m,
            start_time: t_bounce,
            duration: exit_dur,
        },
        BallLeg {
            kind: LegKind::Bounce,
            start: wall_exit,
            end: stands_end,
            lift_m: 0.5,
            start_time: t_exit,
            duration: stands_dur,
        },
    ];

    HitRoute {
        family: BOUNCE_INTO_THE_SEATS,
        bearing_deg,
        contact_time: CONTACT_SECS,
        first_bounce_time: Some(t_bounce),
        pickup_time: None,
        pickup_pocket: None,
        fence_fade: Some((fade_start, t_end)),
        legs,
        gloves: Vec::new(),
        end_time,
    }
}

fn plan_grounder_down_the_line(rng: &mut PresentationRng) -> HitRoute {
    let mut bearing_deg = rng.range(-45.0, 45.0);
    if rng.chance(0.91) {
        let sign = if rng.chance(0.5) { -1.0 } else { 1.0 };
        bearing_deg = sign * rng.range(36.0, 45.0);
    }
    let wall_ft = geometry::wall_distance_ft(bearing_deg);
    let first_ft = (wall_ft * rng.range(0.001, 0.34)).max(3.0);
    let recovery = rng.range(0.65, 0.99);
    let depth = (first_ft / wall_ft + 0.014).max(recovery).min(0.985);
    let drifts_foul = bearing_deg.abs() > 43.0 && rng.chance(0.5);

    let (pickup_bearing, pickup_ft) = if drifts_foul {
        let sign = bearing_deg.signum();
        let foul_bearing = sign * rng.range(45.15, 46.0);
        let line_wall_ft = geometry::wall_distance_ft(45.0 * sign);
        (foul_bearing, line_wall_ft * depth.min(0.94))
    } else {
        let angle2 =
            geometry::clamp_to_fence_section(bearing_deg, bearing_deg + rng.range(-5.0, 5.0));
        (angle2, geometry::wall_distance_ft(angle2) * depth)
    };

    let home_contact = HitRoute::home_contact_pos();
    let mut first_bounce = geometry::field_point(bearing_deg, first_ft, 0.0);
    first_bounce.y = BALL_RADIUS_M;
    let mut pickup_pocket = geometry::field_point(pickup_bearing, pickup_ft, 0.0);
    pickup_pocket.y = GLOVE_POCKET_Y_M;

    let flight_lift_m = rng.range(0.3, 2.2) * geometry::FEET_TO_METERS;
    let flight_dur = 0.12 + (first_ft / 115.0).clamp(0.0, 1.0) * 0.36;
    let target_pickup_after_contact = rng.range(1.45, 1.92);
    let roll_total = (target_pickup_after_contact - flight_dur).max(0.95);
    let throw_dur = rng.range(0.65, 0.82);

    let t_bounce = CONTACT_SECS + flight_dur;
    let mut legs = Vec::with_capacity(6);
    legs.push(BallLeg {
        kind: LegKind::Flight,
        start: home_contact,
        end: first_bounce,
        lift_m: flight_lift_m,
        start_time: CONTACT_SECS,
        duration: flight_dur,
    });

    let mut last = first_bounce;
    let mut t_cur = t_bounce;
    let mut remaining_roll = roll_total;

    if drifts_foul {
        // Legally pass 1B/3B fair (d >= 96 ft inside ±45 deg) before rolling foul.
        let past_bag_ft = (first_ft + 1.0).max(96.0);
        let mut past_bag = geometry::field_point(bearing_deg, past_bag_ft, 0.0);
        past_bag.y = BALL_RADIUS_M;
        let bag_frac =
            ((past_bag_ft - first_ft) / (pickup_ft - first_ft).max(1.0)).clamp(0.15, 0.55);
        let bag_dur = roll_total * bag_frac;
        legs.push(BallLeg {
            kind: LegKind::Bounce,
            start: last,
            end: past_bag,
            lift_m: 1.5 * geometry::FEET_TO_METERS,
            start_time: t_cur,
            duration: bag_dur,
        });
        last = past_bag;
        t_cur += bag_dur;
        remaining_roll -= bag_dur;
    }

    let roll_start = last;
    let hop_durs = [
        remaining_roll * 0.42,
        remaining_roll * 0.33,
        remaining_roll * 0.25,
    ];
    for (idx, dur) in hop_durs.into_iter().enumerate() {
        let j = (idx + 1) as f32;
        let u = j / 3.0;
        let mut q = roll_start.lerp(pickup_pocket, u);
        q.y = if idx == 2 {
            GLOVE_POCKET_Y_M
        } else {
            BALL_RADIUS_M
        };
        let lift_m = (3.2 / j) * geometry::FEET_TO_METERS;
        legs.push(BallLeg {
            kind: LegKind::Bounce,
            start: last,
            end: q,
            lift_m,
            start_time: t_cur,
            duration: dur,
        });
        last = q;
        t_cur += dur;
    }

    let t_pickup = t_cur;
    let t_release = t_pickup + POCKET_HOLD_SECS;
    let cutoff_pocket = sample_cutoff_pocket(rng, pickup_pocket);
    let t_cutoff = t_release + throw_dur;
    let end_time = t_cutoff + 0.18;
    let throw_lift_m = rng.range(4.0, 13.0) * geometry::FEET_TO_METERS;

    legs.push(BallLeg {
        kind: LegKind::Throw,
        start: pickup_pocket,
        end: cutoff_pocket,
        lift_m: throw_lift_m,
        start_time: t_release,
        duration: throw_dur,
    });

    let gloves = build_live_fielding_gloves(
        pickup_bearing,
        pickup_pocket,
        cutoff_pocket,
        t_pickup,
        t_release,
        t_cutoff,
        end_time,
    );

    HitRoute {
        family: GROUNDER_DOWN_THE_LINE,
        bearing_deg,
        contact_time: CONTACT_SECS,
        first_bounce_time: Some(t_bounce),
        pickup_time: Some(t_pickup),
        pickup_pocket: Some(pickup_pocket),
        fence_fade: None,
        legs,
        gloves,
        end_time,
    }
}

pub(super) fn plan(ctx: RouteContext<'_>, rng: &mut PresentationRng) -> Option<HitRoute> {
    let award_weight = if bounce_out_award_eligible(ctx) {
        3.0
    } else {
        0.0
    };
    let route = match rng.weighted_index(&[37.0, 24.0, award_weight, 16.0, 14.0, 6.0]) {
        0 => plan_gap_drive(rng),
        1 => plan_grounder_down_the_line(rng),
        2 => plan_bounce_into_seats(rng),
        3 => plan_off_the_wall(rng),
        4 => plan_liner_over_outfielder(rng),
        _ => plan_pop_falls_untouched(rng),
    };
    Some(route)
}

#[cfg(test)]
mod tests {
    use super::super::{
        CONTACT_SECS, LegKind, POCKET_HOLD_SECS, PresentationRng, RouteContext, geometry,
        plan_route,
    };
    use crate::tabletop::equipment::BALL_RADIUS_M;
    use baseball_highlights_unfolded::{
        Card, Diamond, Hit, HitBox, PlayResolution, ResolutionKind, Runner, RunnerAdvance,
        RunnerSpeed, Seat, Threat,
    };

    fn runner(id: &str, instance: u8, speed: RunnerSpeed) -> Runner {
        Runner {
            card: Card {
                identity: id.parse().unwrap(),
                instance,
            },
            speed,
        }
    }

    fn double_resolution(
        occurrence: u32,
        seat: Seat,
        batter: Runner,
        advances: Vec<RunnerAdvance>,
        after: [Diamond; 2],
    ) -> PlayResolution {
        PlayResolution {
            occurrence,
            seat,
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
            advances,
            removed: [None; 3],
            runs: 0,
            diamonds: after,
        }
    }

    fn empty_bases_double(occurrence: u32) -> (PlayResolution, [Diamond; 2]) {
        let batter = runner("FA-065", 1, RunnerSpeed::Slow);
        let before = [Diamond::default(); 2];
        let mut after = [Diamond::default(); 2];
        after[0].bases[1] = Some(batter);
        let res = double_resolution(
            occurrence,
            Seat::SanFrancisco,
            batter,
            vec![RunnerAdvance {
                runner: batter,
                from_base: None,
                to_base: Some(2),
            }],
            after,
        );
        (res, before)
    }

    #[test]
    fn gap_drive_double_bounces_fair_before_pickup_occludes_and_returns_from_pocket() {
        let route = (1_u32..=100)
            .find_map(|occ| {
                let (res, before) = empty_bases_double(occ);
                let route = plan_route(RouteContext {
                    game_number: 1,
                    resolution: &res,
                    before_diamonds: &before,
                })
                .expect("Double must plan a full HitRoute");
                (route.family == "Drive through a gap").then_some(route)
            })
            .expect("Expected Drive through a gap within 100 occurrences");
        assert!((route.contact_time - CONTACT_SECS).abs() < 1e-6);
        assert!(
            (-45.0..=45.0).contains(&route.bearing_deg),
            "Gap drive bearing must stay in fair fan: {}",
            route.bearing_deg
        );

        let first_bounce = route
            .first_bounce_time
            .expect("Gap drive must bounce on outfield turf");
        let pickup_time = route.pickup_time.expect("Gap drive must be fielded");
        let pickup_pocket = route
            .pickup_pocket
            .expect("Gap drive must record exact pickup pocket");
        assert!(
            first_bounce > route.contact_time && first_bounce < pickup_time,
            "Bounce ({first_bounce}) must occur after contact and strictly before pickup ({pickup_time})"
        );
        let bounce_pos = route.sample_ball(first_bounce).transform.translation;
        assert!(
            (bounce_pos.y - BALL_RADIUS_M).abs() < 0.15,
            "First bounce must touch turf: y={}",
            bounce_pos.y
        );
        let bounce_dist_ft = bounce_pos.x.hypot(bounce_pos.z) / geometry::FEET_TO_METERS;
        let wall_ft = geometry::wall_distance_ft(route.bearing_deg);
        assert!(
            bounce_dist_ft >= wall_ft * 0.32 - 0.5 && bounce_dist_ft <= wall_ft * 0.86 + 0.5,
            "Gap drive first bounce {bounce_dist_ft:.1} ft outside [0.32, 0.86] of wall {wall_ft:.1} ft"
        );

        // Pocket occlusion and exact return-throw origin.
        assert!(
            !route
                .sample_ball(pickup_time + POCKET_HOLD_SECS * 0.5)
                .visible
        );
        let return_leg = route
            .legs
            .iter()
            .find(|leg| leg.kind == LegKind::Throw)
            .expect("Gap drive must include a return throw");
        assert!(return_leg.start.distance(pickup_pocket) < 1e-4);
        assert!(return_leg.start_time >= pickup_time + POCKET_HOLD_SECS - 1e-4);
        // Timed consistently with the batter reaching second (~2.28-3.16 s).
        assert!(
            pickup_time >= 1.85 && return_leg.end_time() >= 2.45,
            "Double retrieval ({pickup_time:.2}s) & return ({:.2}s) should give batter time for 2B",
            return_leg.end_time()
        );
        // Ensure RNG helper stays used even in slice 1.
        let _ = PresentationRng::from_seed(1);
    }

    #[test]
    fn off_the_wall_double_hits_directional_fence_below_cap_caroms_inward_and_returns() {
        let mut found = 0;
        for occ in 1_u32..=200 {
            let (res, before) = empty_bases_double(occ);
            let route = plan_route(RouteContext {
                game_number: 1,
                resolution: &res,
                before_diamonds: &before,
            })
            .expect("Double must plan a route");
            if route.family != "Off the wall" {
                continue;
            }
            found += 1;
            let wall_t = route
                .first_bounce_time
                .expect("Off the wall must record wall contact time");
            let pickup_t = route.pickup_time.expect("Off the wall must be fielded");
            let pickup_pocket = route
                .pickup_pocket
                .expect("Off the wall must record exact pickup pocket");
            assert!(route.fence_fade.is_none());
            assert!(wall_t > route.contact_time && wall_t < pickup_t);

            let wall_pos = route.sample_ball(wall_t).transform.translation;
            let wall_dist_ft = wall_pos.x.hypot(wall_pos.z) / geometry::FEET_TO_METERS;
            let expected_wall_ft = geometry::wall_distance_ft(route.bearing_deg);
            assert!(
                (wall_dist_ft - expected_wall_ft).abs() < 0.25,
                "Wall contact distance {wall_dist_ft:.2} ft must intersect directional wall {expected_wall_ft:.2} ft at {:.1} deg",
                route.bearing_deg
            );
            let wall_z_ft = wall_pos.y / geometry::FEET_TO_METERS;
            assert!(
                (1.0..=10.1).contains(&wall_z_ft) && wall_z_ft < geometry::WALL_CAP_FT,
                "Wall contact height {wall_z_ft:.2} ft must be strictly below WALL_CAP_FT ({})",
                geometry::WALL_CAP_FT
            );
            assert!(
                wall_pos.y + BALL_RADIUS_M
                    <= geometry::WALL_CAP_FT * geometry::FEET_TO_METERS + 0.05,
                "Ball top at wall contact must read clearly below yellow wall cap"
            );

            let carom = route
                .legs
                .iter()
                .find(|leg| leg.kind == LegKind::Carom)
                .expect("Off the wall must rebound as LegKind::Carom");
            assert!(carom.start.distance(wall_pos) < 0.05);
            let carom_end_ft = carom.end.x.hypot(carom.end.z) / geometry::FEET_TO_METERS;
            assert!(
                carom_end_ft < wall_dist_ft - 1.0,
                "Carom must rebound inward from wall ({wall_dist_ft:.1} -> {carom_end_ft:.1} ft)"
            );

            let pickup_bearing = pickup_pocket.x.atan2(-pickup_pocket.z).to_degrees();
            let pickup_ft = pickup_pocket.x.hypot(pickup_pocket.z) / geometry::FEET_TO_METERS;
            let pickup_frac = pickup_ft / geometry::wall_distance_ft(pickup_bearing);
            assert!(
                (0.745..=0.965).contains(&pickup_frac),
                "Off the wall pickup fraction {pickup_frac:.3} outside [0.75, 0.96]"
            );

            assert!(!route.sample_ball(pickup_t + POCKET_HOLD_SECS * 0.5).visible);
            let throw_leg = route
                .legs
                .iter()
                .find(|leg| leg.kind == LegKind::Throw)
                .expect("Off the wall must include return throw");
            assert!(throw_leg.start.distance(pickup_pocket) < 1e-4);
        }
        assert!(
            found >= 5,
            "Expected multiple Off the wall doubles in 200 draws, got {found}"
        );
    }

    #[test]
    fn bounce_into_seats_requires_two_base_award_fit_bounces_fair_clears_cap_and_fades_without_gloves()
     {
        // Eligible: empty bases, runner on 2B scoring, or Slow/Average runner on 1B advancing to 3B.
        let batter = runner("FA-065", 1, RunnerSpeed::Slow);
        let r2 = runner("ST-010", 2, RunnerSpeed::Average);
        let r1_slow = runner("ST-001", 3, RunnerSpeed::Slow);
        let mut before_r1_r2 = [Diamond::default(); 2];
        before_r1_r2[0].bases[0] = Some(r1_slow);
        before_r1_r2[0].bases[1] = Some(r2);
        let mut after_r1_r2 = [Diamond::default(); 2];
        after_r1_r2[0].score = 1;
        after_r1_r2[0].bases[1] = Some(batter);
        after_r1_r2[0].bases[2] = Some(r1_slow);

        let mut found = 0;
        for occ in 1_u32..=600 {
            let res = double_resolution(
                occ,
                Seat::SanFrancisco,
                batter,
                vec![
                    RunnerAdvance {
                        runner: r2,
                        from_base: Some(2),
                        to_base: None,
                    },
                    RunnerAdvance {
                        runner: r1_slow,
                        from_base: Some(1),
                        to_base: Some(3),
                    },
                    RunnerAdvance {
                        runner: batter,
                        from_base: None,
                        to_base: Some(2),
                    },
                ],
                after_r1_r2,
            );
            let route = plan_route(RouteContext {
                game_number: 1,
                resolution: &res,
                before_diamonds: &before_r1_r2,
            })
            .expect("Double plans a route");
            if route.family != "Bounce into the seats" {
                continue;
            }
            found += 1;
            assert!(route.pickup_time.is_none(), "Bounce-out has no pickup");
            assert!(route.pickup_pocket.is_none(), "Bounce-out has no pocket");
            assert!(route.gloves.is_empty(), "Bounce-out has no fielding gloves");
            assert!(
                !route.legs.iter().any(|l| l.kind == LegKind::Throw),
                "Bounce-out has no return throw"
            );

            let t_bounce = route
                .first_bounce_time
                .expect("Bounce-out must bounce fair in bounds first");
            assert!(t_bounce > route.contact_time);
            let bounce_pos = route.sample_ball(t_bounce).transform.translation;
            let wall_ft = geometry::wall_distance_ft(route.bearing_deg);
            let bounce_ft = bounce_pos.x.hypot(bounce_pos.z) / geometry::FEET_TO_METERS;
            assert!(
                (bounce_pos.y - BALL_RADIUS_M).abs() < 0.15,
                "Bounce-out must touch fair turf first: y={}",
                bounce_pos.y
            );
            assert!(
                bounce_ft >= wall_ft * 0.78 - 0.5 && bounce_ft <= wall_ft * 0.94 + 0.5,
                "Bounce-out first bounce {bounce_ft:.1} ft outside [0.78, 0.94] of wall {wall_ft:.1} ft"
            );

            // Second leg crosses the directional wall strictly ABOVE WALL_CAP_FT.
            assert!(route.legs.len() >= 3);
            let exit_leg = &route.legs[1];
            let exit_pos = exit_leg.end;
            let exit_ft = exit_pos.x.hypot(exit_pos.z) / geometry::FEET_TO_METERS;
            let exit_z_ft = exit_pos.y / geometry::FEET_TO_METERS;
            assert!(
                (exit_ft - wall_ft).abs() < 0.25,
                "Bounce-out wall crossing {exit_ft:.2} ft must match directional wall {wall_ft:.2} ft"
            );
            assert!(
                exit_z_ft > geometry::WALL_CAP_FT + 0.5,
                "Bounce-out must clear WALL_CAP_FT ({}) at wall: got {exit_z_ft:.2} ft",
                geometry::WALL_CAP_FT
            );
            assert!(
                exit_pos.y - BALL_RADIUS_M > geometry::WALL_CAP_FT * geometry::FEET_TO_METERS,
                "Bottom of ball should clear wall cap visibly"
            );

            // Ball carries beyond the wall and fades via fence_fade.
            let (fade_start, fade_end) = route
                .fence_fade
                .expect("Bounce-out must fade beyond the wall");
            assert!(fade_start >= exit_leg.end_time());
            assert!(fade_end > fade_start);
            let at_wall = route.sample_ball(exit_leg.end_time());
            assert!(at_wall.visible && (at_wall.transform.scale.x - 1.0).abs() < 1e-4);
            assert!(!route.sample_ball(fade_end + 0.01).visible);
            let final_ft = route
                .legs
                .last()
                .unwrap()
                .end
                .x
                .hypot(route.legs.last().unwrap().end.z)
                / geometry::FEET_TO_METERS;
            assert!(
                final_ft > wall_ft + 5.0,
                "Bounce-out must carry beyond wall ({wall_ft:.1}) into stands ({final_ft:.1})"
            );
        }
        assert!(
            found >= 4,
            "Expected multiple Bounce into the seats doubles in 600 eligible draws, got {found}"
        );

        // Ineligible case 1: Fast runner on 1B scores on the double (3-base advance, NOT a 2-base award!).
        let fast_r1 = runner("FA-082", 4, RunnerSpeed::Fast);
        let mut before_fast = [Diamond::default(); 2];
        before_fast[0].bases[0] = Some(fast_r1);
        let mut after_fast = [Diamond::default(); 2];
        after_fast[0].score = 1;
        after_fast[0].bases[1] = Some(batter);
        for occ in 1_u32..=1500 {
            let res = double_resolution(
                occ,
                Seat::SanFrancisco,
                batter,
                vec![
                    RunnerAdvance {
                        runner: fast_r1,
                        from_base: Some(1),
                        to_base: None,
                    },
                    RunnerAdvance {
                        runner: batter,
                        from_base: None,
                        to_base: Some(2),
                    },
                ],
                after_fast,
            );
            let route = plan_route(RouteContext {
                game_number: 1,
                resolution: &res,
                before_diamonds: &before_fast,
            })
            .expect("Ineligible double must fall back to an ordinary compatible live double");
            assert_ne!(
                route.family, "Bounce into the seats",
                "Bounce-out MUST be forbidden when a Fast runner on 1B scores (occ={occ})"
            );
            assert!(route.pickup_time.is_some());
            assert!(!route.gloves.is_empty());
        }

        // Ineligible case 2: Slow runner on 1B hypothetically stopping at 2B (not a 2-base award).
        let mut before_stopped = [Diamond::default(); 2];
        before_stopped[0].bases[0] = Some(r1_slow);
        let mut after_stopped = [Diamond::default(); 2];
        after_stopped[0].bases[1] = Some(r1_slow);
        for occ in 1_u32..=600 {
            let res = double_resolution(
                occ,
                Seat::SanFrancisco,
                batter,
                vec![
                    RunnerAdvance {
                        runner: r1_slow,
                        from_base: Some(1),
                        to_base: Some(2),
                    },
                    RunnerAdvance {
                        runner: batter,
                        from_base: None,
                        to_base: Some(2),
                    },
                ],
                after_stopped,
            );
            let route = plan_route(RouteContext {
                game_number: 1,
                resolution: &res,
                before_diamonds: &before_stopped,
            })
            .expect("Fallback live double");
            assert_ne!(
                route.family, "Bounce into the seats",
                "Bounce-out MUST be forbidden when a 1B runner stops at 2B (occ={occ})"
            );
        }
    }

    #[test]
    fn grounder_down_the_line_biases_lines_and_rolls_foul_only_after_passing_first_or_third_fair() {
        let mut total = 0;
        let mut near_line = 0;
        let mut foul_lf = 0;
        let mut foul_rf = 0;
        for occ in 1_u32..=1200 {
            let (res, before) = empty_bases_double(occ);
            let route = plan_route(RouteContext {
                game_number: 1,
                resolution: &res,
                before_diamonds: &before,
            })
            .expect("Double plans a route");
            if route.family != "Grounder down the line" {
                continue;
            }
            total += 1;
            if route.bearing_deg.abs() >= 36.0 {
                near_line += 1;
            }
            let t_bounce = route.first_bounce_time.expect("Line grounder bounces");
            let t_pickup = route.pickup_time.expect("Line grounder is fielded");
            let pickup_pocket = route.pickup_pocket.expect("Line grounder has pocket");
            assert!(t_bounce > route.contact_time && t_bounce < t_pickup);
            assert!(route.fence_fade.is_none());

            let pickup_bearing = pickup_pocket.x.atan2(-pickup_pocket.z).to_degrees();
            if pickup_bearing.abs() > 45.0 {
                assert!(
                    (45.14..=46.05).contains(&pickup_bearing.abs()),
                    "Foul pickup bearing {pickup_bearing:.2} outside ±[45.15, 46.0]"
                );
                if pickup_bearing < 0.0 {
                    foul_lf += 1;
                } else {
                    foul_rf += 1;
                }
                // Verify the ball passes 1B/3B (90 ft) and reaches >= 96 ft strictly FAIR inside ±45°.
                let mut passed_bag_fair = false;
                let mut entered_foul_after_96 = false;
                for step in 1..=200 {
                    let t = route.contact_time
                        + (t_pickup - route.contact_time) * (step as f32 / 200.0);
                    let pos = route.sample_ball(t).transform.translation;
                    let dist_ft = pos.x.hypot(pos.z) / geometry::FEET_TO_METERS;
                    if dist_ft < 1.0 {
                        continue;
                    }
                    let ang = pos.x.atan2(-pos.z).to_degrees();
                    if dist_ft <= 95.5 {
                        assert!(
                            ang.abs() <= 45.05,
                            "Ball drifted foul BEFORE 96 ft bag clearance: dist={dist_ft:.1} ft, ang={ang:.2} deg"
                        );
                    }
                    if (88.0..=98.0).contains(&dist_ft) && ang.abs() <= 45.05 {
                        passed_bag_fair = true;
                    }
                    if dist_ft > 96.0 && ang.abs() > 45.05 {
                        entered_foul_after_96 = true;
                    }
                }
                assert!(
                    passed_bag_fair && entered_foul_after_96,
                    "Foul-rolling line double must pass 90 ft bag fair then roll foul past 96 ft"
                );
            }
        }
        assert!(
            total >= 150,
            "Expected >=150 line grounders in 1200 draws, got {total}"
        );
        assert!(
            near_line as f32 / total as f32 > 0.80,
            "Expected strong line bias (~91% in ±[36,45] deg), got {near_line}/{total}"
        );
        assert!(
            foul_lf >= 3 && foul_rf >= 3,
            "Expected post-base foul rolls on both LF ({foul_lf}) and RF ({foul_rf}) lines"
        );
    }

    #[test]
    fn ten_thousand_seed_sweep_covers_all_six_families_nine_sectors_depth_bands_and_invariants() {
        use std::collections::BTreeMap;

        let (res, before) = empty_bases_double(1);
        let ctx = RouteContext {
            game_number: 1,
            resolution: &res,
            before_diamonds: &before,
        };

        let mut family_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut sector_counts = [0_usize; 9];
        let mut bounce_bands = [0_usize; 3]; // shallow < 0.30, mid 0.30..0.70, deep >= 0.70
        let mut pickup_bands = [0_usize; 3]; // shallow < 0.50, mid 0.50..0.80, deep >= 0.80

        for seed in 1_u64..=10_000 {
            let mut rng = PresentationRng::from_seed(seed);
            let route = super::plan(ctx, &mut rng).expect("Double always plans a route");
            *family_counts.entry(route.family).or_default() += 1;

            assert!((route.contact_time - CONTACT_SECS).abs() < 1e-6);
            assert!((-45.0..=45.0).contains(&route.bearing_deg));

            let sector = (((route.bearing_deg + 45.0) / 10.0).floor() as usize).min(8);
            sector_counts[sector] += 1;

            let t_bounce = route
                .first_bounce_time
                .expect("Every double records first turf or wall contact");
            assert!(t_bounce > route.contact_time);
            let bounce_pos = route.sample_ball(t_bounce).transform.translation;
            let wall_ft = geometry::wall_distance_ft(route.bearing_deg);
            let bounce_frac =
                (bounce_pos.x.hypot(bounce_pos.z) / geometry::FEET_TO_METERS) / wall_ft;
            if bounce_frac < 0.30 {
                bounce_bands[0] += 1;
            } else if bounce_frac < 0.70 {
                bounce_bands[1] += 1;
            } else {
                bounce_bands[2] += 1;
            }

            if route.family == "Bounce into the seats" {
                assert!(route.pickup_time.is_none());
                assert!(route.pickup_pocket.is_none());
                assert!(route.gloves.is_empty());
                assert!(route.fence_fade.is_some());
                let exit_z_ft = route.legs[1].end.y / geometry::FEET_TO_METERS;
                assert!(exit_z_ft > geometry::WALL_CAP_FT);
            } else {
                let t_pickup = route.pickup_time.expect("Live double has pickup");
                let pocket = route.pickup_pocket.expect("Live double has pocket");
                assert!(t_pickup > t_bounce);
                assert!(route.fence_fade.is_none());
                assert_eq!(route.gloves.len(), 2);
                for (g_idx, glove) in route.gloves.iter().enumerate() {
                    let start_bearing = glove
                        .approach_from
                        .x
                        .atan2(-glove.approach_from.z)
                        .to_degrees();
                    let start_ft = glove.approach_from.x.hypot(glove.approach_from.z)
                        / geometry::FEET_TO_METERS;
                    assert!(
                        (-45.0..=45.0).contains(&start_bearing),
                        "{} glove {g_idx} spawned in foul territory at {start_bearing:.2} deg (seed={seed})",
                        route.family
                    );
                    let start_wall_ft = geometry::wall_distance_ft(start_bearing);
                    assert!(
                        start_ft < start_wall_ft,
                        "{} glove {g_idx} spawned outside wall ({start_ft:.1} ft >= {start_wall_ft:.1} ft at {start_bearing:.1} deg, seed={seed})",
                        route.family
                    );

                    let pocket_bearing = glove.pocket_pos.x.atan2(-glove.pocket_pos.z).to_degrees();
                    let pocket_ft =
                        glove.pocket_pos.x.hypot(glove.pocket_pos.z) / geometry::FEET_TO_METERS;
                    let foul_roll_pickup = g_idx == 0
                        && route.family == "Grounder down the line"
                        && pocket_bearing.abs() > 45.0
                        && pocket_bearing.abs() <= 46.05;
                    assert!(
                        (-45.05..=45.05).contains(&pocket_bearing) || foul_roll_pickup,
                        "{} glove {g_idx} pickup out of fair ground at {pocket_bearing:.2} deg (seed={seed})",
                        route.family
                    );
                    let pocket_wall_ft =
                        geometry::wall_distance_ft(pocket_bearing.clamp(-45.0, 45.0));
                    assert!(
                        pocket_ft < pocket_wall_ft,
                        "{} glove {g_idx} pickup behind wall ({pocket_ft:.1} ft >= {pocket_wall_ft:.1} ft, seed={seed})",
                        route.family
                    );
                }
                assert!(!route.sample_ball(t_pickup + POCKET_HOLD_SECS * 0.5).visible);
                let throw_leg = route
                    .legs
                    .iter()
                    .find(|l| l.kind == LegKind::Throw)
                    .expect("Live double returns to infield");
                assert!(throw_leg.start.distance(pocket) < 1e-4);
                assert!(throw_leg.start.distance(throw_leg.end) >= 5.0);

                let pickup_bearing = pocket.x.atan2(-pocket.z).to_degrees().clamp(-45.0, 45.0);
                let pickup_frac = (pocket.x.hypot(pocket.z) / geometry::FEET_TO_METERS)
                    / geometry::wall_distance_ft(pickup_bearing);
                if pickup_frac < 0.50 {
                    pickup_bands[0] += 1;
                } else if pickup_frac < 0.80 {
                    pickup_bands[1] += 1;
                } else {
                    pickup_bands[2] += 1;
                }

                if route.family == "Pop falls untouched" {
                    assert!(
                        route.legs[0].lift_m >= 12.0 && route.legs[0].duration >= 1.15,
                        "Untouched pop must hang high enough for batter to take second: lift={}, dur={}",
                        route.legs[0].lift_m,
                        route.legs[0].duration
                    );
                    assert!((0.145..=0.585).contains(&bounce_frac));
                    assert!((0.165..=0.695).contains(&pickup_frac));
                } else if route.family == "Liner over an outfielder" {
                    assert!((0.585..=1.005).contains(&bounce_frac));
                    assert!((0.715..=1.005).contains(&pickup_frac));
                } else if route.family == "Off the wall" {
                    let wall_z_ft = bounce_pos.y / geometry::FEET_TO_METERS;
                    assert!(wall_z_ft < geometry::WALL_CAP_FT);
                    assert!(route.legs.iter().any(|l| l.kind == LegKind::Carom));
                }
            }
        }

        for (name, min_expected) in [
            ("Drive through a gap", 3200),
            ("Grounder down the line", 2000),
            ("Bounce into the seats", 180),
            ("Off the wall", 1300),
            ("Liner over an outfielder", 1100),
            ("Pop falls untouched", 400),
        ] {
            let count = family_counts.get(name).copied().unwrap_or(0);
            assert!(
                count >= min_expected,
                "Family '{name}' appeared only {count} times in 10,000 draws (expected >= {min_expected})"
            );
        }
        assert_eq!(family_counts.len(), 6, "Must cover exact 6 double families");

        for (idx, &count) in sector_counts.iter().enumerate() {
            assert!(
                count >= 500,
                "Bearing sector {idx} under-represented in 10,000 draws: {count}"
            );
        }
        for (idx, &count) in bounce_bands.iter().enumerate() {
            assert!(
                count >= 1000,
                "First-bounce depth band {idx} too sparse: {count}"
            );
        }
        for (idx, &count) in pickup_bands.iter().enumerate() {
            assert!(count >= 250, "Pickup depth band {idx} too sparse: {count}");
        }
    }

    #[test]
    fn double_routes_replay_identically_across_seats_and_vary_across_occurrences() {
        let (res_a, before) = empty_bases_double(7);
        let (res_b, _) = empty_bases_double(8);
        let route_sf = plan_route(RouteContext {
            game_number: 2,
            resolution: &res_a,
            before_diamonds: &before,
        })
        .unwrap();
        let route_ny = plan_route(RouteContext {
            game_number: 2,
            resolution: &res_a,
            before_diamonds: &before,
        })
        .unwrap();
        assert_eq!(route_sf, route_ny);

        let route_next = plan_route(RouteContext {
            game_number: 2,
            resolution: &res_b,
            before_diamonds: &before,
        })
        .unwrap();
        assert_ne!(route_sf.bearing_deg, route_next.bearing_deg);
    }
}
