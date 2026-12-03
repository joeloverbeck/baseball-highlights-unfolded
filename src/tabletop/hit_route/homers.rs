//! Home run hit routes: all six Harbor Arcade home-run families (#89).
use super::{
    BALL_CONTACT_Y_M, BallLeg, CONTACT_SECS, GloveAppearance, HitRoute, LegKind, POCKET_HOLD_SECS,
    PresentationRng, RouteContext, geometry,
};
use crate::tabletop::{
    equipment::{BALL_RADIUS_M, GLOVE_POCKET_Y_M},
    play_motion,
};
use baseball_highlights_unfolded::{RunnerSpeed, Seat};
use bevy::prelude::Vec3;

const DRIVE_OVER_THE_FENCE: &str = "Drive over the fence";
const HIGH_FLY_INTO_THE_SEATS: &str = "High fly into the seats";
const JUST_OVER_THE_WALL: &str = "Just over the wall";
const DEEP_DRIVE_BEYOND_THE_SEATS: &str = "Deep drive beyond the seats";
const OFF_THE_FOUL_POLE: &str = "Off the foul pole";
const INSIDE_THE_PARK: &str = "Inside the park";

/// Maximum post-contact circuit duration (seconds) for an inside-the-park homer
/// to remain plausible against a deep live retrieval and cutoff relay.
const MAX_INSIDE_PARK_CIRCUIT_SECS: f32 = 4.35;
const MIN_INSIDE_CHASE_SECS: f32 = 0.95;
const HOME_RELAY_MARGIN_MIN_SECS: f32 = 0.24;
const HOME_RELAY_MARGIN_MAX_SECS: f32 = 0.56;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverFenceKind {
    Over,
    High,
    Scrape,
    Deep,
}

fn solve_wall_fraction(start_z_ft: f32, height_ft: f32, z_wall_ft: f32) -> f32 {
    let b = 4.0 * height_ft - start_z_ft;
    let disc = (b * b - 16.0 * height_ft * (z_wall_ft - start_z_ft)).max(0.0);
    ((b + disc.sqrt()) / (8.0 * height_ft)).clamp(0.55, 0.995)
}

fn plan_over_the_fence(rng: &mut PresentationRng, kind: OverFenceKind) -> HitRoute {
    let bearing_deg = rng.range(-45.0, 45.0);
    let wall_ft = geometry::wall_distance_ft(bearing_deg);
    let start_z_ft = BALL_CONTACT_Y_M / geometry::FEET_TO_METERS;

    let height_ft = match kind {
        OverFenceKind::High => rng.range(83.0, 121.0),
        OverFenceKind::Scrape => rng.range(39.0, 62.0),
        OverFenceKind::Over | OverFenceKind::Deep => rng.range(50.0, 90.0),
    };

    let (u_wall, reach_ft, z_wall_ft) = match kind {
        OverFenceKind::Deep => {
            let reach_ft = rng.range(465.0, 520.0);
            let u_wall = wall_ft / reach_ft;
            let z_wall_ft = start_z_ft * (1.0 - u_wall) + 4.0 * height_ft * u_wall * (1.0 - u_wall);
            (u_wall, reach_ft, z_wall_ft)
        }
        OverFenceKind::Scrape => {
            let clearance_ft = rng.range(0.6, 4.0);
            let z_wall_ft = geometry::WALL_CAP_FT + clearance_ft;
            let u_wall = solve_wall_fraction(start_z_ft, height_ft, z_wall_ft);
            (u_wall, wall_ft / u_wall, z_wall_ft)
        }
        OverFenceKind::Over | OverFenceKind::High => {
            let clearance_ft = rng.range(6.0, 32.0);
            let z_wall_ft = geometry::WALL_CAP_FT + clearance_ft;
            let u_wall = solve_wall_fraction(start_z_ft, height_ft, z_wall_ft);
            (u_wall, wall_ft / u_wall, z_wall_ft)
        }
    };

    let home_contact = HitRoute::home_contact_pos();
    let wall_cross = geometry::field_point(bearing_deg, wall_ft, z_wall_ft);

    let (end_ft, end_z_ft) = match kind {
        OverFenceKind::Deep => (reach_ft, 0.0),
        _ => (reach_ft.max(wall_ft + 34.0), 2.0),
    };
    let beyond_end = geometry::field_point(bearing_deg, end_ft, end_z_ft);

    let dist_scale = wall_ft / 360.0;
    let wall_dur = match kind {
        OverFenceKind::Scrape => (1.52 * dist_scale + rng.range(-0.08, 0.14)).clamp(1.38, 1.88),
        OverFenceKind::Over => (1.78 * dist_scale + rng.range(-0.10, 0.16)).clamp(1.58, 2.18),
        OverFenceKind::High => (2.16 * dist_scale + rng.range(-0.10, 0.18)).clamp(1.96, 2.58),
        OverFenceKind::Deep => (1.68 * dist_scale + rng.range(-0.08, 0.14)).clamp(1.50, 2.04),
    };
    let extra_ft = (end_ft - wall_ft).max(20.0);
    let post_dur = match kind {
        OverFenceKind::Deep => (wall_dur * extra_ft / wall_ft).clamp(0.58, 0.92),
        _ => (wall_dur * extra_ft / wall_ft).clamp(0.40, 0.62),
    };

    let lift_to_wall_m = height_ft * u_wall * u_wall * geometry::FEET_TO_METERS;
    let lift_post_m =
        (height_ft * (1.0 - u_wall) * (1.0 - u_wall)).max(0.6) * geometry::FEET_TO_METERS;

    let t_wall = CONTACT_SECS + wall_dur;
    let t_end = t_wall + post_dur;
    let fade_delay = match kind {
        OverFenceKind::Deep => (post_dur * 0.50).clamp(0.26, 0.44),
        _ => (post_dur * 0.28).clamp(0.11, 0.20),
    };
    let fade_start = t_wall + fade_delay;
    let end_time = t_end + 0.15;

    let legs = vec![
        BallLeg {
            kind: LegKind::Flight,
            start: home_contact,
            end: wall_cross,
            lift_m: lift_to_wall_m,
            start_time: CONTACT_SECS,
            duration: wall_dur,
        },
        BallLeg {
            kind: LegKind::Flight,
            start: wall_cross,
            end: beyond_end,
            lift_m: lift_post_m,
            start_time: t_wall,
            duration: post_dur,
        },
    ];

    let family = match kind {
        OverFenceKind::Over => DRIVE_OVER_THE_FENCE,
        OverFenceKind::High => HIGH_FLY_INTO_THE_SEATS,
        OverFenceKind::Scrape => JUST_OVER_THE_WALL,
        OverFenceKind::Deep => DEEP_DRIVE_BEYOND_THE_SEATS,
    };

    HitRoute {
        family,
        bearing_deg,
        contact_time: CONTACT_SECS,
        first_bounce_time: None,
        pickup_time: None,
        pickup_pocket: None,
        fence_fade: Some((fade_start, t_end)),
        legs,
        gloves: Vec::new(),
        end_time,
    }
}

