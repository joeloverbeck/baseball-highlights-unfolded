//! Single hit routes (#85 ordinary single; #86 extends to all six single families).
use super::{
    BallLeg, CONTACT_SECS, GloveAppearance, HitRoute, LegKind, POCKET_HOLD_SECS, PresentationRng,
    RouteContext, geometry,
};
use crate::tabletop::equipment::{BALL_RADIUS_M, GLOVE_POCKET_Y_M};
use bevy::prelude::Vec3;

/// Plan one ordinary single: mound pitch -> bat contact at `0.600 s` -> low liner
/// bouncing on the outfield turf -> short hop into the saddle-leather H-web glove
/// pocket -> brief pocket occlusion -> return throw originating from the exact
/// pickup pocket to a cutoff glove.
pub(super) fn plan(_ctx: RouteContext<'_>, rng: &mut PresentationRng) -> Option<HitRoute> {
    let bearing_deg = rng.range(-32.0, 32.0);
    let wall_ft = geometry::wall_distance_ft(bearing_deg);

    let first_ft = rng.range(132.0, 178.0).min(wall_ft * 0.65);
    let pickup_ft = rng
        .range(first_ft + 38.0, first_ft + 64.0)
        .min(wall_ft * 0.80);
    let pickup_bearing = (bearing_deg + rng.range(-3.0, 3.0)).clamp(-42.0, 42.0);
    let mid_ft = first_ft + (pickup_ft - first_ft) * 0.56;
    let mid_bearing = bearing_deg + (pickup_bearing - bearing_deg) * 0.56;

    let home_contact = HitRoute::home_contact_pos();
    let mut first_bounce = geometry::field_point(bearing_deg, first_ft, 0.0);
    first_bounce.y = BALL_RADIUS_M;
    let mut mid_bounce = geometry::field_point(mid_bearing, mid_ft, 0.0);
    mid_bounce.y = BALL_RADIUS_M;
    let mut pickup_pocket = geometry::field_point(pickup_bearing, pickup_ft, 0.0);
    pickup_pocket.y = GLOVE_POCKET_Y_M;

    let cutoff_bearing = rng.range(-16.0, 16.0);
    let cutoff_ft = rng.range(108.0, 142.0);
    let mut cutoff_pocket = geometry::field_point(cutoff_bearing, cutoff_ft, 0.0);
    cutoff_pocket.y = GLOVE_POCKET_Y_M;

    let flight_dur = rng.range(0.62, 0.70);
    let hop1_dur = 0.25;
    let hop2_dur = 0.19;
    let throw_dur = 0.54;

    let t_bounce = CONTACT_SECS + flight_dur;
    let t_mid = t_bounce + hop1_dur;
    let t_pickup = t_mid + hop2_dur;
    let t_release = t_pickup + POCKET_HOLD_SECS;
    let t_cutoff = t_release + throw_dur;
    let end_time = t_cutoff + 0.18;

    let flight_lift = rng.range(5.4, 8.2);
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
            end: mid_bounce,
            lift_m: 2.1,
            start_time: t_bounce,
            duration: hop1_dur,
        },
        BallLeg {
            kind: LegKind::Bounce,
            start: mid_bounce,
            end: pickup_pocket,
            lift_m: 1.0,
            start_time: t_mid,
            duration: hop2_dur,
        },
        BallLeg {
            kind: LegKind::Throw,
            start: pickup_pocket,
            end: cutoff_pocket,
            lift_m: 3.8,
            start_time: t_release,
            duration: throw_dur,
        },
    ];

    // Fielder glove moves smoothly into the pickup pocket from slightly deeper/offset.
    let out_dir = geometry::bearing_dir(pickup_bearing);
    let side_dir = Vec3::new(-out_dir.z, 0.0, out_dir.x);
    let lateral = if bearing_deg < 0.0 { -6.5 } else { 6.5 };
    let fielder_start = pickup_pocket + out_dir * 7.0 + side_dir * lateral;
    let cutoff_start = cutoff_pocket + Vec3::new(0.0, 0.0, -3.5);

    let gloves = vec![
        GloveAppearance {
            approach_from: fielder_start,
            pocket_pos: pickup_pocket,
            face_target: Vec3::ZERO,
            appear_time: (t_pickup - 0.58).max(CONTACT_SECS + 0.15),
            catch_time: t_pickup,
            hide_time: t_release + 0.24,
            pocket_occlude_until: Some(t_release),
        },
        GloveAppearance {
            approach_from: cutoff_start,
            pocket_pos: cutoff_pocket,
            face_target: pickup_pocket,
            appear_time: (t_cutoff - 0.28).max(t_release),
            catch_time: t_cutoff,
            hide_time: end_time,
            pocket_occlude_until: Some(end_time),
        },
    ];

    Some(HitRoute {
        family: "Clean outfield liner",
        bearing_deg,
        contact_time: CONTACT_SECS,
        first_bounce_time: Some(t_bounce),
        pickup_time: Some(t_pickup),
        pickup_pocket: Some(pickup_pocket),
        fence_fade: None,
        legs,
        gloves,
        end_time,
    })
}
