import Foundation
import TitanRustCore

/// A point on the globe (server hub, PoP, data centre)
public struct GlobeNode: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var coordinate: GeoCoordinate
    /// Number of "server lights" to scatter around the node (visual weight)
    public var intensity: Int
    /// Free-form properties carried through from GeoJSON for the detail panel
    public var properties: [String: String]

    public init(id: String, name: String, coordinate: GeoCoordinate, intensity: Int = 10, properties: [String: String] = [:]) {
        self.id = id
        self.name = name
        self.coordinate = coordinate
        self.intensity = intensity
        self.properties = properties
    }
}

/// A connection (arc) between two nodes
public struct GlobeEdge: Codable, Hashable, Sendable, Identifiable {
    public var from: String
    public var to: String
    public var weight: Double

    public var id: String { "\(from)->\(to)" }

    public init(from: String, to: String, weight: Double = 1) {
        self.from = from
        self.to = to
        self.weight = weight
    }
}

/// Nodes + edges to draw on the globe
public struct GlobeDataset: Codable, Hashable, Sendable {
    public var nodes: [GlobeNode]
    public var edges: [GlobeEdge]

    public init(nodes: [GlobeNode], edges: [GlobeEdge]) {
        self.nodes = nodes
        self.edges = edges
    }

    public static let empty = GlobeDataset(nodes: [], edges: [])

    public func node(id: String) -> GlobeNode? { nodes.first { $0.id == id } }

    /// Edge endpoints resolved to coordinates (edges validated at load time, so all resolve)
    public var arcs: [(from: GlobeNode, to: GlobeNode, edge: GlobeEdge)] {
        let byID = Dictionary(nodes.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        return edges.compactMap { e in
            guard let a = byID[e.from], let b = byID[e.to] else { return nil }
            return (a, b, e)
        }
    }
}

public enum GlobeDataError: Error, Equatable, CustomStringConvertible {
    case unsupportedFormat(String)
    case invalidCoordinate(nodeID: String)
    case duplicateNode(String)
    case unknownEdgeEndpoint(edge: String, missing: String)
    case malformed(String)

    public var description: String {
        switch self {
        case .unsupportedFormat(let s): return "Unsupported data format: \(s)"
        case .invalidCoordinate(let id): return "Node \(id) has an invalid coordinate"
        case .duplicateNode(let id): return "Duplicate node id \(id)"
        case .unknownEdgeEndpoint(let edge, let missing): return "Edge \(edge) references unknown node \(missing)"
        case .malformed(let s): return "Malformed data: \(s)"
        }
    }
}

/// Loads globe data from either
/// - **GeoJSON** `FeatureCollection`: `Point` features are nodes (`properties.id`, `name`,
///   `intensity`); `LineString` features are edges (`properties.from`/`to`, or endpoints matched to
///   node coordinates), or
/// - the **native** format `{"nodes": [...], "edges": [...]}` (`GlobeDataset` Codable).
/// Parsing, validation and GeoJSON export run in the Rust core.
public enum GlobeDataLoader {
    public static func load(contentsOf url: URL) throws -> GlobeDataset {
        try load(data: Data(contentsOf: url))
    }

    public static func load(data: Data) throws -> GlobeDataset {
        try mapCore { GlobeDataset(core: try loadGlobeData(data: data)) }
    }

    public static func validate(_ dataset: GlobeDataset) throws {
        try mapCore { try validateDataset(dataset: dataset.core) }
    }

    /// Serialise as GeoJSON (round-trips through `load(data:)`)
    public static func geoJSON(_ dataset: GlobeDataset) throws -> Data {
        datasetToGeojson(dataset: dataset.core)
    }

    private static func mapCore<T>(_ body: () throws -> T) throws -> T {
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
}

extension GlobeDataset {
    init(core d: CoreDataset) {
        self.init(
            nodes: d.nodes.map {
                GlobeNode(id: $0.id, name: $0.name, coordinate: GeoCoordinate(latitude: $0.latitude, longitude: $0.longitude),
                          intensity: Int($0.intensity), properties: $0.properties)
            },
            edges: d.edges.map { GlobeEdge(from: $0.from, to: $0.to, weight: $0.weight) })
    }

    var core: CoreDataset {
        CoreDataset(
            nodes: nodes.map {
                CoreNode(id: $0.id, name: $0.name, latitude: $0.coordinate.latitude, longitude: $0.coordinate.longitude,
                         intensity: Int64($0.intensity), properties: $0.properties)
            },
            edges: edges.map { CoreEdge(from: $0.from, to: $0.to, weight: $0.weight) })
    }
}
