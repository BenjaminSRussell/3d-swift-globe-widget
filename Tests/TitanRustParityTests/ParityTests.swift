import XCTest
import Foundation
@testable import TitanCore

/// Original Swift logic (Legacy/) vs the Rust core reached through the shipping wrappers.
final class ParityTests: XCTestCase {
    static let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()

    struct SplitMix: RandomNumberGenerator {
        var s: UInt64
        mutating func next() -> UInt64 {
            s &+= 0x9E37_79B9_7F4A_7C15
            var z = s
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            return z ^ (z >> 31)
        }
    }

    func randomCoord(_ rng: inout SplitMix) -> GeoCoordinate {
        GeoCoordinate(latitude: Double.random(in: -90...90, using: &rng), longitude: Double.random(in: -180...180, using: &rng))
    }

    // MARK: geometry

    func testGeoMathParity() {
        var rng = SplitMix(s: 1)
        var coords = (0..<300).map { _ in randomCoord(&rng) }
        coords += [GeoCoordinate(latitude: 90, longitude: 0), GeoCoordinate(latitude: -90, longitude: 10),
                   GeoCoordinate(latitude: 0, longitude: 180), GeoCoordinate(latitude: 0, longitude: 0)]
        for i in 0..<(coords.count - 1) {
            let a = coords[i], b = coords[i + 1]
            let pc = LegacyGeoMath.cartesian(a, radius: 2.5), nc = GeoMath.cartesian(a, radius: 2.5)
            XCTAssertEqual(pc.x, nc.x, accuracy: 1e-9); XCTAssertEqual(pc.y, nc.y, accuracy: 1e-9); XCTAssertEqual(pc.z, nc.z, accuracy: 1e-9)
            let lc = LegacyGeoMath.coordinate(pc), rc = GeoMath.coordinate(nc)
            XCTAssertEqual(lc.latitude, rc.latitude, accuracy: 1e-9)
            if abs(lc.latitude) < 89.999 { XCTAssertEqual(lc.longitude, rc.longitude, accuracy: 1e-9) }
            XCTAssertEqual(LegacyGeoMath.centralAngle(a, b), GeoMath.centralAngle(a, b), accuracy: 1e-12)
            XCTAssertEqual(LegacyGeoMath.distanceMeters(a, b), GeoMath.distanceMeters(a, b), accuracy: 1e-5)
            for f in [-0.5, 0, 0.25, 0.5, 1, 1.5] {
                let li = LegacyGeoMath.interpolate(a, b, fraction: f), ri = GeoMath.interpolate(a, b, fraction: f)
                XCTAssertEqual(li.latitude, ri.latitude, accuracy: 1e-7, "interp \(a) \(b) \(f)")
                if abs(li.latitude) < 89.99 { XCTAssertEqual(li.longitude, ri.longitude, accuracy: 1e-7) }
                XCTAssertEqual(LegacyGeoMath.arcAltitude(fraction: f, centralAngle: LegacyGeoMath.centralAngle(a, b)),
                               GeoMath.arcAltitude(fraction: f, centralAngle: GeoMath.centralAngle(a, b)), accuracy: 1e-12)
            }
        }
        XCTAssertEqual(GeoMath.earthRadiusMeters, LegacyGeoMath.earthRadiusMeters)
        for n in [-1, 0, 1, 2, 7, 64] {
            let a = coords[0], b = coords[1]
            let l = LegacyGeoMath.sampleArc(from: a, to: b, count: n), r = GeoMath.sampleArc(from: a, to: b, count: n)
            XCTAssertEqual(l.count, r.count, "count \(n)")
            for (p, q) in zip(l, r) { XCTAssertEqual(p.latitude, q.latitude, accuracy: 1e-7); XCTAssertEqual(p.longitude, q.longitude, accuracy: 1e-7) }
        }
        XCTAssertEqual(GeoMath.coordinate(Cartesian3(x: 0, y: 0, z: 0)), LegacyGeoMath.coordinate(Cartesian3(x: 0, y: 0, z: 0)))
        for c in [GeoCoordinate(latitude: 91, longitude: 0), GeoCoordinate(latitude: 0, longitude: -181),
                  GeoCoordinate(latitude: .nan, longitude: 0), GeoCoordinate(latitude: 90, longitude: 180)] {
            XCTAssertEqual(c.isValid, (-90.0...90.0).contains(c.latitude) && (-180.0...180.0).contains(c.longitude)
                           && c.latitude.isFinite && c.longitude.isFinite)
        }
    }

