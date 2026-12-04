//! Globe dataset model and loader (GeoJSON FeatureCollection or native `{nodes, edges}` JSON).
//! Port of `Sources/TitanCore/Data/GlobeDataset.swift`.

use crate::geo::{self, GeoCoordinate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use thiserror::Error;

/// Default visual weight when a node does not specify `intensity`.
pub const DEFAULT_INTENSITY: i64 = 10;
/// Endpoints of an unnamed LineString are matched to nodes within this distance.
pub const ENDPOINT_MATCH_METERS: f64 = 1_000.0;

fn default_intensity() -> i64 {
    DEFAULT_INTENSITY
}

fn default_weight() -> f64 {
    1.0
}

/// A point on the globe (server hub, PoP, data centre).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobeNode {
    pub id: String,
    pub name: String,
    pub coordinate: GeoCoordinate,
    /// Number of "server lights" to scatter around the node.
    #[serde(default = "default_intensity")]
    pub intensity: i64,
    /// Free-form properties carried through from GeoJSON for the detail panel.
    #[serde(default)]
    pub properties: BTreeMap<String, String>,
}

/// A connection (arc) between two nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobeEdge {
    pub from: String,
    pub to: String,
    #[serde(default = "default_weight")]
    pub weight: f64,
}

impl GlobeEdge {
    /// Stable identifier, `"from->to"`, used in error messages.
    pub fn id(&self) -> String {
        format!("{}->{}", self.from, self.to)
    }
}

/// Nodes and edges to draw on the globe.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GlobeDataset {
    pub nodes: Vec<GlobeNode>,
    pub edges: Vec<GlobeEdge>,
}

/// An edge with both endpoints resolved to nodes.
#[derive(Debug, Clone, Copy)]
pub struct Arc<'a> {
    pub from: &'a GlobeNode,
    pub to: &'a GlobeNode,
    pub edge: &'a GlobeEdge,
}

impl GlobeDataset {
    pub fn node(&self, id: &str) -> Option<&GlobeNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Edges with resolved endpoints. Edges that reference unknown nodes are skipped; a
    /// dataset that passed [`GlobeDataLoader::validate`] has none.
    pub fn arcs(&self) -> Vec<Arc<'_>> {
        let mut by_id: HashMap<&str, &GlobeNode> = HashMap::new();
        for n in &self.nodes {
            by_id.entry(n.id.as_str()).or_insert(n);
        }
        self.edges
            .iter()
            .filter_map(|e| {
                let from = by_id.get(e.from.as_str())?;
                let to = by_id.get(e.to.as_str())?;
                Some(Arc { from, to, edge: e })
            })
            .collect()
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum GlobeDataError {
    #[error("Unsupported data format: {0}")]
    UnsupportedFormat(String),
    #[error("Node {0} has an invalid coordinate")]
    InvalidCoordinate(String),
    #[error("Duplicate node id {0}")]
    DuplicateNode(String),
    #[error("Edge {edge} references unknown node {missing}")]
    UnknownEdgeEndpoint { edge: String, missing: String },
    #[error("Malformed data: {0}")]
    Malformed(String),
    #[error("Could not read data file: {0}")]
    Io(String),
}

/// Loads globe data from a GeoJSON `FeatureCollection` or the native `{nodes, edges}` format.
pub struct GlobeDataLoader;

impl GlobeDataLoader {
    pub fn load_path(path: impl AsRef<Path>) -> Result<GlobeDataset, GlobeDataError> {
        let bytes = std::fs::read(path.as_ref()).map_err(|e| GlobeDataError::Io(e.to_string()))?;
        Self::load(&bytes)
    }

    pub fn load(data: &[u8]) -> Result<GlobeDataset, GlobeDataError> {
        let value: Value = serde_json::from_slice(data)
            .map_err(|e| GlobeDataError::Malformed(format!("not JSON ({e})")))?;
        let root = value
            .as_object()
            .ok_or_else(|| GlobeDataError::Malformed("top level must be an object".into()))?;

        let dataset = if let Some(ty) = root.get("type").and_then(Value::as_str) {
            if ty != "FeatureCollection" {
                return Err(GlobeDataError::UnsupportedFormat(format!(
                    "GeoJSON type {ty}"
                )));
            }
            parse_geojson(root)?
        } else if root.contains_key("nodes") {
            serde_json::from_value::<GlobeDataset>(value.clone())
                .map_err(|e| GlobeDataError::Malformed(format!("native dataset: {e}")))?
        } else {
            return Err(GlobeDataError::UnsupportedFormat(
                "expected a GeoJSON FeatureCollection or {nodes, edges}".into(),
            ));
        };
        Self::validate(&dataset)?;
        Ok(dataset)
    }

