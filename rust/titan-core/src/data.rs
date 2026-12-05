//! Globe dataset loading, validation and GeoJSON export (port of `GlobeDataset.swift`).

use crate::geo::{Coord, coord_is_valid, geo_distance_meters};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreNode {
    pub id: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub intensity: i64,
    pub properties: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreEdge {
    pub from: String,
    pub to: String,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreDataset {
    pub nodes: Vec<CoreNode>,
    pub edges: Vec<CoreEdge>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error, uniffi::Error)]
pub enum CoreGlobeError {
    #[error("Unsupported data format: {s}")]
    UnsupportedFormat { s: String },
    #[error("Node {node_id} has an invalid coordinate")]
    InvalidCoordinate { node_id: String },
    #[error("Duplicate node id {id}")]
    DuplicateNode { id: String },
    #[error("Edge {edge} references unknown node {missing}")]
    UnknownEdgeEndpoint { edge: String, missing: String },
    #[error("Malformed data: {s}")]
    Malformed { s: String },
}

fn malformed(s: impl Into<String>) -> CoreGlobeError {
    CoreGlobeError::Malformed { s: s.into() }
}

/// C `printf("%.16g")` (what Foundation's `NSNumber.stringValue` does for doubles).
fn format_g16(f: f64) -> String {
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    if !f.is_finite() {
        return f.to_string();
    }
    let sci = format!("{:.15e}", f);
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let x: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if !(-4..16).contains(&x) {
        format!(
            "{}e{}{:02}",
            trim(mant),
            if x < 0 { '-' } else { '+' },
            x.abs()
        )
    } else {
        trim(&format!("{:.*}", (15 - x).max(0) as usize, f))
    }
}

/// `as? NSNumber` for a JSON value: numbers and booleans.
fn ns_number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Swift `string(_:)`: String, or NSNumber.stringValue.
fn string(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(if *b { "1".into() } else { "0".into() }),
        Value::Number(n) => Some(if let Some(i) = n.as_i64() {
            i.to_string()
        } else if let Some(u) = n.as_u64() {
            u.to_string()
        } else {
            n.as_f64().map_or_else(|| n.to_string(), format_g16)
        }),
        _ => None,
    }
}

fn position(v: Option<&Value>) -> Option<Coord> {
    let arr = v?.as_array()?;
    if arr.len() < 2 {
        return None;
    }
    Some(Coord {
        latitude: ns_number(arr.get(1))?,
        longitude: ns_number(arr.first())?,
    })
}

fn node_coord(n: &CoreNode) -> Coord {
    Coord {
        latitude: n.latitude,
        longitude: n.longitude,
    }
}

fn int_value(f: f64) -> i64 {
    f as i64 // truncating, saturating (NSNumber.intValue)
}