fn plan_off_the_foul_pole(rng: &mut PresentationRng) -> HitRoute {
    let bearing_deg = if rng.chance(0.5) { -45.0 } else { 45.0 };
    let pole_ft = geometry::wall_distance_ft(bearing_deg);
    let start_z_ft = BALL_CONTACT_Y_M / geometry::FEET_TO_METERS;
    let height_ft = rng.range(50.0, 90.0);

    // Keep the entire ball sphere strictly above WALL_CAP_FT (10.6 ft) and
    // strictly below POLE_HEIGHT_FT (49.0 ft), within [12.6, 46.6] ft.
    let clearance_ft = rng.range(3.0, 35.4);
    let pole_z_ft = (geometry::WALL_CAP_FT + clearance_ft).min(geometry::POLE_HEIGHT_FT - 3.0);
    let u_pole = solve_wall_fraction(start_z_ft, height_ft, pole_z_ft);

    let home_contact = HitRoute::home_contact_pos();
    let pole_hit = geometry::field_point(bearing_deg, pole_ft, pole_z_ft);
    let lift_to_pole_m = height_ft * u_pole * u_pole * geometry::FEET_TO_METERS;
    let pole_dur = (1.66 * (pole_ft / 333.0) + rng.range(-0.08, 0.16)).clamp(1.48, 2.02);

    let carom_bearing = bearing_deg - bearing_deg.signum() * rng.range(1.4, 3.4);
    let carom_ft = pole_ft - rng.range(14.0, 26.0);
    let carom_z_ft = (pole_z_ft * 0.45).clamp(4.0, 18.0);
    let carom_end = geometry::field_point(carom_bearing, carom_ft, carom_z_ft);
    let carom_lift_m = rng.range(2.0, 5.0) * geometry::FEET_TO_METERS;
    let carom_dur = rng.range(0.46, 0.62);

    let t_pole = CONTACT_SECS + pole_dur;
    let t_carom_end = t_pole + carom_dur;
    let fade_start = t_pole + 0.14;
    let end_time = t_carom_end + 0.15;

    let legs = vec![
        BallLeg {
            kind: LegKind::Flight,
            start: home_contact,
            end: pole_hit,
            lift_m: lift_to_pole_m,
            start_time: CONTACT_SECS,
            duration: pole_dur,
        },
        BallLeg {
            kind: LegKind::Carom,
            start: pole_hit,
            end: carom_end,
            lift_m: carom_lift_m,
            start_time: t_pole,
            duration: carom_dur,
        },
    ];

    HitRoute {
        family: OFF_THE_FOUL_POLE,
        bearing_deg,
        contact_time: CONTACT_SECS,
        first_bounce_time: Some(t_pole),
        pickup_time: None,
        pickup_pocket: None,
        fence_fade: Some((fade_start, t_carom_end)),
        legs,
        gloves: Vec::new(),
        end_time,
    }
}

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

fn clamp_fair_point(raw: Vec3, min_ft: f32, wall_margin_ft: f32, y_m: f32) -> Vec3 {
    let bearing = raw.x.atan2(-raw.z).to_degrees().clamp(-44.0, 44.0);
    let max_ft = (geometry::wall_distance_ft(bearing) - wall_margin_ft).max(min_ft);
    let dist_ft = (raw.x.hypot(raw.z) / geometry::FEET_TO_METERS).clamp(min_ft, max_ft);
    let mut pt = geometry::field_point(bearing, dist_ft, 0.0);
    pt.y = y_m;
    pt
}

/// An inside-the-park home run is eligible ONLY when a Fast or Average batter
/// completes the full 4-base circuit without being slowed/blocked by a Slow
/// lead runner or heavy bases-loaded traffic. Returns `Some(batter_finish_secs)`
/// when eligible, or `None` to fall back to an over-the-fence/pole homer.
fn inside_the_park_eligible(ctx: RouteContext<'_>) -> Option<f32> {
    let batter_adv = ctx
        .resolution
        .advances
        .iter()
        .find(|adv| adv.from_base.is_none())?;
    if batter_adv.to_base.is_some() || batter_adv.runner.speed == RunnerSpeed::Slow {
        return None;
    }
    let batting = usize::from(ctx.resolution.seat == Seat::NewYork);
    if ctx.before_diamonds[batting].bases[0].is_some_and(|runner| runner.speed == RunnerSpeed::Slow)
    {
        return None;
    }
    if ctx
        .resolution
        .advances
        .iter()
        .any(|adv| adv.from_base == Some(1) && adv.runner.speed == RunnerSpeed::Slow)
    {
        return None;
    }
    let (actual_finish, unblocked_finish) =
        play_motion::batter_finish_secs(&ctx.resolution.advances, CONTACT_SECS)?;
    if actual_finish > unblocked_finish + 1e-3 {
        return None;
    }
    if actual_finish - CONTACT_SECS > MAX_INSIDE_PARK_CIRCUIT_SECS {
        return None;
    }
    Some(actual_finish)
}

