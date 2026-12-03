//! Single hit routes across all six single families (#86):
//! grounder through a hole, bunt down a line, infield chopper, soft flare,
//! clean outfield liner, and long single cut off in time.
use super::{
    BallLeg, CONTACT_SECS, GloveAppearance, HitRoute, LegKind, POCKET_HOLD_SECS, PresentationRng,
    RouteContext, geometry,
};
use crate::tabletop::equipment::{BALL_RADIUS_M, GLOVE_POCKET_Y_M};
use bevy::prelude::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SingleKind {
    Grounder,
    Bunt,
    Chopper,
    SoftFlare,
    OutfieldLiner,
    LongSingle,
}

#[derive(Clone, Copy)]
struct SingleFamily {
    name: &'static str,
    weight: f32,
    kind: SingleKind,
    land_frac: (f32, f32),
    field_frac: (f32, f32),
}

/// Six single families matching `spray-study.js` weights and depth/pickup fractions.
const FAMILIES: [SingleFamily; 6] = [
    SingleFamily {
        name: "Grounder through a hole",
        weight: 38.0,
        kind: SingleKind::Grounder,
        land_frac: (0.005, 0.19),
        field_frac: (0.28, 0.67),
    },
    SingleFamily {
        name: "Bunt down a line",
        weight: 4.0,
        kind: SingleKind::Bunt,
        land_frac: (0.001, 0.045),
        field_frac: (0.045, 0.20),
    },
    SingleFamily {
        name: "Infield chopper",
        weight: 14.0,
        kind: SingleKind::Chopper,
        land_frac: (0.001, 0.25),
        field_frac: (0.14, 0.32),
    },
    SingleFamily {
        name: "Soft flare",
        weight: 21.0,
        kind: SingleKind::SoftFlare,
        land_frac: (0.23, 0.61),
        field_frac: (0.31, 0.70),
    },
    SingleFamily {
        name: "Clean outfield liner",
        weight: 20.0,
        kind: SingleKind::OutfieldLiner,
        land_frac: (0.42, 0.90),
        field_frac: (0.46, 0.98),
    },
    SingleFamily {
        name: "Long single",
        weight: 3.0,
        kind: SingleKind::LongSingle,
        land_frac: (0.66, 0.975),
        field_frac: (0.68, 0.992),
    },
];

/// Shallow-single pickup threshold (feet) below which the return goes to first base.
const SHALLOW_THROW_FT: f32 = 115.0;
/// Minimum advance in feet from first turf contact to glove pickup.
const MIN_ROLL_FT: f32 = 4.5;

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