    func testCameraFramingParity() {
        var rng = SplitMix(s: 2)
        var sets: [[GeoCoordinate]] = [[], [GeoCoordinate(latitude: 10, longitude: 20)]]
        sets.append([GeoCoordinate(latitude: 0, longitude: 0), GeoCoordinate(latitude: 0, longitude: 180)])   // cancels out
        for n in [2, 3, 9, 40] { sets.append((0..<n).map { _ in randomCoord(&rng) }) }
        for set in sets {
            for (pad, lo, hi) in [(1.3, 500_000.0, 30_000_000.0), (2.0, 1_000.0, 5_000_000.0)] {
                let l = LegacyCameraFraming.fit(set, padding: pad, minDistance: lo, maxDistance: hi)
                let r = CameraFraming.fit(set, padding: pad, minDistance: lo, maxDistance: hi)
                XCTAssertEqual(l == nil, r == nil)
                if let l, let r {
                    XCTAssertEqual(l.center.latitude, r.center.latitude, accuracy: 1e-7)
                    XCTAssertEqual(l.center.longitude, r.center.longitude, accuracy: 1e-7)
                    XCTAssertEqual(l.distanceMeters, r.distanceMeters, accuracy: 1e-3)
                }
            }
        }
    }

    // MARK: data loader

    func key(_ e: Error) -> String {
        guard let g = e as? GlobeDataError else { return "other:\(e)" }
        if case .malformed(let s) = g {
            if s.hasPrefix("not JSON") { return "malformed:not JSON" }
            if s.hasPrefix("native dataset") { return "malformed:native" }
            return "malformed:\(s)"
        }
        return "\(g)"
    }

    func assertLoaderParity(_ data: Data, _ label: String, file: StaticString = #filePath, line: UInt = #line) {
        let l = Result { try LegacyGlobeDataLoader.load(data: data) }, r = Result { try GlobeDataLoader.load(data: data) }
        switch (l, r) {
        case (.success(let a), .success(let b)): XCTAssertEqual(a, b, label, file: file, line: line)
        case (.failure(let a), .failure(let b)): XCTAssertEqual(key(a), key(b), label, file: file, line: line)
        default: XCTFail("\(label): legacy=\(l) rust=\(r)", file: file, line: line)
        }
    }