fn plan_inside_the_park(rng: &mut PresentationRng, batter_finish_secs: f32) -> HitRoute {
    // Bias slightly toward deep alleys and Harbor Arcade's +14 deg 412 ft pocket
    // while retaining continuous support across the full fair fan [-45, +45].
    let bearing_deg = if rng.chance(0.55) {
        if rng.chance(0.65) {
            rng.range(8.0, 28.0)
        } else {
            -rng.range(10.0, 30.0)
        }
    } else {
        rng.range(-45.0, 45.0)
    };
    let wall_ft = geometry::wall_distance_ft(bearing_deg);

    let pickup_bearing = clamp_to_fence_section(bearing_deg, bearing_deg + rng.range(-5.0, 5.0));
    let pick_wall_ft = geometry::wall_distance_ft(pickup_bearing);
    let first_ft = (wall_ft * rng.range(0.12, 0.89))
        .max(40.0)
        .min(pick_wall_ft * 0.88);
    let recovery_frac = rng.range(0.85, 0.992);
    let pickup_ft = (pick_wall_ft * recovery_frac)
        .max(first_ft + 16.0)
        .min(pick_wall_ft * 0.992);

    let home_contact = HitRoute::home_contact_pos();
    let mut first_bounce = geometry::field_point(bearing_deg, first_ft, 0.0);
    first_bounce.y = BALL_RADIUS_M;
    let mut pickup_pocket = geometry::field_point(pickup_bearing, pickup_ft, 0.0);
    pickup_pocket.y = GLOVE_POCKET_Y_M;

    // Cutoff man lines up between the deep retrieval and home plate.
    let cutoff_bearing =
        (pickup_bearing.clamp(-45.0, 45.0) * 0.35 + rng.range(-10.0, 10.0)).clamp(-20.0, 20.0);
    let cutoff_ft = rng.range(115.0, 170.0);
    let mut cutoff_pocket = geometry::field_point(cutoff_bearing, cutoff_ft, 0.0);
    cutoff_pocket.y = GLOVE_POCKET_Y_M + 0.30;

    // Catcher receives the late relay right in front of home plate on the cutoff line.
    let mut home_catcher_pocket = geometry::field_point(cutoff_bearing, 7.0, 0.0);
    home_catcher_pocket.y = GLOVE_POCKET_Y_M;

    let first_m = first_ft * geometry::FEET_TO_METERS;
    let flight_lift = (first_m * rng.range(0.055, 0.145)).clamp(2.8, 15.5);
    let flight_dur = (0.38 + first_ft / 460.0 + rng.range(-0.04, 0.08)).clamp(0.48, 1.18);
    let hop_lifts = [
        rng.range(1.6, 2.6),
        rng.range(0.85, 1.35),
        rng.range(0.42, 0.72),
    ];

    let throw1_dist_m = pickup_pocket.distance(cutoff_pocket);
    let throw1_speed = rng.range(88.0, 106.0);
    let throw1_dur = (throw1_dist_m / throw1_speed).clamp(0.50, 0.84);
    let throw1_lift = rng.range(2.4, 4.8);

    let throw2_dist_m = cutoff_pocket.distance(home_catcher_pocket);
    let throw2_speed = rng.range(84.0, 102.0);
    let throw2_dur = (throw2_dist_m / throw2_speed).clamp(0.42, 0.68);
    let throw2_lift = rng.range(1.4, 3.0);

    // Fit chase + cutoff relay so the throw to home arrives strictly AFTER the batter scores.
    let target_home_catch =
        batter_finish_secs + rng.range(HOME_RELAY_MARGIN_MIN_SECS, HOME_RELAY_MARGIN_MAX_SECS);
    let relay_total = 2.0 * POCKET_HOLD_SECS + throw1_dur + throw2_dur;
    let t_first = CONTACT_SECS + flight_dur;
    let chase_dur = (target_home_catch - relay_total - t_first).max(MIN_INSIDE_CHASE_SECS);

    let mut hop1 = first_bounce.lerp(pickup_pocket, 1.0 / 3.0);
    hop1.y = BALL_RADIUS_M;
    let mut hop2 = first_bounce.lerp(pickup_pocket, 2.0 / 3.0);
    hop2.y = BALL_RADIUS_M;
    let hop_durs = [chase_dur * 0.44, chase_dur * 0.32, chase_dur * 0.24];

    let t_hop1 = t_first + hop_durs[0];
    let t_hop2 = t_hop1 + hop_durs[1];
    let t_pickup = t_hop2 + hop_durs[2];
    let t_outfield_release = t_pickup + POCKET_HOLD_SECS;
    let t_cutoff_catch = t_outfield_release + throw1_dur;
    let t_relay_release = t_cutoff_catch + POCKET_HOLD_SECS;
    let t_home_catch = t_relay_release + throw2_dur;
    let end_time = t_home_catch + 0.18;

    let legs = vec![
        BallLeg {
            kind: LegKind::Flight,
            start: home_contact,
            end: first_bounce,
            lift_m: flight_lift,
            start_time: CONTACT_SECS,
            duration: flight_dur,
        },
        BallLeg {
            kind: LegKind::Bounce,
            start: first_bounce,
            end: hop1,
            lift_m: hop_lifts[0],
            start_time: t_first,
            duration: hop_durs[0],
        },
        BallLeg {
            kind: LegKind::Bounce,
            start: hop1,
            end: hop2,
            lift_m: hop_lifts[1],
            start_time: t_hop1,
            duration: hop_durs[1],
        },
        BallLeg {
            kind: LegKind::Bounce,
            start: hop2,
            end: pickup_pocket,
            lift_m: hop_lifts[2],
            start_time: t_hop2,
            duration: hop_durs[2],
        },
        BallLeg {
            kind: LegKind::Throw,
            start: pickup_pocket,
            end: cutoff_pocket,
            lift_m: throw1_lift,
            start_time: t_outfield_release,
            duration: throw1_dur,
        },
        BallLeg {
            kind: LegKind::Throw,
            start: cutoff_pocket,
            end: home_catcher_pocket,
            lift_m: throw2_lift,
            start_time: t_relay_release,
            duration: throw2_dur,
        },
    ];

    let fair_pick_bearing = pickup_bearing.clamp(-44.0, 44.0);
    let out_dir = geometry::bearing_dir(fair_pick_bearing);
    let side_dir = Vec3::new(-out_dir.z, 0.0, out_dir.x);
    let lateral = if fair_pick_bearing < 0.0 { 9.0 } else { -9.0 };
    let fielder_start = clamp_fair_point(
        pickup_pocket - out_dir * 10.0 + side_dir * lateral,
        120.0,
        8.0,
        GLOVE_POCKET_Y_M,
    );
    let cutoff_start = clamp_fair_point(
        cutoff_pocket + Vec3::new(if cutoff_bearing < 0.0 { 2.5 } else { -2.5 }, 0.0, -3.5),
        85.0,
        20.0,
        cutoff_pocket.y,
    );
    let catcher_start =
        geometry::field_point((cutoff_bearing + 14.0).clamp(-35.0, 35.0), 11.0, 0.0)
            + Vec3::Y * GLOVE_POCKET_Y_M;

    // Diving fielder near first bounce misses cleanly without occluding the live ball.
    let dive_ft = (first_ft + 6.0).clamp(40.0, wall_ft - 18.0);
    let dive_dir = geometry::bearing_dir(bearing_deg);
    let dive_side = Vec3::new(-dive_dir.z, 0.0, dive_dir.x);
    let inward = if bearing_deg <= 0.0 { 1.0 } else { -1.0 };
    let dive_anchor = geometry::field_point(bearing_deg, dive_ft, 0.0);
    let dive_end = clamp_fair_point(
        dive_anchor + dive_side * (inward * rng.range(3.8, 5.2)),
        35.0,
        12.0,
        GLOVE_POCKET_Y_M,
    );
    let dive_start = clamp_fair_point(
        dive_end + dive_side * (inward * 7.5),
        35.0,
        12.0,
        GLOVE_POCKET_Y_M,
    );
    let t_dive = t_first + hop_durs[0] * 0.18;

    let gloves = vec![
        GloveAppearance {
            approach_from: fielder_start,
            pocket_pos: pickup_pocket,
            face_target: Vec3::ZERO,
            appear_time: (t_pickup - 0.90).max(t_first),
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
            approach_from: catcher_start,
            pocket_pos: home_catcher_pocket,
            face_target: cutoff_pocket,
            appear_time: (t_home_catch - 0.32).max(t_relay_release),
            catch_time: t_home_catch,
            hide_time: end_time,
            pocket_occlude_until: Some(end_time),
        },
        GloveAppearance {
            approach_from: dive_start,
            pocket_pos: dive_end,
            face_target: Vec3::ZERO,
            appear_time: (t_dive - 0.42).max(CONTACT_SECS + 0.10),
            catch_time: t_dive,
            hide_time: (t_dive + 0.42).min(t_pickup),
            pocket_occlude_until: None,
        },
    ];

    HitRoute {
        family: INSIDE_THE_PARK,
        bearing_deg,
        contact_time: CONTACT_SECS,
        first_bounce_time: Some(t_first),
        pickup_time: Some(t_pickup),
        pickup_pocket: Some(pickup_pocket),
        fence_fade: None,
        legs,
        gloves,
        end_time,
    }
}

