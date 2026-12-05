import XCTest
import Foundation
@testable import TitanCore

/// Bookmark/session persistence: the Rust core must write byte-identical files to the old Swift
/// `Codable` code and read every file the old code wrote.
final class PersistenceParityTests: XCTestCase {
    var dir: URL!
    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("titan-persist-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }
    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: dir) }

    static func corpus() -> [[CameraBookmark]] {
        func b(_ name: String, _ lat: Double, _ lon: Double, _ dist: Double, _ pitch: Double, _ heading: Double, _ secs: TimeInterval) -> CameraBookmark {
            CameraBookmark(name: name, center: GeoCoordinate(latitude: lat, longitude: lon), distanceMeters: dist,
                           pitch: pitch, heading: heading, createdAt: Date(timeIntervalSince1970: secs))
        }
        return [
            [],
            [b("plain", 39, -96, 8_000_000, 0, 0, 1_764_900_000)],
            [b("slash/quote\"back\\", 0.1, -0.5, 123_456.789, 45.5, 359.99, 0)],
            [b("unicode 名前 🌍", 51.5074, -0.1278, 1e16, 0.00001, 0.0001, 951_782_400)],      // 2000-02-29
            [b("ctrl\n\t\r", -89.999999, 179.999999, 500_000, 60, 270, 4_102_444_800),           // 2100
             b("", 12.3456789012345, -98.7654321098765, 30_000_000.5, 1e-7, 123456789012345.0, 1_700_000_000.9),
             b("third", 90, 180, 1, -0.0, 5e-324, 86_399)],
        ]
    }

    func testBookmarkFilesAreByteIdentical() throws {
        for (i, list) in Self.corpus().enumerated() {
            let lURL = dir.appendingPathComponent("legacy\(i).json"), nURL = dir.appendingPathComponent("new\(i).json")
            try LegacyBookmarkStore(fileURL: lURL).save(list)
            try BookmarkStore(fileURL: nURL).save(list)
            let l = try Data(contentsOf: lURL), n = try Data(contentsOf: nURL)
            XCTAssertEqual(String(decoding: n, as: UTF8.self), String(decoding: l, as: UTF8.self), "corpus \(i)")
        }
    }

    func testRustReadsFilesWrittenByOldSwift() throws {
        for (i, list) in Self.corpus().enumerated() {
            let url = dir.appendingPathComponent("old\(i).json")
            try LegacyBookmarkStore(fileURL: url).save(list)
            let loaded = try BookmarkStore(fileURL: url).load()
            let legacy = try LegacyBookmarkStore(fileURL: url).load()
            XCTAssertEqual(loaded, legacy, "corpus \(i)")
            XCTAssertEqual(loaded, list, "corpus \(i)")
        }
    }

    func testStoreOperationsMatch() throws {
        let list = Self.corpus()[4]
        let lURL = dir.appendingPathComponent("l.json"), nURL = dir.appendingPathComponent("n.json")
        let l = LegacyBookmarkStore(fileURL: lURL), n = BookmarkStore(fileURL: nURL)
        for b in list { try l.add(b); try n.add(b) }
        try l.rename(id: list[1].id, to: "renamed"); try n.rename(id: list[1].id, to: "renamed")
        try l.remove(id: list[0].id); try n.remove(id: list[0].id)
        try l.rename(id: UUID(), to: "nobody"); try n.rename(id: UUID(), to: "nobody")
        XCTAssertEqual(try Data(contentsOf: nURL), try Data(contentsOf: lURL))
        XCTAssertEqual(try n.load().map(\.name), ["renamed", "third"])
        XCTAssertEqual(try BookmarkStore(fileURL: dir.appendingPathComponent("missing.json")).load(), [])
    }

    func testBadFilesFailOnBothSides() throws {
        for (i, text) in ["", "nope", "{}", #"[{"id":"x"}]"#, #"[{"id":"E621E1F8-C36C-495A-93FC-0C247A3E6E5F","name":"a","center":{"latitude":1,"longitude":2},"distanceMeters":1,"pitch":0,"heading":0,"createdAt":"yesterday"}]"#].enumerated() {
            let url = dir.appendingPathComponent("bad\(i).json")
            try Data(text.utf8).write(to: url)
            XCTAssertThrowsError(try LegacyBookmarkStore(fileURL: url).load(), "legacy \(i)")
            XCTAssertThrowsError(try BookmarkStore(fileURL: url).load(), "rust \(i)")
        }
    }

    func testLowercaseUUIDAndOffsetDatesAreAccepted() throws {
        let text = #"[{"id":"e621e1f8-c36c-495a-93fc-0c247a3e6e5f","name":"a","center":{"latitude":1,"longitude":2},"distanceMeters":1,"pitch":0,"heading":0,"createdAt":"2023-11-14T23:13:20+01:00"}]"#
        let url = dir.appendingPathComponent("lc.json")
        try Data(text.utf8).write(to: url)
        let l = Result { try LegacyBookmarkStore(fileURL: url).load() }
        let n = Result { try BookmarkStore(fileURL: url).load() }
        switch (l, n) {
        case (.success(let a), .success(let b)): XCTAssertEqual(a, b)
        case (.failure, .failure): break   // both reject (fine: parity)
        default: XCTFail("legacy=\(l) rust=\(n)")
        }
    }

    func testSessionsMatch() throws {
        let ds = try DependencyContainer.bundledDataset()
        var node = ds.nodes[0]; node.properties = ["k/ey": "v\"al", "ünï": "x\ny"]
        let special = GlobeDataset(nodes: [node], edges: [])
        for (i, (dataset, bookmarks)) in [(GlobeDataset.empty, [CameraBookmark]()), (ds, Self.corpus()[4]), (special, Self.corpus()[1])].enumerated() {
            let old = LegacyGlobeSession(dataset: dataset, bookmarks: bookmarks)
            let new = GlobeSession(dataset: dataset, bookmarks: bookmarks)
            let lData = try old.export(), nData = try new.export()
            XCTAssertEqual(String(decoding: nData, as: UTF8.self), String(decoding: lData, as: UTF8.self), "export \(i)")
            let back = try GlobeSession.importSession(lData)       // written by old Swift
            XCTAssertEqual(back.dataset, dataset); XCTAssertEqual(back.bookmarks, bookmarks); XCTAssertEqual(back.version, 1)
        }
        let future = LegacyGlobeSession(dataset: ds, bookmarks: [], version: 2)
        let fData = try future.export()
        XCTAssertThrowsError(try LegacyGlobeSession.importSession(fData))
        XCTAssertThrowsError(try GlobeSession.importSession(fData)) { XCTAssertEqual($0 as? GlobeDataError, .unsupportedFormat("session version 2")) }
        let bad = LegacyGlobeSession(dataset: GlobeDataset(nodes: [GlobeNode(id: "a", name: "a", coordinate: GeoCoordinate(latitude: 99, longitude: 0))], edges: []), bookmarks: [])
        XCTAssertThrowsError(try GlobeSession.importSession(bad.export())) { XCTAssertEqual($0 as? GlobeDataError, .invalidCoordinate(nodeID: "a")) }
        XCTAssertThrowsError(try GlobeSession.importSession(Data("{}".utf8)))
    }
}
