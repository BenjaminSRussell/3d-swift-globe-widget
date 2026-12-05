//! Rust core for the Titan globe widget: spherical geometry, camera framing, globe dataset
//! loading/validation (GeoJSON + native) and env-config parsing. Exposed to Swift via UniFFI;
//! Swift keeps SwiftUI/MapKit and thin wrappers.

pub mod config;
pub mod data;
pub mod geo;
pub mod persist;

uniffi::setup_scaffolding!();