pub(super) fn plan(ctx: RouteContext<'_>, rng: &mut PresentationRng) -> Option<HitRoute> {
    let inside_finish = inside_the_park_eligible(ctx);
    let inside_weight = if inside_finish.is_some() { 1.0 } else { 0.0 };
    let route = match rng.weighted_index(&[62.0, 24.0, 9.0, 2.0, 2.0, inside_weight]) {
        0 => plan_over_the_fence(rng, OverFenceKind::Over),
        1 => plan_over_the_fence(rng, OverFenceKind::High),
        2 => plan_over_the_fence(rng, OverFenceKind::Scrape),
        3 => plan_over_the_fence(rng, OverFenceKind::Deep),
        4 => plan_off_the_foul_pole(rng),
        _ => plan_inside_the_park(
            rng,
            inside_finish.expect("Inside the park weight is positive only when eligible"),
        ),
    };
    Some(route)
}

#[cfg(test)]
mod tests {
    use super::super::{CONTACT_SECS, HitRoute, RouteContext, geometry, plan_route};
    use baseball_highlights_unfolded::{
        Card, Diamond, Hit, HitBox, PlayResolution, ResolutionKind, Runner, RunnerAdvance,
        RunnerSpeed, Seat, Threat,
    };
    use bevy::prelude::Vec3;
    use std::collections::BTreeMap;

    fn make_runner(id: &str, instance: u8, speed: RunnerSpeed) -> Runner {
        Runner {
            card: Card {
                identity: id.parse().unwrap(),
                instance,
            },
            speed,
        }
    }

    fn make_homer(
        occurrence: u32,
        seat: Seat,
        speed: RunnerSpeed,
        before: [Diamond; 2],
        extra_advances: Vec<RunnerAdvance>,
    ) -> (PlayResolution, [Diamond; 2], [Diamond; 2]) {
        let batter = make_runner("FA-067", 1, speed);
        let mut advances = extra_advances;
        advances.push(RunnerAdvance {
            runner: batter,
            from_base: None,
            to_base: None,
        });
        let batting = usize::from(seat == Seat::NewYork);
        let mut after = before;
        let runs = advances.len() as u16;
        after[batting].bases = [None; 3];
        after[batting].score += runs;
        let res = PlayResolution {
            occurrence,
            seat,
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
            advances,
            removed: [None; 3],
            runs,
            diamonds: after,
        };
        (res, before, after)
    }

