//! Spherical geometry for the globe: projection, great-circle distance, arc sampling.
//! Port of `Sources/TitanCore/Geo/GeoMath.swift`.

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Mean Earth radius in metres (IUGG).
pub const EARTH_RADIUS_METERS: f64 = 6_371_008.8;

/// A latitude/longitude pair in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GeoCoordinate {
    pub latitude: f64,
    pub longitude: f64,
}

impl GeoCoordinate {
    pub const fn new(latitude: f64, longitude: f64) -> Self {
        Self {
            latitude,
            longitude,
        }
    }

    /// Valid WGS84 range (finite, lat in [-90, 90], lon in [-180, 180]).
    pub fn is_valid(&self) -> bool {
        self.latitude.is_finite()
            && self.longitude.is_finite()
            && (-90.0..=90.0).contains(&self.latitude)
            && (-180.0..=180.0).contains(&self.longitude)
    }
}

/// Cartesian point on (or above) a sphere centred at the origin.
/// +Z is the north pole, +X points at (0 deg, 0 deg), +Y at (0 deg, 90 deg E).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cartesian3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Cartesian3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn length(&self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
}

fn to_radians(degrees: f64) -> f64 {
    degrees * PI / 180.0
}

fn to_degrees(radians: f64) -> f64 {
    radians * 180.0 / PI
}

/// Latitude/longitude (degrees) to Cartesian on a sphere of `radius`.
pub fn cartesian(c: GeoCoordinate, radius: f64) -> Cartesian3 {
    let lat = to_radians(c.latitude);
    let lon = to_radians(c.longitude);
    Cartesian3::new(
        radius * lat.cos() * lon.cos(),
        radius * lat.cos() * lon.sin(),
        radius * lat.sin(),
    )
}

/// Inverse of [`cartesian`] (the radius is implicit).
pub fn coordinate(p: Cartesian3) -> GeoCoordinate {
    let r = p.length();
    if r <= 0.0 {
        return GeoCoordinate::new(0.0, 0.0);
    }
    let lat = (p.z / r).clamp(-1.0, 1.0).asin();
    GeoCoordinate::new(to_degrees(lat), to_degrees(p.y.atan2(p.x)))
}

/// Central angle between two coordinates in radians (haversine).
pub fn central_angle(a: GeoCoordinate, b: GeoCoordinate) -> f64 {
    let d_lat = to_radians(b.latitude - a.latitude);
    let d_lon = to_radians(b.longitude - a.longitude);
    let h = (d_lat / 2.0).sin().powi(2)
        + to_radians(a.latitude).cos() * to_radians(b.latitude).cos() * (d_lon / 2.0).sin().powi(2);
    2.0 * h.sqrt().atan2((1.0 - h).sqrt())
}

/// Great-circle distance in metres.
pub fn distance_meters(a: GeoCoordinate, b: GeoCoordinate) -> f64 {
    central_angle(a, b) * EARTH_RADIUS_METERS
}

/// Point at `fraction` (clamped to 0..=1) along the great circle from `a` to `b`.
pub fn interpolate(a: GeoCoordinate, b: GeoCoordinate, fraction: f64) -> GeoCoordinate {
    let t = fraction.clamp(0.0, 1.0);
    let omega = central_angle(a, b);
    if omega < 1e-12 {
        return a;
    }
    let pa = cartesian(a, 1.0);
    let pb = cartesian(b, 1.0);
    let s = omega.sin();
    let wa = ((1.0 - t) * omega).sin() / s;
    let wb = (t * omega).sin() / s;
    coordinate(Cartesian3::new(
        wa * pa.x + wb * pb.x,
        wa * pa.y + wb * pb.y,
        wa * pa.z + wb * pb.z,
    ))
}

/// `count` evenly spaced points (both endpoints included) along the great-circle arc.
/// `count == 1` yields just `a`; `count == 0` yields nothing.
pub fn sample_arc(a: GeoCoordinate, b: GeoCoordinate, count: usize) -> Vec<GeoCoordinate> {
    match count {
        0 => Vec::new(),
        1 => vec![a],
        n => (0..n)
            .map(|i| interpolate(a, b, i as f64 / (n - 1) as f64))
            .collect(),
    }
}

