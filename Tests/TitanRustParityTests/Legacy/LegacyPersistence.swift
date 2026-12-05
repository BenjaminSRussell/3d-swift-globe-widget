import Foundation
@testable import TitanCore

/// Persists bookmarks as JSON so they survive relaunch.
/// Default location: `~/Library/Application Support/TitanEngine/bookmarks.json`
/// (override with `Configuration.bookmarksPath` / `TITAN_BOOKMARKS`).
struct LegacyBookmarkStore: Sendable {
    let fileURL: URL

    init(fileURL: URL) {
        self.fileURL = fileURL
    }

    static func defaultURL() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSTemporaryDirectory())
        return base.appendingPathComponent("TitanEngine", isDirectory: true).appendingPathComponent("bookmarks.json")
    }

    /// Saved bookmarks, oldest first. A missing file is an empty list.
    func load() throws -> [CameraBookmark] {
        guard FileManager.default.fileExists(atPath: fileURL.path) else { return [] }
        return try LegacyGlobeSession.decoder.decode([CameraBookmark].self, from: Data(contentsOf: fileURL))
    }

    /// Atomically replace the stored bookmarks
    func save(_ bookmarks: [CameraBookmark]) throws {
        try FileManager.default.createDirectory(at: fileURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        try LegacyGlobeSession.encoder.encode(bookmarks).write(to: fileURL, options: .atomic)
    }

    @discardableResult
    func add(_ bookmark: CameraBookmark) throws -> [CameraBookmark] {
        var all = try load()
        all.append(bookmark)
        try save(all)
        return all
    }

    @discardableResult
    func remove(id: UUID) throws -> [CameraBookmark] {
        let all = try load().filter { $0.id != id }
        try save(all)
        return all
    }

    @discardableResult
    func rename(id: UUID, to name: String) throws -> [CameraBookmark] {
        var all = try load()
        if let i = all.firstIndex(where: { $0.id == id }) { all[i].name = name }
        try save(all)
        return all
    }
}

/// Everything needed to restore a layout elsewhere: the GeoJSON-loadable dataset plus bookmarks (#5).
/// Export with `LegacyGlobeSession.export`, import with `LegacyGlobeSession.importSession`.
struct LegacyGlobeSession: Codable, Hashable, Sendable {
    static let currentVersion = 1

    var version: Int
    var dataset: GlobeDataset
    var bookmarks: [CameraBookmark]

    init(dataset: GlobeDataset, bookmarks: [CameraBookmark], version: Int = LegacyGlobeSession.currentVersion) {
        self.version = version
        self.dataset = dataset
        self.bookmarks = bookmarks
    }

    static var encoder: JSONEncoder {
        let e = JSONEncoder()
        e.outputFormatting = [.prettyPrinted, .sortedKeys]
        e.dateEncodingStrategy = .iso8601
        return e
    }

    static var decoder: JSONDecoder {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .iso8601
        return d
    }

    func export() throws -> Data { try Self.encoder.encode(self) }

    static func importSession(_ data: Data) throws -> LegacyGlobeSession {
        let session = try decoder.decode(LegacyGlobeSession.self, from: data)
        guard session.version <= currentVersion else {
            throw GlobeDataError.unsupportedFormat("session version \(session.version)")
        }
        try LegacyGlobeDataLoader.validate(session.dataset)
        return session
    }
}