    fn horiz_ft(p: Vec3) -> f32 {
        p.x.hypot(p.z) / geometry::FEET_TO_METERS
    }

    #[test]
    fn over_the_fence_homers_clear_directional_wall_before_fading_across_all_four_fence_families() {
        let mut by_family: BTreeMap<&'static str, Vec<HitRoute>> = BTreeMap::new();
        for occ in 1_u32..=1200 {
            let (res, before, after) = make_homer(
                occ,
                Seat::NewYork,
                RunnerSpeed::Slow,
                [Diamond::default(); 2],
                Vec::new(),
            );
            let route = plan_route(RouteContext {
                game_number: 1,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .expect("HomeRun must plan a complete HitRoute");
            by_family.entry(route.family).or_default().push(route);
        }

        for expected in [
            "Drive over the fence",
            "High fly into the seats",
            "Just over the wall",
            "Deep drive beyond the seats",
        ] {
            let routes = by_family
                .get(expected)
                .unwrap_or_else(|| panic!("Expected family '{expected}' within 1200 occurrences"));
            assert!(!routes.is_empty());

            for route in routes {
                assert!((route.contact_time - CONTACT_SECS).abs() < 1e-6);
                assert!((-45.0..=45.0).contains(&route.bearing_deg));
                assert!(route.gloves.is_empty(), "{expected} must spawn zero gloves");
                assert!(route.first_bounce_time.is_none());
                assert!(route.pickup_time.is_none());
                assert!(route.pickup_pocket.is_none());

                let wall_ft = geometry::wall_distance_ft(route.bearing_deg);
                let wall_t = route.legs[0].end_time();
                let at_wall = route.sample_ball(wall_t);
                assert!(
                    at_wall.visible && (at_wall.transform.scale.x - 1.0).abs() < 1e-4,
                    "{expected} must be full-scale visible when crossing the wall at t={wall_t:.3}"
                );
                let dist_at_wall = horiz_ft(at_wall.transform.translation);
                assert!(
                    (dist_at_wall - wall_ft).abs() < 0.25,
                    "{expected} leg 0 end ({dist_at_wall:.2} ft) must intersect directional wall ({wall_ft:.2} ft)"
                );
                let z_at_wall_ft = at_wall.transform.translation.y / geometry::FEET_TO_METERS;
                let clearance_ft = z_at_wall_ft - geometry::WALL_CAP_FT;
                assert!(
                    clearance_ft > 0.5,
                    "{expected} clearance ({clearance_ft:.2} ft) must be strictly positive above WALL_CAP_FT"
                );
                match expected {
                    "Just over the wall" => {
                        assert!(
                            (0.55..=4.05).contains(&clearance_ft),
                            "Just over the wall clearance {clearance_ft:.2} ft outside [0.6, 4.0]"
                        );
                    }
                    "Drive over the fence" | "High fly into the seats" => {
                        assert!(
                            (5.95..=32.05).contains(&clearance_ft),
                            "{expected} clearance {clearance_ft:.2} ft outside [6.0, 32.0]"
                        );
                    }
                    "Deep drive beyond the seats" => {
                        let end_ft = horiz_ft(route.legs.last().unwrap().end);
                        assert!(
                            (464.5..=520.5).contains(&end_ft),
                            "Deep drive carry {end_ft:.1} ft outside [465, 520]"
                        );
                    }
                    _ => unreachable!(),
                }

                // Fade strictly AFTER crossing the wall cap, and hide cleanly by fade_end.
                let (fade_start, fade_end) = route
                    .fence_fade
                    .expect("Over-the-fence homer must specify fence_fade");
                assert!(
                    fade_start > wall_t + 0.05 && fade_end > fade_start,
                    "{expected} fence_fade ({fade_start:.3}, {fade_end:.3}) must begin strictly after wall_t ({wall_t:.3})"
                );
                assert!(
                    !route.sample_ball(fade_end + 0.01).visible,
                    "{expected} must be hidden after fade_end"
                );
            }
        }
    }

    #[test]
    fn off_the_foul_pole_strikes_both_poles_above_cap_within_pole_height_caroms_and_fades() {
        use super::super::LegKind;
        use crate::tabletop::equipment::BALL_RADIUS_M;

        let mut left_hits = 0usize;
        let mut right_hits = 0usize;
        for occ in 1_u32..=2500 {
            let (res, before, after) = make_homer(
                occ,
                Seat::NewYork,
                RunnerSpeed::Slow,
                [Diamond::default(); 2],
                Vec::new(),
            );
            let route = plan_route(RouteContext {
                game_number: 2,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .unwrap();
            if route.family != "Off the foul pole" {
                continue;
            }
            if (route.bearing_deg + 45.0).abs() < 1e-4 {
                left_hits += 1;
            } else if (route.bearing_deg - 45.0).abs() < 1e-4 {
                right_hits += 1;
            } else {
                panic!(
                    "Off the foul pole must hit +/-45 deg, got {}",
                    route.bearing_deg
                );
            }

            assert!(route.gloves.is_empty());
            assert!(route.pickup_time.is_none());
            assert!(route.pickup_pocket.is_none());
            let pole_t = route
                .first_bounce_time
                .expect("Off the foul pole must record pole contact time");
            assert!((pole_t - route.legs[0].end_time()).abs() < 1e-5);

            let at_pole = route.sample_ball(pole_t);
            assert!(at_pole.visible && (at_pole.transform.scale.x - 1.0).abs() < 1e-4);
            let expected_pole_ft = if route.bearing_deg < 0.0 {
                333.0
            } else {
                318.0
            };
            let actual_ft = horiz_ft(at_pole.transform.translation);
            assert!(
                (actual_ft - expected_pole_ft).abs() < 0.15,
                "Pole strike at {:.1} deg must hit exact pole distance {expected_pole_ft} ft, got {actual_ft:.2} ft",
                route.bearing_deg
            );
            let pole_z_ft = at_pole.transform.translation.y / geometry::FEET_TO_METERS;
            assert!(
                (12.6..=46.6).contains(&pole_z_ft)
                    && pole_z_ft > geometry::WALL_CAP_FT
                    && pole_z_ft < geometry::POLE_HEIGHT_FT,
                "Pole strike height {pole_z_ft:.2} ft outside (WALL_CAP_FT, POLE_HEIGHT_FT)"
            );
            assert!(
                at_pole.transform.translation.y - BALL_RADIUS_M
                    > geometry::WALL_CAP_FT * geometry::FEET_TO_METERS,
                "Entire ball must clear above WALL_CAP_FT on foul pole strike"
            );
            assert!(
                at_pole.transform.translation.y + BALL_RADIUS_M
                    < geometry::POLE_HEIGHT_FT * geometry::FEET_TO_METERS,
                "Entire ball must stay below POLE_HEIGHT_FT on foul pole strike"
            );

            assert_eq!(
                route.legs[1].kind,
                LegKind::Carom,
                "Off the foul pole must carom via LegKind::Carom"
            );
            assert!(route.legs[1].start.distance(at_pole.transform.translation) < 1e-3);

            let (fade_start, fade_end) = route
                .fence_fade
                .expect("Off the foul pole must fade cleanly after carom");
            assert!(
                fade_start > pole_t + 0.05 && fade_end > fade_start,
                "Pole fade ({fade_start:.3}, {fade_end:.3}) must start strictly after pole_t ({pole_t:.3})"
            );
            assert!(!route.sample_ball(fade_end + 0.01).visible);
        }
        assert!(
            left_hits >= 5 && right_hits >= 5,
            "Off the foul pole must exercise both LF ({left_hits}) and RF ({right_hits}) poles"
        );
    }

    #[test]
    fn inside_the_park_is_live_relayed_to_home_after_batter_scores_and_strictly_eligibility_gated()
    {
        use super::super::{LegKind, POCKET_HOLD_SECS};
        use crate::tabletop::play_motion;

        // 1. Eligible cases: Fast and Average batters on empty bases.
        for speed in [RunnerSpeed::Fast, RunnerSpeed::Average] {
            let mut found = 0usize;
            for occ in 1_u32..=2500 {
                let (res, before, after) = make_homer(
                    occ,
                    Seat::NewYork,
                    speed,
                    [Diamond::default(); 2],
                    Vec::new(),
                );
                let route = plan_route(RouteContext {
                    game_number: 3,
                    resolution: &res,
                    before_diamonds: &before,
                    after_diamonds: &after,
                })
                .unwrap();
                if route.family != "Inside the park" {
                    continue;
                }
                found += 1;

                // Strictly live ball in play: ZERO fence_fade.
                assert!(
                    route.fence_fade.is_none(),
                    "Inside the park must never use fence_fade"
                );
                let first_t = route
                    .first_bounce_time
                    .expect("Inside the park must record first turf bounce");
                let pickup_t = route
                    .pickup_time
                    .expect("Inside the park must record outfielder pickup");
                let pickup_pocket = route
                    .pickup_pocket
                    .expect("Inside the park must record pickup pocket");
                assert!(first_t > route.contact_time && pickup_t - first_t >= 0.85);

                let first_pos = route.legs[0].end;
                let first_ft = horiz_ft(first_pos);
                let wall_ft = geometry::wall_distance_ft(route.bearing_deg);
                assert!(
                    first_ft >= wall_ft * 0.115 && first_ft <= wall_ft * 0.895,
                    "Inside the park first bounce {first_ft:.1} ft outside [0.12, 0.89] of {wall_ft:.1} ft"
                );

                let pick_bearing = pickup_pocket.x.atan2(-pickup_pocket.z).to_degrees();
                let pick_ft = horiz_ft(pickup_pocket);
                let pick_wall_ft = geometry::wall_distance_ft(pick_bearing);
                let pick_frac = pick_ft / pick_wall_ft;
                assert!(
                    (0.845..=0.995).contains(&pick_frac),
                    "Inside the park pickup fraction {pick_frac:.3} outside [0.85, 0.992]"
                );

                // Two-throw cutoff relay to home plate (outfielder -> cutoff -> home).
                let throws: Vec<_> = route
                    .legs
                    .iter()
                    .filter(|leg| leg.kind == LegKind::Throw)
                    .collect();
                assert_eq!(
                    throws.len(),
                    2,
                    "Inside the park must execute a two-throw cutoff relay to home"
                );
                assert!(route.gloves.len() >= 3);

                // Pocket occlusion at outfielder and cutoff gloves.
                assert!(!route.sample_ball(pickup_t + POCKET_HOLD_SECS * 0.5).visible);
                assert!(throws[0].start.distance(pickup_pocket) < 1e-4);
                assert!(throws[0].start_time >= pickup_t + POCKET_HOLD_SECS - 1e-4);

                let cutoff_catch = throws[0].end_time();
                let cutoff_pos = throws[0].end;
                assert!(
                    !route
                        .sample_ball(cutoff_catch + POCKET_HOLD_SECS * 0.5)
                        .visible
                );
                assert!(throws[1].start.distance(cutoff_pos) < 1e-4);
                assert!(throws[1].start_time >= cutoff_catch + POCKET_HOLD_SECS - 1e-4);

                // Relay targets home plate (within 3.5 m of origin).
                let home_target = throws[1].end;
                assert!(
                    home_target.x.hypot(home_target.z) < 3.5,
                    "Inside the park relay must throw to home plate, landed {:.2} m away",
                    home_target.x.hypot(home_target.z)
                );

                // Relay MUST arrive strictly AFTER batter crosses home plate!
                let batter_finish = route.contact_time + 4.0 * play_motion::base_duration(speed);
                let relay_arrive = throws[1].end_time();
                assert!(
                    relay_arrive > batter_finish + 0.15,
                    "{speed:?} batter crosses home at {batter_finish:.2} s, but relay arrived at {relay_arrive:.2} s"
                );

                // Every glove starts strictly inside fair ground and in front of the fence.
                for (g_idx, glove) in route.gloves.iter().enumerate() {
                    let b = glove
                        .approach_from
                        .x
                        .atan2(-glove.approach_from.z)
                        .to_degrees();
                    let d = horiz_ft(glove.approach_from);
                    assert!(
                        (-45.5..=45.5).contains(&b),
                        "Inside-park glove {g_idx} started outside fair fan at {b:.1} deg"
                    );
                    assert!(
                        d < geometry::wall_distance_ft(b),
                        "Inside-park glove {g_idx} started behind fence ({d:.1} >= {:.1})",
                        geometry::wall_distance_ft(b)
                    );
                }
            }
            assert!(
                found >= 5,
                "Expected Inside the park for eligible {speed:?} batter within 2500 occurrences, got {found}"
            );
        }

        // 2. Ineligible: Slow batter on empty bases -> NEVER Inside the park.
        for occ in 1_u32..=2000 {
            let (res, before, after) = make_homer(
                occ,
                Seat::NewYork,
                RunnerSpeed::Slow,
                [Diamond::default(); 2],
                Vec::new(),
            );
            let route = plan_route(RouteContext {
                game_number: 3,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .unwrap();
            assert_ne!(
                route.family, "Inside the park",
                "Slow batter must NEVER get Inside the park (occ={occ})"
            );
        }

        // 3. Ineligible: Fast batter blocked behind a Slow runner on 1B -> NEVER Inside the park.
        let slow_lead = make_runner("FA-096", 2, RunnerSpeed::Slow);
        let mut before_blocked = [Diamond::default(); 2];
        before_blocked[1].bases[0] = Some(slow_lead);
        for occ in 1_u32..=2000 {
            let (res, before, after) = make_homer(
                occ,
                Seat::NewYork,
                RunnerSpeed::Fast,
                before_blocked,
                vec![RunnerAdvance {
                    runner: slow_lead,
                    from_base: Some(1),
                    to_base: None,
                }],
            );
            let route = plan_route(RouteContext {
                game_number: 3,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .unwrap();
            assert_ne!(
                route.family, "Inside the park",
                "Fast batter blocked behind Slow 1B runner must NEVER get Inside the park (occ={occ})"
            );
        }

        // 4. Ineligible: Average batter with bases loaded (heavy traffic) -> NEVER Inside the park.
        let r1 = make_runner("FA-065", 2, RunnerSpeed::Average);
        let r2 = make_runner("FA-065", 3, RunnerSpeed::Average);
        let r3 = make_runner("FA-065", 4, RunnerSpeed::Average);
        let mut before_loaded = [Diamond::default(); 2];
        before_loaded[1].bases = [Some(r1), Some(r2), Some(r3)];
        for occ in 1_u32..=2000 {
            let (res, before, after) = make_homer(
                occ,
                Seat::NewYork,
                RunnerSpeed::Average,
                before_loaded,
                vec![
                    RunnerAdvance {
                        runner: r3,
                        from_base: Some(3),
                        to_base: None,
                    },
                    RunnerAdvance {
                        runner: r2,
                        from_base: Some(2),
                        to_base: None,
                    },
                    RunnerAdvance {
                        runner: r1,
                        from_base: Some(1),
                        to_base: None,
                    },
                ],
            );
            let route = plan_route(RouteContext {
                game_number: 3,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .unwrap();
            assert_ne!(
                route.family, "Inside the park",
                "Average batter with bases-loaded traffic must NEVER get Inside the park (occ={occ})"
            );
        }
    }

    #[test]
    fn broad_ten_thousand_seed_sweep_covers_all_six_families_nine_sectors_both_poles_and_deep_pocket()
     {
        use super::super::{LegKind, PreviousRoute};
        use crate::tabletop::play_motion;

        let mut family_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut sectors = [0usize; 9];
        let mut left_pole = 0usize;
        let mut right_pole = 0usize;
        let mut pocket_over_wall = 0usize;
        let mut pocket_inside = 0usize;

        for occ in 1_u32..=10_000 {
            let speed = if occ % 2 == 0 {
                RunnerSpeed::Fast
            } else {
                RunnerSpeed::Average
            };
            let (res, before, after) = make_homer(
                occ,
                if occ % 3 == 0 {
                    Seat::SanFrancisco
                } else {
                    Seat::NewYork
                },
                speed,
                [Diamond::default(); 2],
                Vec::new(),
            );
            let route = plan_route(RouteContext {
                game_number: ((occ % 7) + 1) as u8,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .expect("Every HomeRun must plan a valid HitRoute");

            *family_counts.entry(route.family).or_default() += 1;
            sectors[PreviousRoute::bearing_sector(route.bearing_deg)] += 1;
            assert!((route.contact_time - CONTACT_SECS).abs() < 1e-6);
            assert!((-45.0..=45.0).contains(&route.bearing_deg));

            // Bat sweeps strictly toward sampled outgoing bearing.
            let prev = route.sample_bat(route.contact_time - 0.008);
            let next = route.sample_bat(route.contact_time + 0.008);
            let vel = Vec3::new(
                next.strike_point.x - prev.strike_point.x,
                0.0,
                next.strike_point.z - prev.strike_point.z,
            )
            .normalize();
            assert!(
                vel.dot(geometry::bearing_dir(route.bearing_deg)) > 0.99,
                "Bat follow-through diverged from bearing {} deg",
                route.bearing_deg
            );

            let wall_ft = geometry::wall_distance_ft(route.bearing_deg);
            let in_pocket = (12.0..=16.0).contains(&route.bearing_deg) && wall_ft > 400.0;

            match route.family {
                "Off the foul pole" => {
                    if route.bearing_deg < 0.0 {
                        left_pole += 1;
                    } else {
                        right_pole += 1;
                    }
                    let pole_t = route.first_bounce_time.unwrap();
                    let pole_z_ft = route.sample_ball(pole_t).transform.translation.y
                        / geometry::FEET_TO_METERS;
                    assert!(
                        pole_z_ft > geometry::WALL_CAP_FT && pole_z_ft < geometry::POLE_HEIGHT_FT
                    );
                    assert_eq!(route.legs[1].kind, LegKind::Carom);
                    let (fade_start, fade_end) = route.fence_fade.unwrap();
                    assert!(fade_start > pole_t && fade_end > fade_start);
                }
                "Inside the park" => {
                    assert!(route.fence_fade.is_none());
                    assert!(route.pickup_time.is_some());
                    if in_pocket {
                        pocket_inside += 1;
                    }
                    let last_throw = route
                        .legs
                        .iter()
                        .rev()
                        .find(|l| l.kind == LegKind::Throw)
                        .unwrap();
                    let batter_finish =
                        route.contact_time + 4.0 * play_motion::base_duration(speed);
                    assert!(
                        last_throw.end_time() > batter_finish + 0.15,
                        "Inside-the-park relay arrived before batter scored (occ={occ})"
                    );
                }
                _ => {
                    let wall_t = route.legs[0].end_time();
                    let at_wall = route.sample_ball(wall_t);
                    let wall_z_ft = at_wall.transform.translation.y / geometry::FEET_TO_METERS;
                    assert!(
                        wall_z_ft > geometry::WALL_CAP_FT + 0.5,
                        "{} failed positive wall clearance at {:.1} deg: {wall_z_ft:.2} ft",
                        route.family,
                        route.bearing_deg
                    );
                    let (fade_start, fade_end) = route.fence_fade.unwrap();
                    assert!(
                        fade_start > wall_t + 0.05 && fade_end > fade_start,
                        "{} started fading before crossing wall (wall_t={wall_t:.3}, fade_start={fade_start:.3})",
                        route.family
                    );
                    if in_pocket {
                        pocket_over_wall += 1;
                    }
                }
            }
        }

        for expected in [
            "Drive over the fence",
            "High fly into the seats",
            "Just over the wall",
            "Deep drive beyond the seats",
            "Off the foul pole",
            "Inside the park",
        ] {
            let count = family_counts.get(expected).copied().unwrap_or(0);
            assert!(
                count >= 50,
                "Expected broad representation for '{expected}' in 10,000 draws, got {count}"
            );
        }
        for (sector, &count) in sectors.iter().enumerate() {
            assert!(
                count >= 500,
                "Bearing sector {sector} under-covered in 10,000 draws: {count}"
            );
        }
        assert!(
            left_pole >= 50 && right_pole >= 50,
            "Both foul poles must be exercised: LF={left_pole}, RF={right_pole}"
        );
        assert!(
            pocket_over_wall >= 200,
            "Harbor Arcade +14 deg 412 ft pocket must be cleared repeatedly, got {pocket_over_wall}"
        );
        assert!(
            pocket_inside >= 5,
            "Deep +14 deg pocket should be reached by inside-the-park chases, got {pocket_inside}"
        );
    }

    #[test]
    fn cross_seat_replay_parity_and_mild_repeat_avoidance_for_homers() {
        use super::super::{PreviousRoute, plan_route_with_previous};

        let (res, before, after) = make_homer(
            19,
            Seat::NewYork,
            RunnerSpeed::Average,
            [Diamond::default(); 2],
            Vec::new(),
        );
        let ctx = RouteContext {
            game_number: 2,
            resolution: &res,
            before_diamonds: &before,
            after_diamonds: &after,
        };
        let seat_a = plan_route_with_previous(ctx, None).unwrap();
        let seat_b = plan_route_with_previous(ctx, None).unwrap();
        assert_eq!(
            seat_a, seat_b,
            "Same homer occurrence must replay identically across both seats"
        );

        let same_prev = PreviousRoute::from_route(&seat_a);
        let resampled_a = plan_route_with_previous(ctx, Some(same_prev)).unwrap();
        let resampled_b = plan_route_with_previous(ctx, Some(same_prev)).unwrap();
        assert_eq!(
            resampled_a, resampled_b,
            "Repeat-avoidance resample must stay deterministic across seats"
        );
        assert_ne!(
            seat_a.bearing_deg, resampled_a.bearing_deg,
            "Repeat avoidance should resample when previous matched family and sector"
        );

        // Multiple occurrences vary across families/bearings.
        let mut distinct_bearings = 0usize;
        let mut prev = None;
        let mut last_bearing = None;
        for occ in 1_u32..=12 {
            let (r, b, a) = make_homer(
                occ,
                Seat::NewYork,
                RunnerSpeed::Average,
                [Diamond::default(); 2],
                Vec::new(),
            );
            let route = plan_route_with_previous(
                RouteContext {
                    game_number: 2,
                    resolution: &r,
                    before_diamonds: &b,
                    after_diamonds: &a,
                },
                prev,
            )
            .unwrap();
            if last_bearing.is_some_and(|lb: f32| (lb - route.bearing_deg).abs() > 1e-3) {
                distinct_bearings += 1;
            }
            last_bearing = Some(route.bearing_deg);
            prev = Some(PreviousRoute::from_route(&route));
        }
        assert!(distinct_bearings >= 10);
    }
}
