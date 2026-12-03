//! Harbor Arcade measured park geometry, fence ray-segment intersection,
//! and feet-to-Bevy coordinate conversions.
use bevy::prelude::Vec3;

pub(in crate::tabletop) const FEET_TO_METERS: f32 = 0.3048;
/// Radius of the authored baseball sphere in Harbor Arcade feet.
pub(in crate::tabletop) const BALL_RADIUS_FT: f32 =
    crate::tabletop::equipment::BALL_RADIUS_M / FEET_TO_METERS;
/// Outfield wall cap height in feet.
pub(in crate::tabletop) const WALL_CAP_FT: f32 = 10.6;
/// Fair foul pole height in feet.
pub(in crate::tabletop) const POLE_HEIGHT_FT: f32 = 49.0;
/// Distance from home plate to the pitching rubber along center field (`0 deg`), in feet.
pub(in crate::tabletop) const MOUND_DIST_FT: f32 = 60.5;
/// Measured fair-fence stations `(bearing_deg, distance_ft)` from LF (`-45 deg`)
/// through center (`0 deg`) and the `+14 deg` 412 ft pocket to RF (`+45 deg`).
pub(in crate::tabletop) const FENCE_STATIONS: [(f32, f32); 9] = [
    (-45.0, 333.0),
    (-33.0, 355.0),
    (-19.0, 379.0),
    (-7.0, 393.0),
    (4.0, 396.0),
    (14.0, 412.0),
    (20.0, 385.0),
    (32.0, 353.0),
    (45.0, 318.0),
];

/// Exact distance in feet from home plate to Harbor Arcade's straight-segmented
/// outfield wall along `bearing_deg` (`-45..=+45`, clamped to the fair fan).
pub(in crate::tabletop) fn wall_distance_ft(bearing_deg: f32) -> f32 {
    let a = bearing_deg.clamp(-45.0, 45.0);
    for pair in FENCE_STATIONS.windows(2) {
        let (l, r) = pair[0];
        let (h, s) = pair[1];
        if a <= h {
            let num = r * s * (h - l).to_radians().sin();
            let den = s * (h - a).to_radians().sin() + r * (a - l).to_radians().sin();
            return num / den;
        }
    }
    FENCE_STATIONS[FENCE_STATIONS.len() - 1].1
}

/// Convert Harbor Arcade polar field coordinates (`bearing_deg` from center toward
/// right field, `dist_ft` from home, `z_ft` height above turf) to Bevy world meters
/// (`+X` right / 1B side, `+Y` up, `-Z` center field).
pub(in crate::tabletop) fn field_point(bearing_deg: f32, dist_ft: f32, z_ft: f32) -> Vec3 {
    let rad = bearing_deg.to_radians();
    Vec3::new(
        rad.sin() * dist_ft * FEET_TO_METERS,
        z_ft * FEET_TO_METERS,
        -rad.cos() * dist_ft * FEET_TO_METERS,
    )
}

/// Horizontal unit vector in Bevy world space pointing along `bearing_deg`.
pub(in crate::tabletop) fn bearing_dir(bearing_deg: f32) -> Vec3 {
    let rad = bearing_deg.to_radians();
    Vec3::new(rad.sin(), 0.0, -rad.cos())
}

/// Clamp `raw` inside Harbor Arcade's fair ground (`[-44, +44]` deg) and strictly in
/// front of the directional outfield wall by `wall_margin_ft`, at elevation `y_m`.
pub(in crate::tabletop) fn clamp_fair_point(
    raw: Vec3,
    min_ft: f32,
    wall_margin_ft: f32,
    y_m: f32,
) -> Vec3 {
    let bearing = raw.x.atan2(-raw.z).to_degrees().clamp(-44.0, 44.0);
    let max_ft = (wall_distance_ft(bearing) - wall_margin_ft).max(min_ft);
    let dist_ft = (raw.x.hypot(raw.z) / FEET_TO_METERS).clamp(min_ft, max_ft);
    let mut pt = field_point(bearing, dist_ft, 0.0);
    pt.y = y_m;
    pt
}

/// Clamp `drifted_deg` inside the straight fence section that contains `bearing_deg`.
pub(in crate::tabletop) fn clamp_to_fence_section(bearing_deg: f32, drifted_deg: f32) -> f32 {
    let a = bearing_deg.clamp(-45.0, 45.0);
    for pair in FENCE_STATIONS.windows(2) {
        let (lo, _) = pair[0];
        let (hi, _) = pair[1];
        if a <= hi {
            return drifted_deg.clamp(lo, hi);
        }
    }
    drifted_deg.clamp(-45.0, 45.0)
}

/// Hermite smoothstep interpolation over `[edge0, edge1]`.
pub(in crate::tabletop) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_distance_matches_all_nine_measured_stations_and_interpolated_rays() {
        for (bearing, expected_ft) in FENCE_STATIONS {
            let actual = wall_distance_ft(bearing);
            assert!(
                (actual - expected_ft).abs() < 1e-3,
                "Station {bearing} deg expected {expected_ft} ft, got {actual}"
            );
        }
        // Straight segment between (-7, 393) and (+4, 396) at 0 deg center field:
        let expected_cf = 393.0_f32 * 396.0 * 11.0_f32.to_radians().sin()
            / (396.0 * 4.0_f32.to_radians().sin() + 393.0 * 7.0_f32.to_radians().sin());
        assert!((wall_distance_ft(0.0) - expected_cf).abs() < 1e-3);

        // +39 deg reference HR fence from design-HANDOFF.md:319 ("Bearing +39 deg, fence at 331.1 ft")
        assert!(
            (wall_distance_ft(39.0) - 331.1).abs() < 0.25,
            "Reference +39 deg fence distance expected ~331.1 ft, got {}",
            wall_distance_ft(39.0)
        );
    }

    #[test]
    fn field_point_maps_harbor_polar_feet_to_bevy_meters() {
        assert!(field_point(0.0, 0.0, 0.0).length() < 1e-5);
        let first = field_point(45.0, 90.0, 0.0);
        let corner = 90.0 * FEET_TO_METERS * std::f32::consts::FRAC_1_SQRT_2;
        assert!((first.x - corner).abs() < 1e-4);
        assert!(first.y.abs() < 1e-4);
        assert!((first.z + corner).abs() < 1e-4);
        let third = field_point(-45.0, 90.0, 0.0);
        assert!((third.x + corner).abs() < 1e-4);
        assert!((third.z + corner).abs() < 1e-4);
        let pocket_cap = field_point(14.0, 412.0, WALL_CAP_FT);
        assert!((pocket_cap.y - WALL_CAP_FT * FEET_TO_METERS).abs() < 1e-4);
    }
}
