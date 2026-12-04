# Rust migration plan

## Current stack

- **Swift package** (`swift-tools-version: 6.2`, macOS 12+) named `TitanEngine`.
- **`TitanCore`** library: platform-neutral geometry (`Geo/GeoMath.swift`), GeoJSON and native dataset
  loading (`Data/GlobeDataset.swift`), configuration, dependency wiring, and camera bookmarks. Its
  logic and tests also build on Linux (`swift:6.2` container in CI).
- **MapKit / SwiftUI layer** (macOS only): `Map/GlobeView.swift`, `UI/TitanWidget.swift`,
  `Visualizers/*`, and the `TitanApp` executable. These are `#if canImport(MapKit)` guarded.
- **Tests**: XCTest in `Tests/TitanCoreTests/`, with GeoJSON fixtures.
- **CI**: `.github/workflows/ci.yml` runs a macOS build and test, and a Linux `swift test`.

## What converts to Rust, and why

| Swift component | Rust target | Why |
|---|---|---|
| `GeoMath` (projection, haversine, slerp arcs, arc altitude) | `rust/src/geo.rs` | Pure numeric code on the hot path of arc animation. Ideal for a zero-dependency crate. |
| `GlobeDataLoader` + `GlobeDataset` (GeoJSON and native JSON, validation, GeoJSON export) | `rust/src/dataset.rs` | Parser and validator with clear error types. `serde` gives typed decoding in place of `JSONSerialization` casts. |

Phase 1 ports both of these. The Rust crate `titan_core` has 14 tests (7 geometry, 7 loader). Its
loader tests read the same Swift fixtures (`Tests/TitanCoreTests/Fixtures/sample_network.geojson`
and `Sources/TitanCore/Resources/default_network.geojson`), so both implementations are checked against
one dataset.

## What stays, and why

- **SwiftUI, MapKit, `GlobeView`, `TitanWidget`, `Visualizers`, the `TitanApp` executable.** These are
  Apple-platform UI bound to `MKMapView`, `NSViewRepresentable` and Core Animation. Rust cannot replace
  them without a bridge that adds more risk than it removes. The `satelliteFlyover` rendering is
  Apple-only.
- **`CameraBookmark` / `GlobeSession` persistence.** It is small, tied to the app's file layout and
  `Codable` JSON, and changes little. Keep it in Swift until Phase 2 needs a shared store.
- **`Configuration` and `DependencyContainer`.** They read environment variables and are wired into the
  Swift app.

## Crate choices

- `serde` and `serde_json`: typed (de)serialization of GeoJSON and the native format.
- `thiserror`: `GlobeDataError`, which mirrors the Swift enum cases.
- No runtime geometry dependency. The math uses `std` f64.

## Phased plan

- **Phase 1 (this branch):** `rust/` crate `titan_core` with `geo` and `dataset` modules and tests
  that mirror `GeoMathTests` and `GlobeDataLoaderTests`. Swift code is unchanged.
- **Phase 2:** Expose the crate to Swift through UniFFI (or a C ABI via `cbindgen`). Swift
  `GeoMath` and `GlobeDataLoader` then call Rust, and the Swift tests run against both. Add a
  `cargo test` job to CI.
- **Phase 3:** Port `CameraBookmark` persistence and session export/import to Rust, with the
  Swift app as a thin client.
- **Phase 4 (optional):** A `titan` CLI (clap) that validates or converts GeoJSON datasets offline,
  and a WASM build of `titan_core` for a web preview of the globe data.

## Build and test

```bash
cd rust
cargo build
cargo test        # 14 tests: 7 geo, 7 loader
cargo fmt --check
cargo clippy --all-targets
```

The Swift package is unchanged. Keep building it with `swift build` and `swift test`.

## Risks

- **Numerical parity.** Rust `f64` and Swift `Double` both use IEEE-754, but `sin`, `cos`, `atan2`
  and `asin` come from different libm implementations. Results can differ in the last ulp. The tests use
  tolerances for this reason.
- **Lenient GeoJSON parsing.** The Swift loader accepts `NSNumber` values in odd places (for example
  numeric `properties.id`). The Rust loader matches that for the cases the tests cover. Check edge cases
  before relying on byte-identical output.
- **Default values.** A native dataset node without `intensity` takes the default of 10 in Rust. The
  Swift `Codable` decoder requires the key. Rust is more lenient here by design.
- **Two implementations to keep in sync** until Phase 2 removes the duplicate Swift logic.
