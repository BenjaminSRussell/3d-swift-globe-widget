import Foundation
import TitanRustCore

/// A saved camera framing (#5). `distanceMeters` is the eye distance from the centre point.
public struct CameraBookmark: Codable, Hashable, Sendable, Identifiable {
    public var id: UUID
    public var name: String
    public var center: GeoCoordinate
    public var distanceMeters: Double
    public var pitch: Double
    public var heading: Double
    public var createdAt: Date

    public init(
        id: UUID = UUID(),
        name: String,
        center: GeoCoordinate,
        distanceMeters: Double,
        pitch: Double = 0,
        heading: Double = 0,
        createdAt: Date = Date()
    ) {
        self.id = id
        self.name = name
        self.center = center
        self.distanceMeters = distanceMeters
        self.pitch = pitch
        self.heading = heading
        // Whole seconds: the JSON file uses ISO 8601, so this round-trips exactly
        self.createdAt = Date(timeIntervalSince1970: createdAt.timeIntervalSince1970.rounded(.down))
    }
}

/// Persists bookmarks as JSON so they survive relaunch.
/// Default location: `~/Library/Application Support/TitanEngine/bookmarks.json`
/// (override with `Configuration.bookmarksPath` / `TITAN_BOOKMARKS`).
/// Encoding/decoding (format-compatible with the former `Codable` files) runs in the Rust core;
/// this type only does file I/O.
public struct BookmarkStore: Sendable {
    public let fileURL: URL

    public init(fileURL: URL) {
        self.fileURL = fileURL
    }

    public static func defaultURL() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSTemporaryDirectory())
        return base.appendingPathComponent("TitanEngine", isDirectory: true).appendingPathComponent("bookmarks.json")
    }

    /// Saved bookmarks, oldest first. A missing file is an empty list.
    public func load() throws -> [CameraBookmark] {
        guard FileManager.default.fileExists(atPath: fileURL.path) else { return [] }
        let data = try Data(contentsOf: fileURL)
        return try wrapCore { try bookmarksDecode(data: data).map(CameraBookmark.init(core:)) }
    }

    /// Atomically replace the stored bookmarks
    public func save(_ bookmarks: [CameraBookmark]) throws {
        try FileManager.default.createDirectory(at: fileURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        try bookmarksEncode(bookmarks: bookmarks.map(\.core)).write(to: fileURL, options: .atomic)
    }

    @discardableResult
    public func add(_ bookmark: CameraBookmark) throws -> [CameraBookmark] {
        var all = try load()
        all.append(bookmark)
        try save(all)
        return all
    }

    @discardableResult
    public func remove(id: UUID) throws -> [CameraBookmark] {
        let all = bookmarksRemove(bookmarks: try load().map(\.core), id: id.uuidString).map(CameraBookmark.init(core:))
        try save(all)
        return all
    }

    @discardableResult
    public func rename(id: UUID, to name: String) throws -> [CameraBookmark] {
        let all = bookmarksRename(bookmarks: try load().map(\.core), id: id.uuidString, name: name).map(CameraBookmark.init(core:))
        try save(all)
        return all
    }
}

/// Everything needed to restore a layout elsewhere: the GeoJSON-loadable dataset plus bookmarks (#5).
/// Export with `GlobeSession.export`, import with `GlobeSession.importSession` (Rust core).
public struct GlobeSession: Codable, Hashable, Sendable {
    public static let currentVersion = 1

    public var version: Int
    public var dataset: GlobeDataset
    public var bookmarks: [CameraBookmark]

    public init(dataset: GlobeDataset, bookmarks: [CameraBookmark], version: Int = GlobeSession.currentVersion) {
        self.version = version
        self.dataset = dataset
        self.bookmarks = bookmarks
    }

    public func export() throws -> Data {
        sessionExport(session: CoreSession(version: Int64(version), dataset: dataset.core, bookmarks: bookmarks.map(\.core)))
    }

    public static func importSession(_ data: Data) throws -> GlobeSession {
        let s = try wrapCore { try sessionImport(data: data) }
        return GlobeSession(dataset: GlobeDataset(core: s.dataset), bookmarks: s.bookmarks.map(CameraBookmark.init(core:)),
                            version: Int(s.version))
    }
}

extension CameraBookmark {
    init(core b: CoreBookmark) {
        self.init(id: UUID(uuidString: b.id) ?? UUID(), name: b.name,
                  center: GeoCoordinate(latitude: b.latitude, longitude: b.longitude),
                  distanceMeters: b.distanceMeters, pitch: b.pitch, heading: b.heading,
                  createdAt: Date(timeIntervalSince1970: TimeInterval(b.createdAt)))
    }

    var core: CoreBookmark {
        CoreBookmark(id: id.uuidString, name: name, latitude: center.latitude, longitude: center.longitude,
                     distanceMeters: distanceMeters, pitch: pitch, heading: heading,
                     createdAt: Int64(createdAt.timeIntervalSince1970.rounded(.down)))
    }
}

/// Maps the Rust core's error to `GlobeDataError`.
func wrapCore<T>(_ body: () throws -> T) throws -> T {
    do { return try body() } catch let e as CoreGlobeError {
        switch e {
        case .UnsupportedFormat(let s): throw GlobeDataError.unsupportedFormat(s)
        case .InvalidCoordinate(let id): throw GlobeDataError.invalidCoordinate(nodeID: id)
        case .DuplicateNode(let id): throw GlobeDataError.duplicateNode(id)
        case .UnknownEdgeEndpoint(let edge, let missing): throw GlobeDataError.unknownEdgeEndpoint(edge: edge, missing: missing)
        case .Malformed(let s): throw GlobeDataError.malformed(s)
        }
    }
}

/// Auto-fit: a camera framing that shows every coordinate (#3 "camera/auto-fit knobs").
public enum CameraFraming {
    /// Centre = normalized mean of the unit vectors; distance grows with the widest angular spread (Rust core).
    public static func fit(
        _ coordinates: [GeoCoordinate],
        padding: Double = 1.3,
        minDistance: Double = 500_000,
        maxDistance: Double = 30_000_000
    ) -> (center: GeoCoordinate, distanceMeters: Double)? {
        guard let f = fitCamera(coords: coordinates.map(\.core), padding: padding,
                                minDistance: minDistance, maxDistance: maxDistance) else { return nil }
        return (GeoCoordinate(core: f.center), f.distanceMeters)
    }
}