fn parse_geojson(root: &Map<String, Value>) -> Result<CoreDataset, CoreGlobeError> {
    let features = root
        .get("features")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().map(Value::as_object).collect::<Option<Vec<_>>>())
        .ok_or_else(|| malformed("FeatureCollection without features"))?;
    let mut nodes: Vec<CoreNode> = Vec::new();
    struct Line<'a> {
        props: Option<&'a Map<String, Value>>,
        coords: Vec<Coord>,
        index: usize,
    }
    let mut lines: Vec<Line> = Vec::new();
    for (i, feature) in features.iter().enumerate() {
        let geometry = feature.get("geometry").and_then(Value::as_object);
        let gtype = geometry.and_then(|g| g.get("type")).and_then(Value::as_str);
        let (Some(geometry), Some(gtype)) = (geometry, gtype) else {
            return Err(malformed(format!("feature {i} has no geometry")));
        };
        let props = feature.get("properties").and_then(Value::as_object);
        let prop = |k: &str| props.and_then(|p| p.get(k));
        match gtype {
            "Point" => {
                let Some(c) = position(geometry.get("coordinates")) else {
                    return Err(malformed(format!("feature {i} Point coordinates")));
                };
                let id = string(prop("id"))
                    .or_else(|| string(feature.get("id")))
                    .unwrap_or_else(|| format!("node-{i}"));
                let mut extra = HashMap::new();
                if let Some(p) = props {
                    for (k, v) in p {
                        if !["id", "name", "intensity"].contains(&k.as_str())
                            && let Some(s) = string(Some(v))
                        {
                            extra.insert(k.clone(), s);
                        }
                    }
                }
                nodes.push(CoreNode {
                    name: string(prop("name")).unwrap_or_else(|| id.clone()),
                    id,
                    latitude: c.latitude,
                    longitude: c.longitude,
                    intensity: ns_number(prop("intensity")).map_or(10, int_value),
                    properties: extra,
                });
            }
            "LineString" => {
                let Some(raw) = geometry.get("coordinates").and_then(Value::as_array) else {
                    return Err(malformed(format!("feature {i} LineString coordinates")));
                };
                lines.push(Line {
                    props,
                    coords: raw.iter().filter_map(|v| position(Some(v))).collect(),
                    index: i,
                });
            }
            _ => {}
        }
    }
    let nearest = |c: Coord| -> Option<String> {
        let best = nodes.iter().min_by(|a, b| {
            geo_distance_meters(node_coord(a), c)
                .partial_cmp(&geo_distance_meters(node_coord(b), c))
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        (geo_distance_meters(node_coord(best), c) < 1_000.0).then(|| best.id.clone())
    };
    let mut edges = Vec::new();
    for line in &lines {
        let prop = |k: &str| line.props.and_then(|p| p.get(k));
        let weight = ns_number(prop("weight")).unwrap_or(1.0);
        if let (Some(from), Some(to)) = (string(prop("from")), string(prop("to"))) {
            edges.push(CoreEdge { from, to, weight });
        } else if let (Some(first), Some(last)) = (line.coords.first(), line.coords.last())
            && let (Some(from), Some(to)) = (nearest(*first), nearest(*last))
        {
            edges.push(CoreEdge { from, to, weight });
        } else {
            return Err(malformed(format!(
                "feature {}: LineString needs properties.from/to or endpoints at nodes",
                line.index
            )));
        }
    }
    Ok(CoreDataset { nodes, edges })
}

fn parse_native(root: &Map<String, Value>) -> Result<CoreDataset, CoreGlobeError> {
    let err = |m: &str| malformed(format!("native dataset: {m}"));
    let arr = |k: &str| {
        root.get(k)
            .and_then(Value::as_array)
            .ok_or_else(|| err(&format!("{k} must be an array")))
    };
    let mut nodes = Vec::new();
    for n in arr("nodes")? {
        let o = n.as_object().ok_or_else(|| err("node must be an object"))?;
        let s = |k: &str| {
            o.get(k)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| err(&format!("node.{k}")))
        };
        let coord = o
            .get("coordinate")
            .and_then(Value::as_object)
            .ok_or_else(|| err("node.coordinate"))?;
        let num = |k: &str| {
            coord
                .get(k)
                .and_then(Value::as_f64)
                .ok_or_else(|| err(&format!("coordinate.{k}")))
        };
        let mut props = HashMap::new();
        for (k, v) in o
            .get("properties")
            .and_then(Value::as_object)
            .ok_or_else(|| err("node.properties"))?
        {
            props.insert(
                k.clone(),
                v.as_str().ok_or_else(|| err("property value"))?.to_string(),
            );
        }
        nodes.push(CoreNode {
            id: s("id")?,
            name: s("name")?,
            latitude: num("latitude")?,
            longitude: num("longitude")?,
            intensity: o
                .get("intensity")
                .and_then(Value::as_i64)
                .ok_or_else(|| err("node.intensity"))?,
            properties: props,
        });
    }
    let mut edges = Vec::new();
    for e in arr("edges")? {
        let o = e.as_object().ok_or_else(|| err("edge must be an object"))?;
        let s = |k: &str| {
            o.get(k)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| err(&format!("edge.{k}")))
        };
        edges.push(CoreEdge {
            from: s("from")?,
            to: s("to")?,
            weight: o
                .get("weight")
                .and_then(Value::as_f64)
                .ok_or_else(|| err("edge.weight"))?,
        });
    }
    Ok(CoreDataset { nodes, edges })
}

#[uniffi::export]
pub fn validate_dataset(dataset: CoreDataset) -> Result<(), CoreGlobeError> {
    let mut seen = HashSet::new();
    for n in &dataset.nodes {
        if !seen.insert(n.id.clone()) {
            return Err(CoreGlobeError::DuplicateNode { id: n.id.clone() });
        }
        if !coord_is_valid(node_coord(n)) {
            return Err(CoreGlobeError::InvalidCoordinate {
                node_id: n.id.clone(),
            });
        }
    }
    for e in &dataset.edges {
        for end in [&e.from, &e.to] {
            if !seen.contains(end) {
                return Err(CoreGlobeError::UnknownEdgeEndpoint {
                    edge: format!("{}->{}", e.from, e.to),
                    missing: end.clone(),
                });
            }
        }
    }
    Ok(())
}