    /// Rejects duplicate node ids, invalid coordinates and edges to unknown nodes.
    pub fn validate(dataset: &GlobeDataset) -> Result<(), GlobeDataError> {
        let mut seen: HashSet<&str> = HashSet::new();
        for node in &dataset.nodes {
            if !seen.insert(node.id.as_str()) {
                return Err(GlobeDataError::DuplicateNode(node.id.clone()));
            }
            if !node.coordinate.is_valid() {
                return Err(GlobeDataError::InvalidCoordinate(node.id.clone()));
            }
        }
        for edge in &dataset.edges {
            for end in [&edge.from, &edge.to] {
                if !seen.contains(end.as_str()) {
                    return Err(GlobeDataError::UnknownEdgeEndpoint {
                        edge: edge.id(),
                        missing: end.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Serialises as GeoJSON (round-trips through [`GlobeDataLoader::load`]).
    pub fn to_geojson(dataset: &GlobeDataset) -> Result<String, GlobeDataError> {
        let mut features: Vec<Value> = dataset
            .nodes
            .iter()
            .map(|n| {
                let mut props = Map::new();
                for (k, v) in &n.properties {
                    props.insert(k.clone(), Value::String(v.clone()));
                }
                props.insert("id".into(), json!(n.id));
                props.insert("name".into(), json!(n.name));
                props.insert("intensity".into(), json!(n.intensity));
                json!({
                    "type": "Feature",
                    "geometry": {
                        "type": "Point",
                        "coordinates": [n.coordinate.longitude, n.coordinate.latitude]
                    },
                    "properties": props
                })
            })
            .collect();

        let by_id: HashMap<&str, &GlobeNode> =
            dataset.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        for e in &dataset.edges {
            let (Some(a), Some(b)) = (by_id.get(e.from.as_str()), by_id.get(e.to.as_str())) else {
                continue;
            };
            features.push(json!({
                "type": "Feature",
                "geometry": {
                    "type": "LineString",
                    "coordinates": [
                        [a.coordinate.longitude, a.coordinate.latitude],
                        [b.coordinate.longitude, b.coordinate.latitude]
                    ]
                },
                "properties": { "from": e.from, "to": e.to, "weight": e.weight }
            }));
        }
        let collection = json!({ "type": "FeatureCollection", "features": features });
        serde_json::to_string_pretty(&collection)
            .map_err(|e| GlobeDataError::Malformed(e.to_string()))
    }
}

// GeoJSON values are loosely typed, so these helpers mirror the Swift loader's lenient reads.

fn position(v: Option<&Value>) -> Option<GeoCoordinate> {
    let arr = v?.as_array()?;
    if arr.len() < 2 {
        return None;
    }
    let lon = arr[0].as_f64()?;
    let lat = arr[1].as_f64()?;
    Some(GeoCoordinate::new(lat, lon))
}

/// Strings pass through; numbers are rendered as text; anything else is absent.
fn string(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn parse_geojson(root: &Map<String, Value>) -> Result<GlobeDataset, GlobeDataError> {
    let features = root
        .get("features")
        .and_then(Value::as_array)
        .ok_or_else(|| GlobeDataError::Malformed("FeatureCollection without features".into()))?;

    let mut nodes: Vec<GlobeNode> = Vec::new();
    // (properties, coordinates, feature index) for each LineString.
    let mut lines: Vec<(Map<String, Value>, Vec<GeoCoordinate>, usize)> = Vec::new();

    for (i, feature) in features.iter().enumerate() {
        let geometry = feature
            .get("geometry")
            .and_then(Value::as_object)
            .ok_or_else(|| GlobeDataError::Malformed(format!("feature {i} has no geometry")))?;
        let ty = geometry
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| GlobeDataError::Malformed(format!("feature {i} has no geometry")))?;
        let props = feature
            .get("properties")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();

        match ty {
            "Point" => {
                let c = position(geometry.get("coordinates")).ok_or_else(|| {
                    GlobeDataError::Malformed(format!("feature {i} Point coordinates"))
                })?;
                let id = string(props.get("id"))
                    .or_else(|| string(feature.get("id")))
                    .unwrap_or_else(|| format!("node-{i}"));
                let properties: BTreeMap<String, String> = props
                    .iter()
                    .filter(|(k, _)| !matches!(k.as_str(), "id" | "name" | "intensity"))
                    .filter_map(|(k, v)| string(Some(v)).map(|s| (k.clone(), s)))
                    .collect();
                let intensity = props
                    .get("intensity")
                    .and_then(Value::as_f64)
                    .map(|f| f as i64)
                    .unwrap_or(DEFAULT_INTENSITY);
                nodes.push(GlobeNode {
                    name: string(props.get("name")).unwrap_or_else(|| id.clone()),
                    id,
                    coordinate: c,
                    intensity,
                    properties,
                });
            }
            "LineString" => {
                let raw = geometry
                    .get("coordinates")
                    .and_then(Value::as_array)
                    .ok_or_else(|| {
                        GlobeDataError::Malformed(format!("feature {i} LineString coordinates"))
                    })?;
                let coords = raw.iter().filter_map(|p| position(Some(p))).collect();
                lines.push((props, coords, i));
            }
            _ => continue, // Polygons etc. are ignored for now.
        }
    }

    let mut edges = Vec::new();
    for (props, coords, index) in &lines {
        let weight = props.get("weight").and_then(Value::as_f64).unwrap_or(1.0);
        if let (Some(from), Some(to)) = (string(props.get("from")), string(props.get("to"))) {
            edges.push(GlobeEdge { from, to, weight });
        } else if let (Some(first), Some(last)) = (coords.first(), coords.last()) {
            match (nearest_node(&nodes, *first), nearest_node(&nodes, *last)) {
                (Some(from), Some(to)) => edges.push(GlobeEdge { from, to, weight }),
                _ => return Err(endpoint_error(*index)),
            }
        } else {
            return Err(endpoint_error(*index));
        }
    }
    Ok(GlobeDataset { nodes, edges })
}

fn endpoint_error(index: usize) -> GlobeDataError {
    GlobeDataError::Malformed(format!(
        "feature {index}: LineString needs properties.from/to or endpoints at nodes"
    ))
}

/// Id of the node closest to `c`, if it lies within [`ENDPOINT_MATCH_METERS`].
fn nearest_node(nodes: &[GlobeNode], c: GeoCoordinate) -> Option<String> {
    let best = nodes.iter().min_by(|a, b| {
        geo::distance_meters(a.coordinate, c)
            .partial_cmp(&geo::distance_meters(b.coordinate, c))
            .unwrap_or(std::cmp::Ordering::Equal)
    })?;
    (geo::distance_meters(best.coordinate, c) < ENDPOINT_MATCH_METERS).then(|| best.id.clone())
}