/// Height (fraction of radius) of a raised arc: a sine bump peaking mid-way, scaled by arc length.
pub fn arc_altitude(fraction: f64, central_angle: f64, max_lift: f64) -> f64 {
    let t = fraction.clamp(0.0, 1.0);
    let lift = max_lift * (central_angle / PI).clamp(0.0, 1.0);
    lift * (PI * t).sin()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    #[test]
    fn cartesian_projection_of_known_points() {
        let origin = cartesian(GeoCoordinate::new(0.0, 0.0), 1.0);
        assert!((origin.x - 1.0).abs() < EPS && origin.y.abs() < EPS && origin.z.abs() < EPS);

        let north = cartesian(GeoCoordinate::new(90.0, 123.0), 2.0);
        assert!((north.z - 2.0).abs() < EPS);
        assert!(north.x.hypot(north.y) < EPS);

        let east = cartesian(GeoCoordinate::new(0.0, 90.0), 1.0);
        assert!((east.y - 1.0).abs() < EPS);
    }

    #[test]
    fn cartesian_round_trip() {
        for c in [
            GeoCoordinate::new(40.7128, -74.006),
            GeoCoordinate::new(-33.8688, 151.2093),
        ] {
            let back = coordinate(cartesian(c, 6_371.0));
            assert!((back.latitude - c.latitude).abs() < 1e-9);
            assert!((back.longitude - c.longitude).abs() < 1e-9);
        }
    }

    #[test]
    fn great_circle_distance_nyc_to_la() {
        let nyc = GeoCoordinate::new(40.7128, -74.0060);
        let la = GeoCoordinate::new(34.0522, -118.2437);
        // Published great-circle distance is about 3,936 km.
        assert!((distance_meters(nyc, la) / 1000.0 - 3936.0).abs() < 15.0);
        assert!(distance_meters(nyc, nyc).abs() < 1e-6);
    }

    #[test]
    fn arc_sampling_stays_on_great_circle_and_is_evenly_spaced() {
        let a = GeoCoordinate::new(51.5072, -0.1276);
        let b = GeoCoordinate::new(35.6762, 139.6503);
        let points = sample_arc(a, b, 33);
        assert_eq!(points.len(), 33);
        assert!((points[0].latitude - a.latitude).abs() < EPS);
        assert!((points[32].longitude - b.longitude).abs() < EPS);

        let total = distance_meters(a, b);
        let step = total / 32.0;
        for w in points.windows(2) {
            assert!(
                (distance_meters(w[0], w[1]) - step).abs() < 1.0,
                "evenly spaced"
            );
        }
        for p in &points {
            assert!((distance_meters(a, *p) + distance_meters(*p, b) - total).abs() < 1.0);
        }
        // London to Tokyo passes well north of both endpoints.
        assert!(points[16].latitude > 60.0);
    }

    #[test]
    fn arc_altitude_peaks_midway_and_scales_with_length() {
        assert!(arc_altitude(0.0, 1.0, 0.25).abs() < EPS);
        assert!(arc_altitude(1.0, 1.0, 0.25).abs() < EPS);
        assert!(arc_altitude(0.5, 2.0, 0.25) > arc_altitude(0.5, 0.2, 0.25));
    }

    #[test]
    fn sample_arc_degenerate_counts() {
        let a = GeoCoordinate::new(1.0, 2.0);
        assert!(sample_arc(a, a, 0).is_empty());
        assert_eq!(sample_arc(a, a, 1), vec![a]);
    }

    #[test]
    fn coordinate_validity() {
        assert!(GeoCoordinate::new(90.0, 180.0).is_valid());
        assert!(!GeoCoordinate::new(95.0, 0.0).is_valid());
        assert!(!GeoCoordinate::new(0.0, 200.0).is_valid());
        assert!(!GeoCoordinate::new(f64::NAN, 0.0).is_valid());
    }
}