/// Plan one single across all six single families: mound pitch -> bat contact at
/// `0.600 s` -> family-specific flight & turf bounce(s) strictly before pickup ->
/// brief recessed glove pocket occlusion -> return throw from that exact pocket
/// to first base (`pickup < 115 ft`) or a cutoff glove (`pickup >= 115 ft`).
pub(super) fn plan(_ctx: RouteContext<'_>, rng: &mut PresentationRng) -> Option<HitRoute> {
    let weights = FAMILIES.map(|f| f.weight);
    let family = FAMILIES[rng.weighted_index(&weights)];

    let bearing_deg = match family.kind {
        SingleKind::Bunt => {
            let side = if rng.chance(0.5) { -1.0 } else { 1.0 };
            side * rng.range(35.0, 45.0)
        }
        _ => rng.range(-45.0, 45.0),
    };
    let drift_span = if family.kind == SingleKind::Bunt {
        2.0
    } else {
        5.0
    };
    let pickup_bearing = clamp_to_fence_section(
        bearing_deg,
        bearing_deg + rng.range(-drift_span, drift_span),
    );

    let wall_ft = geometry::wall_distance_ft(bearing_deg);
    let pickup_wall_ft = geometry::wall_distance_ft(pickup_bearing);

    let first_frac = rng.range(family.land_frac.0, family.land_frac.1);
    let first_ft = (wall_ft * first_frac).min(pickup_wall_ft * 0.975);
    let recovery_frac = rng.range(family.field_frac.0, family.field_frac.1);
    let pickup_ft = (pickup_wall_ft * recovery_frac)
        .max(first_ft + MIN_ROLL_FT)
        .min(pickup_wall_ft * 0.992);

    let home_contact = HitRoute::home_contact_pos();
    let mut first_bounce = geometry::field_point(bearing_deg, first_ft, 0.0);
    first_bounce.y = BALL_RADIUS_M;
    let mut pickup_pocket = geometry::field_point(pickup_bearing, pickup_ft, 0.0);
    pickup_pocket.y = GLOVE_POCKET_Y_M;

    let hop_point = |frac: f32| -> Vec3 {
        let mut p = first_bounce.lerp(pickup_pocket, frac);
        p.y = BALL_RADIUS_M;
        p
    };
    let hop1_pt = hop_point(1.0 / 3.0);
    let hop2_pt = hop_point(2.0 / 3.0);

    let shallow = pickup_ft < SHALLOW_THROW_FT;
    let return_pocket = if shallow {
        let mut first_base = geometry::field_point(45.0, 90.0, 0.0);
        first_base.y = GLOVE_POCKET_Y_M;
        first_base
    } else {
        let cutoff_bearing = rng.range(-18.0, 18.0);
        let cutoff_ft = rng.range(100.0, 155.0);
        let mut cutoff = geometry::field_point(cutoff_bearing, cutoff_ft, 0.0);
        // Slightly higher cutoff catch height (4 ft vs 3 ft at 1B) while keeping heel above turf.
        cutoff.y = GLOVE_POCKET_Y_M + 0.30;
        cutoff
    };

    let first_m = first_ft * geometry::FEET_TO_METERS;
    let (flight_lift, flight_dur, hop_lifts, hop_durs) = match family.kind {
        SingleKind::Grounder => (
            rng.range(0.15, 0.65),
            rng.range(0.20, 0.32),
            [
                rng.range(1.2, 1.8),
                rng.range(0.65, 1.05),
                rng.range(0.35, 0.60),
            ],
            [
                rng.range(0.22, 0.28),
                rng.range(0.17, 0.22),
                rng.range(0.13, 0.17),
            ],
        ),
        SingleKind::Bunt => (
            rng.range(0.10, 0.45),
            rng.range(0.16, 0.24),
            [
                rng.range(0.55, 0.90),
                rng.range(0.30, 0.50),
                rng.range(0.18, 0.32),
            ],
            [
                rng.range(0.18, 0.24),
                rng.range(0.15, 0.20),
                rng.range(0.12, 0.16),
            ],
        ),
        SingleKind::Chopper => (
            rng.range(0.10, 0.50),
            rng.range(0.18, 0.30),
            // Signature high first hop delays the pickup so the batter beats the throw to first.
            [
                rng.range(3.8, 6.0),
                rng.range(1.1, 1.8),
                rng.range(0.45, 0.80),
            ],
            [
                rng.range(0.38, 0.46),
                rng.range(0.16, 0.21),
                rng.range(0.11, 0.15),
            ],
        ),
        SingleKind::SoftFlare => (
            (first_m * rng.range(0.16, 0.25)).clamp(6.0, 15.5),
            rng.range(0.56, 0.72),
            [
                rng.range(1.7, 2.5),
                rng.range(0.85, 1.3),
                rng.range(0.40, 0.65),
            ],
            [
                rng.range(0.16, 0.21),
                rng.range(0.12, 0.16),
                rng.range(0.10, 0.13),
            ],
        ),
        SingleKind::OutfieldLiner => (
            (first_m * rng.range(0.06, 0.125)).clamp(3.6, 9.2),
            rng.range(0.50, 0.66),
            [
                rng.range(1.6, 2.3),
                rng.range(0.80, 1.2),
                rng.range(0.40, 0.60),
            ],
            [
                rng.range(0.16, 0.20),
                rng.range(0.12, 0.15),
                rng.range(0.10, 0.13),
            ],
        ),
        SingleKind::LongSingle => (
            (first_m * rng.range(0.08, 0.15)).clamp(6.8, 15.5),
            rng.range(0.66, 0.78),
            [
                rng.range(1.8, 2.5),
                rng.range(0.90, 1.3),
                rng.range(0.45, 0.65),
            ],
            [
                rng.range(0.13, 0.16),
                rng.range(0.10, 0.13),
                rng.range(0.08, 0.11),
            ],
        ),
    };

    let throw_dist_m = pickup_pocket.distance(return_pocket);
    let throw_dur = (throw_dist_m / 95.0).clamp(0.32, 0.58);
    let throw_lift = rng.range(1.2, 3.9);

    let t_bounce = CONTACT_SECS + flight_dur;
    let t_hop1 = t_bounce + hop_durs[0];
    let t_hop2 = t_hop1 + hop_durs[1];
    let t_pickup = t_hop2 + hop_durs[2];
    let t_release = t_pickup + POCKET_HOLD_SECS;
    let t_return = t_release + throw_dur;
    let end_time = t_return + 0.15;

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
            end: hop1_pt,
            lift_m: hop_lifts[0],
            start_time: t_bounce,
            duration: hop_durs[0],
        },
        BallLeg {
            kind: LegKind::Bounce,
            start: hop1_pt,
            end: hop2_pt,
            lift_m: hop_lifts[1],
            start_time: t_hop1,
            duration: hop_durs[1],
        },
        BallLeg {
            kind: LegKind::Bounce,
            start: hop2_pt,
            end: pickup_pocket,
            lift_m: hop_lifts[2],
            start_time: t_hop2,
            duration: hop_durs[2],
        },
        BallLeg {
            kind: LegKind::Throw,
            start: pickup_pocket,
            end: return_pocket,
            lift_m: throw_lift,
            start_time: t_release,
            duration: throw_dur,
        },
    ];

    // Fielder glove approaches from inside the fair field and in front of the wall.
    let out_dir = geometry::bearing_dir(pickup_bearing);
    let side_dir = Vec3::new(-out_dir.z, 0.0, out_dir.x);
    let radial = if pickup_ft > pickup_wall_ft - 28.0 {
        -5.5
    } else if shallow {
        4.0
    } else {
        6.5
    };
    let lateral_mag = if shallow { 4.0 } else { 6.5 };
    // Shift toward center field from the ball's bearing so line plays start inside fair ground.
    let lateral = if pickup_bearing < 0.0 {
        lateral_mag
    } else {
        -lateral_mag
    };
    let raw_start = pickup_pocket + out_dir * radial + side_dir * lateral;
    let start_bearing = raw_start
        .x
        .atan2(-raw_start.z)
        .to_degrees()
        .clamp(-44.0, 44.0);
    let start_max_ft = (geometry::wall_distance_ft(start_bearing) - 6.0).max(8.0);
    let start_ft =
        (raw_start.x.hypot(raw_start.z) / geometry::FEET_TO_METERS).clamp(8.0, start_max_ft);
    let mut fielder_start = geometry::field_point(start_bearing, start_ft, 0.0);
    fielder_start.y = GLOVE_POCKET_Y_M;
    let receiver_start = if shallow {
        return_pocket + Vec3::new(0.0, 0.0, -2.5)
    } else {
        return_pocket + Vec3::new(0.0, 0.0, -3.5)
    };

    let gloves = vec![
        GloveAppearance {
            approach_from: fielder_start,
            pocket_pos: pickup_pocket,
            face_target: Vec3::ZERO,
            appear_time: (t_pickup - 0.55).max(CONTACT_SECS + 0.12),
            catch_time: t_pickup,
            hide_time: t_release + 0.22,
            pocket_occlude_until: Some(t_release),
        },
        GloveAppearance {
            approach_from: receiver_start,
            pocket_pos: return_pocket,
            face_target: pickup_pocket,
            appear_time: (t_return - 0.28).max(t_release),
            catch_time: t_return,
            hide_time: end_time,
            pocket_occlude_until: Some(end_time),
        },
    ];

    Some(HitRoute {
        family: family.name,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabletop::hit_route::{LegKind, plan_route};
    use baseball_highlights_unfolded::{
        Card, Diamond, Hit, HitBox, PlayResolution, ResolutionKind, Runner, RunnerAdvance,
        RunnerSpeed, Seat, Threat,
    };
    use std::collections::BTreeMap;

    const EXPECTED_FAMILIES: [&str; 6] = [
        "Grounder through a hole",
        "Bunt down a line",
        "Infield chopper",
        "Soft flare",
        "Clean outfield liner",
        "Long single",
    ];

    fn make_single(occurrence: u32, seat: Seat, box_num: u8) -> PlayResolution {
        let batter = Runner {
            card: Card {
                identity: "FA-096".parse().unwrap(),
                instance: 1,
            },
            speed: RunnerSpeed::Slow,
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

    fn horiz_ft(p: Vec3) -> f32 {
        p.x.hypot(p.z) / geometry::FEET_TO_METERS
    }

    fn bearing_from_xz(p: Vec3) -> f32 {
        p.x.atan2(-p.z).to_degrees()
    }

    #[test]
    fn broad_sweep_covers_all_six_families_both_lines_nine_sectors_ten_depth_bands_and_invariants()
    {
        let before = [Diamond::default(); 2];
        let after = [Diamond::default(); 2];
        let first_base_xz = geometry::field_point(45.0, 90.0, 0.0);

        let mut family_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut sectors = [0_usize; 9];
        let mut depth_bands = [0_usize; 10];
        let mut bunt_left = 0_usize;
        let mut bunt_right = 0_usize;
        let mut shallow_to_1b = 0_usize;
        let mut deep_to_cutoff = 0_usize;

        for seed_idx in 1_u32..=10_000 {
            let game_number = ((seed_idx - 1) % 7) as u8 + 1;
            let seat = if seed_idx % 2 == 0 {
                Seat::NewYork
            } else {
                Seat::SanFrancisco
            };
            let res = make_single(seed_idx, seat, ((seed_idx - 1) % 3) as u8 + 1);
            let route = plan_route(RouteContext {
                game_number,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .expect("every single plans a route");

            *family_counts.entry(route.family).or_insert(0) += 1;

            // Bearing bounds and sector coverage.
            assert!(
                route.bearing_deg.is_finite() && (-45.0..=45.0).contains(&route.bearing_deg),
                "bearing out of fair fan: {}",
                route.bearing_deg
            );
            let sector = (((route.bearing_deg + 45.0) / 10.0).floor() as usize).min(8);
            sectors[sector] += 1;

            if route.family == "Bunt down a line" {
                assert!(
                    route.bearing_deg.abs() >= 35.0 && route.bearing_deg.abs() <= 45.0,
                    "bunt must hug either foul line ±[35,45], got {}",
                    route.bearing_deg
                );
                if route.bearing_deg < 0.0 {
                    bunt_left += 1;
                } else {
                    bunt_right += 1;
                }
            }

            // First contact and pickup geometry invariants.
            let flight = &route.legs[0];
            assert_eq!(flight.kind, LegKind::Flight);
            let first_pt = flight.end;
            let first_ft = horiz_ft(first_pt);
            let wall_ft = geometry::wall_distance_ft(route.bearing_deg);
            assert!(first_pt.is_finite() && first_pt.y >= 0.0);
            assert!(
                first_ft > 0.0 && first_ft < wall_ft,
                "{}: first contact {first_ft} ft outside (0, {wall_ft})",
                route.family
            );

            let norm_depth = (first_ft / wall_ft).clamp(0.0, 0.9999);
            let depth_band = ((norm_depth * 10.0).floor() as usize).min(9);
            depth_bands[depth_band] += 1;

            let bounce_t = route.first_bounce_time.expect("single has first bounce");
            let pickup_t = route.pickup_time.expect("single has pickup");
            let pickup_pos = route.pickup_pocket.expect("single has pickup pocket");
            assert!(
                bounce_t > route.contact_time && bounce_t < pickup_t,
                "{}: bounce ({bounce_t}) must precede pickup ({pickup_t})",
                route.family
            );
            assert!(pickup_pos.is_finite() && pickup_pos.y >= 0.0);
            let pickup_ft = horiz_ft(pickup_pos);
            let pickup_bearing = bearing_from_xz(pickup_pos);
            assert!(
                (-45.05..=45.05).contains(&pickup_bearing),
                "{}: pickup bearing {pickup_bearing} left fair fan",
                route.family
            );
            let pickup_wall_ft = geometry::wall_distance_ft(pickup_bearing);
            assert!(
                pickup_ft > first_ft && pickup_ft < pickup_wall_ft,
                "{}: pickup {pickup_ft} ft must be in ({first_ft}, {pickup_wall_ft})",
                route.family
            );

            // Every leg has finite coordinates, nonnegative heights, positive duration.
            for leg in &route.legs {
                assert!(leg.start.is_finite() && leg.end.is_finite());
                assert!(leg.start.y >= 0.0 && leg.end.y >= 0.0 && leg.lift_m >= 0.0);
                assert!(leg.duration > 0.0 && leg.start_time.is_finite());
            }
            assert!(
                route.end_time.is_finite() && route.end_time > pickup_t && route.end_time <= 2.75,
                "{}: unexpected end_time {}",
                route.family,
                route.end_time
            );

            // Brief pocket occlusion and return throw from exact pickup pocket.
            assert!(!route.sample_ball(pickup_t + POCKET_HOLD_SECS * 0.5).visible);
            let throw_leg = route
                .legs
                .iter()
                .find(|l| l.kind == LegKind::Throw)
                .expect("single has return throw");
            assert!(
                throw_leg.start.distance(pickup_pos) < 1e-4,
                "{}: return throw must start at exact pickup pocket",
                route.family
            );
            assert!(throw_leg.start_time >= pickup_t + POCKET_HOLD_SECS - 1e-4);

            // Shallow (< 115 ft) throws to 1B; deeper throws to cutoff glove.
            if pickup_ft < 115.0 {
                shallow_to_1b += 1;
                let dx = throw_leg.end.x - first_base_xz.x;
                let dz = throw_leg.end.z - first_base_xz.z;
                assert!(
                    dx.hypot(dz) < 0.25,
                    "shallow single ({pickup_ft} ft) must throw to 1B, landed at {:?}",
                    throw_leg.end
                );
            } else {
                deep_to_cutoff += 1;
                let cut_bearing = bearing_from_xz(throw_leg.end);
                let cut_ft = horiz_ft(throw_leg.end);
                assert!(
                    (-18.05..=18.05).contains(&cut_bearing) && (99.5..=155.5).contains(&cut_ft),
                    "deep single ({pickup_ft} ft) cutoff out of range: bearing={cut_bearing}, dist={cut_ft}"
                );
            }

            // Bat sweeps strictly outward along sampled bearing on both sides of center.
            if seed_idx <= 500 {
                let prev = route.sample_bat(route.contact_time - 0.008);
                let next = route.sample_bat(route.contact_time + 0.008);
                let vel = Vec3::new(
                    next.strike_point.x - prev.strike_point.x,
                    0.0,
                    next.strike_point.z - prev.strike_point.z,
                )
                .normalize();
                let out_dir = geometry::bearing_dir(route.bearing_deg);
                assert!(
                    vel.dot(out_dir) > 0.99 && vel.z < 0.0,
                    "bat sweep mismatch at bearing {}",
                    route.bearing_deg
                );
            }
        }

        for name in EXPECTED_FAMILIES {
            let count = family_counts.get(name).copied().unwrap_or(0);
            assert!(
                count >= 150,
                "family '{name}' underrepresented in 10,000 draws: {count} (all={family_counts:?})"
            );
        }
        assert!(
            bunt_left >= 50 && bunt_right >= 50,
            "bunts must cover both lines: L={bunt_left}, R={bunt_right}"
        );
        for (idx, count) in sectors.iter().enumerate() {
            assert!(
                *count >= 400,
                "bearing sector {idx} underrepresented: {sectors:?}"
            );
        }
        for (band, count) in depth_bands.iter().enumerate() {
            assert!(
                *count >= 25,
                "normalized contact depth band {band} underrepresented: {depth_bands:?}"
            );
        }
        assert!(shallow_to_1b > 500 && deep_to_cutoff > 500);
    }

    #[test]
    fn fixed_seed_family_signatures_and_both_sides_contact_and_fair_fielder_approach() {
        let before = [Diamond::default(); 2];
        let after = [Diamond::default(); 2];
        let first_base_xz = geometry::field_point(45.0, 90.0, 0.0);

        let mut found_families: BTreeMap<&'static str, HitRoute> = BTreeMap::new();
        let mut left_single: Option<HitRoute> = None;
        let mut right_single: Option<HitRoute> = None;

        for occ in 1_u32..=600 {
            let res = make_single(occ, Seat::NewYork, 1);
            let route = plan_route(RouteContext {
                game_number: 2,
                resolution: &res,
                before_diamonds: &before,
                after_diamonds: &after,
            })
            .unwrap();

            // Primary fielder must start inside the fair fan and in front of the wall.
            let fielder_start = route.gloves[0].approach_from;
            let start_bearing = bearing_from_xz(fielder_start);
            let start_ft = horiz_ft(fielder_start);
            assert!(
                (-45.5..=45.5).contains(&start_bearing),
                "{} (bearing {}): fielder started in foul ground at {start_bearing:.1} deg",
                route.family,
                route.bearing_deg
            );
            assert!(
                start_ft < geometry::wall_distance_ft(start_bearing),
                "{}: fielder started behind wall ({start_ft:.1} ft >= {:.1} ft)",
                route.family,
                geometry::wall_distance_ft(start_bearing)
            );

            found_families
                .entry(route.family)
                .or_insert_with(|| route.clone());
            if left_single.is_none() && route.bearing_deg < -15.0 {
                left_single = Some(route.clone());
            }
            if right_single.is_none() && route.bearing_deg > 15.0 {
                right_single = Some(route);
            }
        }

        // Verify each of the 6 families exhibits its defining physical signature.
        for name in EXPECTED_FAMILIES {
            let route = found_families
                .get(name)
                .unwrap_or_else(|| panic!("expected deterministic hit for family '{name}'"));
            let first_ft = horiz_ft(route.legs[0].end);
            let wall_ft = geometry::wall_distance_ft(route.bearing_deg);
            let first_frac = first_ft / wall_ft;
            let pickup_pos = route.pickup_pocket.unwrap();
            let pickup_ft = horiz_ft(pickup_pos);
            let throw_leg = route
                .legs
                .iter()
                .find(|l| l.kind == LegKind::Throw)
                .unwrap();

            match name {
                "Bunt down a line" => {
                    assert!(route.bearing_deg.abs() >= 35.0);
                    assert!(first_frac <= 0.046);
                    assert!(pickup_ft < SHALLOW_THROW_FT);
                    assert!(
                        (throw_leg.end.x - first_base_xz.x)
                            .hypot(throw_leg.end.z - first_base_xz.z)
                            < 0.25
                    );
                }
                "Infield chopper" => {
                    assert!(first_frac <= 0.255);
                    assert!(
                        route.legs[1].lift_m >= 3.8,
                        "Infield chopper must produce a high first bounce, got {} m",
                        route.legs[1].lift_m
                    );
                }
                "Grounder through a hole" => {
                    assert!(first_frac <= 0.195);
                    assert!(route.legs[0].lift_m <= 0.70);
                }
                "Soft flare" => {
                    assert!((0.22..=0.62).contains(&first_frac));
                    assert!(route.legs[0].lift_m >= 6.0);
                }
                "Clean outfield liner" => {
                    assert!((0.41..=0.91).contains(&first_frac));
                    assert!(pickup_ft >= SHALLOW_THROW_FT);
                }
                "Long single" => {
                    assert!(first_frac >= 0.65);
                    assert!(pickup_ft >= SHALLOW_THROW_FT);
                }
                _ => unreachable!(),
            }
        }

        // Verify bat stance & sweep direction on both left and right sides of center.
        let left = left_single.expect("left-side single");
        let right = right_single.expect("right-side single");
        assert!(
            left.sample_bat(left.contact_time).transform.translation.x < 0.0,
            "Left-field single uses 3B batter box (grip X < 0)"
        );
        assert!(
            right.sample_bat(right.contact_time).transform.translation.x > 0.0,
            "Right-field single uses 1B batter box (grip X > 0)"
        );
        for side_route in [&left, &right] {
            let prev = side_route.sample_bat(side_route.contact_time - 0.008);
            let next = side_route.sample_bat(side_route.contact_time + 0.008);
            let vel = Vec3::new(
                next.strike_point.x - prev.strike_point.x,
                0.0,
                next.strike_point.z - prev.strike_point.z,
            )
            .normalize();
            assert!(vel.dot(geometry::bearing_dir(side_route.bearing_deg)) > 0.99);
            assert!(vel.z < 0.0);
        }
    }
}
