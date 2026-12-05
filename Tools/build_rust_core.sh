#!/usr/bin/env bash
# Builds the Rust core and generates the UniFFI Swift bindings (git-ignored outputs):
# .build-rust/lib/libtitan_core.a, Sources/TitanRustCore/titan_core.swift,
# Sources/titan_coreFFI/include/titan_coreFFI.h. Run before `swift build` / `xcodebuild`.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -p titan_core --release
case "$(uname)" in Darwin) DYLIB=libtitan_core.dylib ;; *) DYLIB=libtitan_core.so ;; esac
mkdir -p .build-rust/lib .build-rust/gen
cp target/release/libtitan_core.a .build-rust/lib/
cargo run -q -p uniffi-bindgen -- generate --library "target/release/$DYLIB" --language swift --out-dir .build-rust/gen
cp .build-rust/gen/titan_core.swift Sources/TitanRustCore/
cp .build-rust/gen/titan_coreFFI.h Sources/titan_coreFFI/include/
echo "Rust core ready."
