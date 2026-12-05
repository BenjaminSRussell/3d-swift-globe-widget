// swift-tools-version: 6.2
// The swift-tools-version declares the minimum version of Swift required to build this package.

import Foundation
import PackageDescription

let rustLibDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    .appendingPathComponent(".build-rust/lib").path

let package = Package(
    name: "TitanEngine",
    platforms: [
        .macOS(.v12)
    ],
    products: [
        .library(
            name: "TitanCore",
            targets: ["TitanCore"]
        )
    ],
    targets: [
        // Rust core (rust/titan-core) via UniFFI: Tools/build_rust_core.sh builds the static lib and bindings.
        .target(
            name: "titan_coreFFI",
            path: "Sources/titan_coreFFI",
            publicHeadersPath: "include"
        ),
        .target(
            name: "TitanRustCore",
            dependencies: ["titan_coreFFI"],
            path: "Sources/TitanRustCore",
            swiftSettings: [.swiftLanguageMode(.v5)],  // generated code
            linkerSettings: [
                .unsafeFlags(["-L", rustLibDir, "-ltitan_core"]),
                .linkedLibrary("dl", .when(platforms: [.linux])),
                .linkedLibrary("pthread", .when(platforms: [.linux])),
                .linkedLibrary("m", .when(platforms: [.linux]))
            ]
        ),
        .target(
            name: "TitanCore",
            dependencies: ["TitanRustCore"],
            path: "Sources/TitanCore",
            resources: [.process("Resources")]
        ),
        .testTarget(
            name: "TitanCoreTests",
            dependencies: ["TitanCore"],
            resources: [.copy("Fixtures")]
        ),
        .testTarget(
            name: "TitanRustParityTests",  // original Swift (Legacy/) vs Rust core
            dependencies: ["TitanCore", "TitanRustCore"],
            path: "Tests/TitanRustParityTests"
        )
    ]
)

// The SwiftUI/MapKit demo app only exists on macOS. TitanCore's data, geometry, config and
// bookmark code (and its tests) also build on Linux; the MapKit views are `#if canImport(MapKit)`.
#if os(macOS)
package.products.append(.executable(name: "TitanApp", targets: ["TitanApp"]))
package.targets.append(.executableTarget(name: "TitanApp", dependencies: ["TitanCore"], path: "Sources/TitanApp"))
#endif