/// GeoJSON `FeatureCollection` or native `{nodes, edges}`; validated.
#[uniffi::export]
pub fn load_globe_data(data: Vec<u8>) -> Result<CoreDataset, CoreGlobeError> {
    let value: Value =
        serde_json::from_slice(&data).map_err(|e| malformed(format!("not JSON ({e})")))?;
    let Value::Object(root) = value else {
        return Err(malformed("top level must be an object"));
    };
    let dataset = if let Some(t) = root.get("type").and_then(Value::as_str) {
        if t != "FeatureCollection" {
            return Err(CoreGlobeError::UnsupportedFormat {
                s: format!("GeoJSON type {t}"),
            });
        }
        parse_geojson(&root)?
    } else if root.contains_key("nodes") {
        parse_native(&root)?
    } else {
        return Err(CoreGlobeError::UnsupportedFormat {
            s: "expected a GeoJSON FeatureCollection or {nodes, edges}".into(),
        });
    };
    validate_dataset(dataset.clone())?;
    Ok(dataset)
}

/// Pretty-printed, key-sorted GeoJSON that round-trips through `load_globe_data`.
#[uniffi::export]
pub fn dataset_to_geojson(dataset: CoreDataset) -> Vec<u8> {
    let mut features: Vec<Value> = dataset
        .nodes
        .iter()
        .map(|n| {
            let mut props: Map<String, Value> = n
                .properties
                .iter()
                .map(|(k, v)| (k.clone(), json!(v)))
                .collect();
            props.insert("id".into(), json!(n.id));
            props.insert("name".into(), json!(n.name));
            props.insert("intensity".into(), json!(n.intensity));
            json!({"type": "Feature",
                   "geometry": {"type": "Point", "coordinates": [n.longitude, n.latitude]},
                   "properties": props})
        })
        .collect();
    let by_id: HashMap<&str, &CoreNode> = dataset
        .nodes
        .iter()
        .rev()
        .map(|n| (n.id.as_str(), n))
        .collect();
    for e in &dataset.edges {
        let (Some(a), Some(b)) = (by_id.get(e.from.as_str()), by_id.get(e.to.as_str())) else {
            continue;
        };
        features.push(json!({"type": "Feature",
            "geometry": {"type": "LineString", "coordinates": [[a.longitude, a.latitude], [b.longitude, b.latitude]]},
            "properties": {"from": e.from, "to": e.to, "weight": e.weight}}));
    }
    serde_json::to_vec_pretty(&json!({"type": "FeatureCollection", "features": features}))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(s: &str) -> Result<CoreDataset, CoreGlobeError> {
        load_globe_data(s.as_bytes().to_vec())
    }

    #[test]
    fn fixture_and_default() {
        let ds = load_globe_data(
            include_bytes!("../../../Tests/TitanCoreTests/Fixtures/sample_network.geojson")
                .to_vec(),
        )
        .unwrap();
        assert_eq!(ds.nodes.len(), 4);
        assert_eq!(ds.edges.len(), 2);
        assert_eq!(
            ds.nodes.iter().find(|n| n.id == "nyc").unwrap().intensity,
            8
        );
        assert_eq!(
            (ds.edges[1].from.as_str(), ds.edges[1].to.as_str()),
            ("lon", "tyo")
        );
        let d = load_globe_data(
            include_bytes!("../../../Sources/TitanCore/Resources/default_network.geojson").to_vec(),
        )
        .unwrap();
        assert_eq!((d.nodes.len(), d.edges.len()), (9, 8));
        assert_eq!(d.nodes.iter().map(|n| n.intensity).sum::<i64>(), 140);
        let back = load_globe_data(dataset_to_geojson(ds.clone())).unwrap();
        assert_eq!(back.nodes.len(), ds.nodes.len());
    }

    #[test]
    fn errors() {
        let unknown = r#"{"nodes":[{"id":"a","name":"A","coordinate":{"latitude":0,"longitude":0},"intensity":1,"properties":{}}],"edges":[{"from":"a","to":"zz","weight":1}]}"#;
        assert_eq!(
            load(unknown),
            Err(CoreGlobeError::UnknownEdgeEndpoint {
                edge: "a->zz".into(),
                missing: "zz".into()
            })
        );
        let bad = r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[200,95]},"properties":{"id":"x"}}]}"#;
        assert_eq!(
            load(bad),
            Err(CoreGlobeError::InvalidCoordinate {
                node_id: "x".into()
            })
        );
        let dup = r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[1,1]},"properties":{"id":"x"}},{"type":"Feature","geometry":{"type":"Point","coordinates":[2,2]},"properties":{"id":"x"}}]}"#;
        assert_eq!(
            load(dup),
            Err(CoreGlobeError::DuplicateNode { id: "x".into() })
        );
        assert!(matches!(
            load(r#"{"type":"Feature"}"#),
            Err(CoreGlobeError::UnsupportedFormat { .. })
        ));
        assert!(matches!(
            load("nope"),
            Err(CoreGlobeError::Malformed { .. })
        ));
    }
}
