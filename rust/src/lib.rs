//! `titan_core`: Rust port of the platform-neutral parts of TitanCore
//! (spherical geometry and globe dataset loading).

pub mod dataset;
pub mod geo;

pub use dataset::{Arc, GlobeDataError, GlobeDataLoader, GlobeDataset, GlobeEdge, GlobeNode};
pub use geo::{Cartesian3, GeoCoordinate};
