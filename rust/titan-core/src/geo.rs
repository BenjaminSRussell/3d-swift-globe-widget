//! Port of `GeoMath.swift` and `CameraFraming.fit` (all angles in degrees at the API boundary).

use std::f64::consts::PI;

pub const EARTH_RADIUS_METERS: f64 = 6_371_008.8;

fn rad(d: f64) -> f64 {
    d * PI / 180.0
}
fn deg(r: f64) -> f64 {
    r * 180.0 / PI
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct Coord {
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct Xyz {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct CameraFit {
    pub center: Coord,
    pub distance_meters: f64,
}

#[uniffi::export]
pub fn earth_radius_meters() -> f64 {
    EARTH_RADIUS_METERS
}

#[uniffi::export]
pub fn coord_is_valid(c: Coord) -> bool {
    (-90.0..=90.0).contains(&c.latitude)
        && (-180.0..=180.0).contains(&c.longitude)
        && c.latitude.is_finite()
        && c.longitude.is_finite()
}

#[uniffi::export]
pub fn geo_cartesian(c: Coord, radius: f64) -> Xyz {
    let (lat, lon) = (rad(c.latitude), rad(c.longitude));
    Xyz {
        x: radius * lat.cos() * lon.cos(),
        y: radius * lat.cos() * lon.sin(),
        z: radius * lat.sin(),
    }
}

fn len(p: Xyz) -> f64 {
    (p.x * p.x + p.y * p.y + p.z * p.z).sqrt()
}

#[uniffi::export]
pub fn geo_coordinate(p: Xyz) -> Coord {
    let r = len(p);
    if r <= 0.0 {
        return Coord {
            latitude: 0.0,
            longitude: 0.0,
        };
    }
    let ratio = p.z / r;
    // Swift: max(-1, min(1, x)); NaN resolves to 1.
    let m = if ratio < 1.0 { ratio } else { 1.0 };
    let clamped = if m >= -1.0 { m } else { -1.0 };
    Coord {
        latitude: deg(clamped.asin()),
        longitude: deg(p.y.atan2(p.x)),
    }
}

#[uniffi::export]
pub fn geo_central_angle(a: Coord, b: Coord) -> f64 {
    let d_lat = rad(b.latitude - a.latitude);
    let d_lon = rad(b.longitude - a.longitude);
    let h = (d_lat / 2.0).sin() * (d_lat / 2.0).sin()
        + rad(a.latitude).cos() * rad(b.latitude).cos() * (d_lon / 2.0).sin() * (d_lon / 2.0).sin();
    2.0 * h.sqrt().atan2((1.0 - h).sqrt())
}

#[uniffi::export]
pub fn geo_distance_meters(a: Coord, b: Coord) -> f64 {
    geo_central_angle(a, b) * EARTH_RADIUS_METERS
}

#[uniffi::export]
pub fn geo_interpolate(a: Coord, b: Coord, fraction: f64) -> Coord {
    let t = if fraction < 1.0 { fraction } else { 1.0 };
    let t = if t > 0.0 { t } else { 0.0 };
    let omega = geo_central_angle(a, b);
    if omega < 1e-12 {
        return a;
    }
    let (pa, pb) = (geo_cartesian(a, 1.0), geo_cartesian(b, 1.0));
    let s = omega.sin();
    let wa = ((1.0 - t) * omega).sin() / s;
    let wb = (t * omega).sin() / s;
    geo_coordinate(Xyz {
        x: wa * pa.x + wb * pb.x,
        y: wa * pa.y + wb * pb.y,
        z: wa * pa.z + wb * pb.z,
    })
}

#[uniffi::export]
pub fn geo_sample_arc(from: Coord, to: Coord, count: i64) -> Vec<Coord> {
    if count < 2 {
        return if count == 1 { vec![from] } else { vec![] };
    }
    (0..count)
        .map(|i| geo_interpolate(from, to, i as f64 / (count - 1) as f64))
        .collect()
}

#[uniffi::export]
pub fn geo_arc_altitude(fraction: f64, central_angle: f64, max_lift: f64) -> f64 {
    let t = if fraction < 1.0 { fraction } else { 1.0 };
    let t = if t > 0.0 { t } else { 0.0 };
    let ratio = central_angle / PI;
    let lift = max_lift * if ratio < 1.0 { ratio } else { 1.0 };
    lift * (PI * t).sin()
}

/// Camera framing that shows every coordinate; `None` for an empty list.
#[uniffi::export]
pub fn fit_camera(
    coords: Vec<Coord>,
    padding: f64,
    min_distance: f64,
    max_distance: f64,
) -> Option<CameraFit> {
    if coords.is_empty() {
        return None;
    }
    let (mut sx, mut sy, mut sz) = (0.0, 0.0, 0.0);
    for c in &coords {
        let p = geo_cartesian(*c, 1.0);
        sx += p.x;
        sy += p.y;
        sz += p.z;
    }
    let mean = Xyz {
        x: sx,
        y: sy,
        z: sz,
    };
    let center = if len(mean) < 1e-9 {
        coords[0]
    } else {
        geo_coordinate(mean)
    };
    let spread = coords
        .iter()
        .map(|c| geo_central_angle(center, *c))
        .fold(f64::NEG_INFINITY, f64::max);
    let spread = if spread == f64::NEG_INFINITY {
        0.0
    } else {
        spread
    };
    let distance = spread * EARTH_RADIUS_METERS * 2.0 * padding;
    Some(CameraFit {
        center,
        distance_meters: max_distance.min(min_distance.max(distance)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NYC: Coord = Coord {
        latitude: 40.7128,
        longitude: -74.0060,
    };
    const LON: Coord = Coord {
        latitude: 51.5074,
        longitude: -0.1278,
    };

    #[test]
    fn distance_nyc_london() {
        let d = geo_distance_meters(NYC, LON) / 1000.0;
        assert!((d - 5570.0).abs() < 15.0, "{d}");
    }

    #[test]
    fn round_trip_and_arc() {
        let p = geo_cartesian(NYC, 1.0);
        let c = geo_coordinate(p);
        assert!(
            (c.latitude - NYC.latitude).abs() < 1e-9 && (c.longitude - NYC.longitude).abs() < 1e-9
        );
        let arc = geo_sample_arc(NYC, LON, 5);
        assert_eq!(arc.len(), 5);
        assert!((arc[0].latitude - NYC.latitude).abs() < 1e-9);
        assert!((arc[4].longitude - LON.longitude).abs() < 1e-9);
        assert_eq!(geo_sample_arc(NYC, LON, 1), vec![NYC]);
        assert!(geo_sample_arc(NYC, LON, 0).is_empty());
        assert!((geo_arc_altitude(0.5, PI, 0.25) - 0.25).abs() < 1e-12);
    }

    #[test]
    fn fit() {
        assert!(fit_camera(vec![], 1.3, 5e5, 3e7).is_none());
        let f = fit_camera(vec![NYC, LON], 1.3, 500_000.0, 30_000_000.0).unwrap();
        assert!(f.distance_meters > 500_000.0 && f.distance_meters < 30_000_000.0);
        let one = fit_camera(vec![NYC], 1.3, 500_000.0, 30_000_000.0).unwrap();
        assert_eq!(one.distance_meters, 500_000.0);
    }
}
