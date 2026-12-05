import Foundation
import TitanRustCore

/// A latitude/longitude pair in degrees. Platform-neutral (no CoreLocation) so it is unit-testable anywhere.
public struct GeoCoordinate: Codable, Hashable, Sendable {
    public var latitude: Double
    public var longitude: Double

    public init(latitude: Double, longitude: Double) {
        self.latitude = latitude
        self.longitude = longitude
    }

    /// Valid WGS84 range
    public var isValid: Bool { coordIsValid(c: core) }

    var core: Coord { Coord(latitude: latitude, longitude: longitude) }
    init(core c: Coord) { self.init(latitude: c.latitude, longitude: c.longitude) }
}

/// Cartesian point on (or above) a sphere centred at the origin. +Z is the north pole,
/// +X points at (0°, 0°), +Y at (0°, 90°E).
public struct Cartesian3: Hashable, Sendable {
    public var x: Double
    public var y: Double
    public var z: Double

    public init(x: Double, y: Double, z: Double) {
        self.x = x
        self.y = y
        self.z = z
    }

    public var length: Double { (x * x + y * y + z * z).squareRoot() }
}

/// Spherical geometry used by the globe: projection, distances and arc sampling.
/// The maths runs in the Rust core (`rust/titan-core`).
public enum GeoMath {
    /// Mean Earth radius in metres (IUGG)
    public static let earthRadiusMeters: Double = TitanRustCore.earthRadiusMeters()


    /// Latitude/longitude (degrees) to Cartesian on a sphere of `radius` (default unit sphere).
    public static func cartesian(_ c: GeoCoordinate, radius: Double = 1) -> Cartesian3 {
        let p = geoCartesian(c: c.core, radius: radius)
        return Cartesian3(x: p.x, y: p.y, z: p.z)
    }

    /// Inverse of `cartesian` (radius is ignored).
    public static func coordinate(_ p: Cartesian3) -> GeoCoordinate {
        GeoCoordinate(core: geoCoordinate(p: Xyz(x: p.x, y: p.y, z: p.z)))
    }

    /// Central angle between two coordinates in radians (haversine).
    public static func centralAngle(_ a: GeoCoordinate, _ b: GeoCoordinate) -> Double {
        geoCentralAngle(a: a.core, b: b.core)
    }

    /// Great-circle distance in metres.
    public static func distanceMeters(_ a: GeoCoordinate, _ b: GeoCoordinate) -> Double {
        geoDistanceMeters(a: a.core, b: b.core)
    }

    /// Point at `fraction` (0...1) along the great circle from `a` to `b`.
    public static func interpolate(_ a: GeoCoordinate, _ b: GeoCoordinate, fraction: Double) -> GeoCoordinate {
        GeoCoordinate(core: geoInterpolate(a: a.core, b: b.core, fraction: fraction))
    }

    /// `count` evenly spaced points (including both endpoints) along the great-circle arc.
    public static func sampleArc(from a: GeoCoordinate, to b: GeoCoordinate, count: Int) -> [GeoCoordinate] {
        geoSampleArc(from: a.core, to: b.core, count: Int64(count)).map { GeoCoordinate(core: $0) }
    }

    /// Height (fraction of radius) of a raised arc at `fraction`.
    public static func arcAltitude(fraction: Double, centralAngle: Double, maxLift: Double = 0.25) -> Double {
        geoArcAltitude(fraction: fraction, centralAngle: centralAngle, maxLift: maxLift)
    }
}