    static func pt(_ extra: String, coords: String = "[1,2]") -> String {
        #"{"type":"Feature","geometry":{"type":"Point","coordinates":\#(coords)},\#(extra)}"#
    }
    static func fc(_ features: [String]) -> String { #"{"type":"FeatureCollection","features":[\#(features.joined(separator: ","))]}"# }

    static let loaderCorpus: [(String, String)] = [
        ("bool props", fc([pt(#""properties":{"id":"a","flag":true,"off":false,"n":7,"f":2.5,"x":1e21,"neg":-0.0,"arr":[1],"nul":null}"#)])),
        ("numeric ids", fc([pt(#""properties":{"id":12}"#), pt(#""properties":{"id":1.5}"#, coords: "[3,4]"), pt(#""id":99,"properties":{}"#, coords: "[5,6]")])),
        ("feature id + default node id", fc([pt(#""id":"fid","properties":{}"#), pt(#""properties":{}"#, coords: "[7,8]")])),
        ("intensity variants", fc([pt(#""properties":{"id":"a","intensity":8.7}"#), pt(#""properties":{"id":"b","intensity":true}"#, coords: "[3,3]"),
                                   pt(#""properties":{"id":"c","intensity":"9"}"#, coords: "[4,4]"), pt(#""properties":{"id":"d","intensity":-5}"#, coords: "[5,5]")])),
        ("name fallback", fc([pt(#""properties":{"id":"a","name":5}"#), pt(#""properties":{"id":"b"}"#, coords: "[3,3]")])),
        ("point bad coords", fc([pt(#""properties":{}"#, coords: "[1]")])),
        ("point string coords", fc([pt(#""properties":{}"#, coords: #"["1","2"]"#)])),
        ("point 3d coords", fc([pt(#""properties":{"id":"a"}"#, coords: "[1,2,300]")])),
        ("no properties", fc([pt("\"x\":1")])),
        ("no geometry", fc([#"{"type":"Feature","properties":{}}"#])),
        ("geometry type missing", fc([#"{"type":"Feature","geometry":{"coordinates":[1,2]},"properties":{}}"#])),
        ("polygon ignored", fc([pt(#""properties":{"id":"a"}"#), #"{"type":"Feature","geometry":{"type":"Polygon","coordinates":[]},"properties":{}}"#])),
        ("line explicit from/to", fc([pt(#""properties":{"id":"a"}"#), pt(#""properties":{"id":"b"}"#, coords: "[3,3]"),
            #"{"type":"Feature","geometry":{"type":"LineString","coordinates":[[1,2],[3,3]]},"properties":{"from":"a","to":"b","weight":2.5}}"#])),
        ("line by endpoints", fc([pt(#""properties":{"id":"a"}"#), pt(#""properties":{"id":"b"}"#, coords: "[30,30]"),
            #"{"type":"Feature","geometry":{"type":"LineString","coordinates":[[1,2],[30,30]]},"properties":{}}"#])),
        ("line endpoint within 1km", fc([pt(#""properties":{"id":"a"}"#, coords: "[10,10]"), pt(#""properties":{"id":"b"}"#, coords: "[20,20]"),
            #"{"type":"Feature","geometry":{"type":"LineString","coordinates":[[10.005,10],[20,20.004]]},"properties":{"weight":true}}"#])),
        ("line endpoint too far", fc([pt(#""properties":{"id":"a"}"#, coords: "[10,10]"), pt(#""properties":{"id":"b"}"#, coords: "[20,20]"),
            #"{"type":"Feature","geometry":{"type":"LineString","coordinates":[[10.5,10],[20,20]]},"properties":{}}"#])),
        ("line no coords array", fc([#"{"type":"Feature","geometry":{"type":"LineString","coordinates":"x"},"properties":{}}"#])),
        ("line numeric from/to", fc([pt(#""properties":{"id":"1"}"#), pt(#""properties":{"id":"2"}"#, coords: "[3,3]"),
            #"{"type":"Feature","geometry":{"type":"LineString","coordinates":[]},"properties":{"from":1,"to":2,"weight":"x"}}"#])),
        ("line unknown endpoint", fc([pt(#""properties":{"id":"a"}"#),
            #"{"type":"Feature","geometry":{"type":"LineString","coordinates":[]},"properties":{"from":"a","to":"zz"}}"#])),
        ("equidistant nearest tie", fc([pt(#""properties":{"id":"a"}"#, coords: "[0,0]"), pt(#""properties":{"id":"b"}"#, coords: "[0,0]"),
            #"{"type":"Feature","geometry":{"type":"LineString","coordinates":[[0,0],[0,0]]},"properties":{}}"#])),
        ("invalid coordinate", fc([pt(#""properties":{"id":"x"}"#, coords: "[200,95]")])),
        ("duplicate", fc([pt(#""properties":{"id":"x"}"#), pt(#""properties":{"id":"x"}"#, coords: "[2,2]")])),
        ("empty collection", fc([])),
        ("no features", #"{"type":"FeatureCollection"}"#),
        ("features wrong type", #"{"type":"FeatureCollection","features":[1]}"#),
        ("wrong type", #"{"type":"Feature"}"#),
        ("type not string with nodes", #"{"type":5,"nodes":[],"edges":[]}"#),
        ("type not string no nodes", #"{"type":5}"#),
        ("native ok", #"{"nodes":[{"id":"a","name":"A","coordinate":{"latitude":1,"longitude":2},"intensity":3,"properties":{"k":"v"}}],"edges":[]}"#),
        ("native with edge", #"{"nodes":[{"id":"a","name":"A","coordinate":{"latitude":1,"longitude":2},"intensity":3,"properties":{}},{"id":"b","name":"B","coordinate":{"latitude":3,"longitude":4},"intensity":1,"properties":{}}],"edges":[{"from":"a","to":"b","weight":2}]}"#),
        ("native null nodes", #"{"nodes":null}"#),
        ("native missing edges", #"{"nodes":[]}"#),
        ("native missing field", #"{"nodes":[{"id":"a","name":"A","intensity":3,"properties":{}}],"edges":[]}"#),
        ("native unknown endpoint", #"{"nodes":[{"id":"a","name":"A","coordinate":{"latitude":1,"longitude":2},"intensity":3,"properties":{}}],"edges":[{"from":"a","to":"q","weight":1}]}"#),
        ("native bad coord", #"{"nodes":[{"id":"a","name":"A","coordinate":{"latitude":100,"longitude":2},"intensity":3,"properties":{}}],"edges":[]}"#),
        ("neither", #"{"foo":1}"#),
        ("array root", "[1]"),
        ("not json", "nope"),
        ("empty input", ""),
    ]

    func testLoaderParityCorpus() {
        for (label, text) in Self.loaderCorpus {
            #if !canImport(Darwin)
            // NSNumber.stringValue formatting differs in swift-corelibs-foundation; the Rust core mirrors
            // Apple's Foundation (verified on macOS CI), so number-to-string cases only run on Darwin.
            if ["bool props", "numeric ids", "line numeric from/to"].contains(label) { continue }
            #endif
            assertLoaderParity(Data(text.utf8), label)
        }
    }

    func testLoaderParityOnRealFiles() throws {
        for rel in ["Tests/TitanCoreTests/Fixtures/sample_network.geojson", "Sources/TitanCore/Resources/default_network.geojson"] {
            assertLoaderParity(try Data(contentsOf: Self.root.appendingPathComponent(rel)), rel)
        }
    }

    func testGeoJSONExportParity() throws {
        for rel in ["Tests/TitanCoreTests/Fixtures/sample_network.geojson", "Sources/TitanCore/Resources/default_network.geojson"] {
            let ds = try LegacyGlobeDataLoader.load(data: Data(contentsOf: Self.root.appendingPathComponent(rel)))
            let l = try JSONSerialization.jsonObject(with: LegacyGlobeDataLoader.geoJSON(ds)) as? NSDictionary
            let r = try JSONSerialization.jsonObject(with: GlobeDataLoader.geoJSON(ds)) as? NSDictionary
            XCTAssertEqual(l, r, rel)
            XCTAssertEqual(try GlobeDataLoader.load(data: GlobeDataLoader.geoJSON(ds)).nodes.count, ds.nodes.count)
        }
    }

    func testValidateParity() {
        let nodes = [GlobeNode(id: "a", name: "A", coordinate: GeoCoordinate(latitude: 0, longitude: 0)),
                     GlobeNode(id: "a", name: "dup", coordinate: GeoCoordinate(latitude: 0, longitude: 0)),
                     GlobeNode(id: "b", name: "bad", coordinate: GeoCoordinate(latitude: 99, longitude: 0))]
        let sets = [GlobeDataset(nodes: [nodes[0]], edges: [GlobeEdge(from: "a", to: "zz")]),
                    GlobeDataset(nodes: [nodes[0], nodes[1]], edges: []), GlobeDataset(nodes: [nodes[2]], edges: []),
                    GlobeDataset(nodes: [nodes[0]], edges: [GlobeEdge(from: "x", to: "a")]), .empty]
        for ds in sets {
            let l = Result<Void, Error> { try LegacyGlobeDataLoader.validate(ds) }
            let r = Result<Void, Error> { try GlobeDataLoader.validate(ds) }
            switch (l, r) {
            case (.success, .success): break
            case (.failure(let a), .failure(let b)): XCTAssertEqual(key(a), key(b))
            default: XCTFail("validate mismatch")
            }
        }
    }

    // MARK: config

    func testConfigEnvParity() {
        let envs: [[String: String]] = [
            [:], ["TITAN_DATA": "/x.json", "TITAN_BOOKMARKS": "/b.json"], ["TITAN_DATA": "", "TITAN_BOOKMARKS": ""],
            ["TITAN_AUTOFIT": "0"], ["TITAN_AUTOFIT": "OFF"], ["TITAN_AUTOFIT": "yes"], ["TITAN_AUTOFIT": ""], ["TITAN_AUTOFIT": "False"],
            ["TITAN_ARC_SECONDS": "2.5"], ["TITAN_ARC_SECONDS": "0"], ["TITAN_ARC_SECONDS": "-1"], ["TITAN_ARC_SECONDS": "abc"],
            ["TITAN_ARC_SECONDS": "1e2"], ["TITAN_ARC_SECONDS": " 3"], ["TITAN_ARC_SECONDS": "inf"],
        ]
        for env in envs {
            XCTAssertEqual(LegacyConfigEnv.fromEnvironment(env), Configuration.fromEnvironment(env), "\(env)")
        }
    }

    // MARK: end to end

    func testBundledNetworkEndToEnd() throws {
        let ds = try DependencyContainer.bundledDataset()
        XCTAssertEqual(ds.nodes.count, 9)
        let cam = Configuration.default.initialCamera(for: ds)
        let legacy = try XCTUnwrap(LegacyCameraFraming.fit(ds.nodes.map(\.coordinate)))
        XCTAssertEqual(cam.center.latitude, legacy.center.latitude, accuracy: 1e-7)
        XCTAssertEqual(cam.distanceMeters, legacy.distanceMeters, accuracy: 1e-3)
        for e in ds.arcs {
            let arc = GeoMath.sampleArc(from: e.from.coordinate, to: e.to.coordinate, count: Configuration.default.arcs.sampleCount)
            XCTAssertEqual(arc.count, 64)
            XCTAssertTrue(arc.allSatisfy(\.isValid))
        }
    }
}
