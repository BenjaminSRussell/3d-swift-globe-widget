import Foundation
@testable import TitanCore

/// Original `Configuration.fromEnvironment` body.
enum LegacyConfigEnv {
    static func fromEnvironment(_ env: [String: String]) -> Configuration {
        var c = Configuration()
        if let p = env["TITAN_DATA"], !p.isEmpty { c.dataPath = p }
        if let p = env["TITAN_BOOKMARKS"], !p.isEmpty { c.bookmarksPath = p }
        if let v = env["TITAN_AUTOFIT"] { c.autoFit.enabled = !["0", "false", "no", "off"].contains(v.lowercased()) }
        if let v = env["TITAN_ARC_SECONDS"], let s = Double(v), s > 0 { c.arcs.animationSeconds = s }
        return c
    }
}
