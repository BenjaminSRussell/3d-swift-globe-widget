import Foundation
@testable import TitanCore

/// Auto-fit: a camera framing that shows every coordinate (#3 "camera/auto-fit knobs").
enum LegacyCameraFraming {
    /// Centre = normalized mean of the unit vectors; distance grows with the widest angular spread.
    static func fit(
        _ coordinates: [GeoCoordinate],
        padding: Double = 1.3,
        minDistance: Double = 500_000,
        maxDistance: Double = 30_000_000
    ) -> (center: GeoCoordinate, distanceMeters: Double)? {
        guard !coordinates.isEmpty else { return nil }
        var sx = 0.0, sy = 0.0, sz = 0.0
        for c in coordinates {
            let p = LegacyGeoMath.cartesian(c)
            sx += p.x; sy += p.y; sz += p.z
        }
        let mean = Cartesian3(x: sx, y: sy, z: sz)
        // Points spread around the whole globe cancel out: fall back to the first point.
        let center = mean.length < 1e-9 ? coordinates[0] : LegacyGeoMath.coordinate(mean)
        let spread = coordinates.map { LegacyGeoMath.centralAngle(center, $0) }.max() ?? 0
        let distance = spread * LegacyGeoMath.earthRadiusMeters * 2 * padding
        return (center, min(maxDistance, max(minDistance, distance)))
    }
}

