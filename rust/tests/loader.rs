//! Port of `Tests/TitanCoreTests/GlobeDataLoaderTests.swift`. Uses the same fixtures as the Swift
//! suite so both implementations are checked against one dataset.

use titan_core::{GlobeDataError, GlobeDataLoader, GlobeEdge};

const SAMPLE: &[u8] = include_bytes!("../../Tests/TitanCoreTests/Fixtures/sample_network.geojson");
const DEFAULT_NETWORK: &[u8] =
    include_bytes!("../../Sources/TitanCore/Resources/default_network.geojson");

#[test]
fn parses_fixture_nodes_and_edges() {
    let ds = GlobeDataLoader::load(SAMPLE).expect("fixture loads");
    assert_eq!(
        ds.nodes.len(),
        4,
        "4 Point features; the Polygon is ignored"
    );
    assert_eq!(ds.edges.len(), 2);

    // Feature-level id is used when properties.id is absent.
    let nyc = ds.node("nyc").expect("nyc");
    assert_eq!(nyc.name, "New York");
    assert_eq!(nyc.intensity, 8);
    assert_eq!(nyc.properties.get("tier").map(String::as_str), Some("1"));
    assert_eq!(
        ds.node("la").expect("la").intensity,
        10,
        "default intensity"
    );

    assert_eq!(
        ds.edges[0],
        GlobeEdge {
            from: "nyc".into(),
            to: "la".into(),
            weight: 2.0
        }
    );
    // Edge without from/to is matched by endpoint coordinates.
    assert_eq!(ds.edges[1].from, "lon");
    assert_eq!(ds.edges[1].to, "tyo");
    assert_eq!(ds.arcs().len(), 2);
}

#[test]
fn bundled_default_network_loads() {
    let ds = GlobeDataLoader::load(DEFAULT_NETWORK).expect("default network loads");
    assert_eq!(ds.nodes.len(), 9);
    assert_eq!(ds.edges.len(), 8);
    assert_eq!(ds.nodes.iter().map(|n| n.intensity).sum::<i64>(), 140);
}

#[test]
fn geojson_round_trip_and_native_round_trip() {
    let original = GlobeDataLoader::load(SAMPLE).unwrap();

    let geo_text = GlobeDataLoader::to_geojson(&original).unwrap();
    let geo = GlobeDataLoader::load(geo_text.as_bytes()).unwrap();
    let mut ids: Vec<_> = geo.nodes.iter().map(|n| n.id.clone()).collect();
    let mut orig_ids: Vec<_> = original.nodes.iter().map(|n| n.id.clone()).collect();
    ids.sort();
    orig_ids.sort();
    assert_eq!(ids, orig_ids);
    assert_eq!(geo.edges.len(), original.edges.len());

    let native_text = serde_json::to_vec(&original).unwrap();
    let native = GlobeDataLoader::load(&native_text).unwrap();
    assert_eq!(native, original);
}

#[test]
fn unknown_edge_endpoint_is_rejected() {
    let text = r#"{"nodes":[{"id":"a","name":"A","coordinate":{"latitude":0,"longitude":0},"intensity":1,"properties":{}}],"edges":[{"from":"a","to":"zz","weight":1}]}"#;
    assert_eq!(
        GlobeDataLoader::load(text.as_bytes()).unwrap_err(),
        GlobeDataError::UnknownEdgeEndpoint {
            edge: "a->zz".into(),
            missing: "zz".into()
        }
    );
}

#[test]
fn invalid_coordinate_is_rejected() {
    let text = r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[200,95]},"properties":{"id":"x"}}]}"#;
    assert_eq!(
        GlobeDataLoader::load(text.as_bytes()).unwrap_err(),
        GlobeDataError::InvalidCoordinate("x".into())
    );
}

#[test]
fn duplicate_node_is_rejected() {
    let text = r#"{"type":"FeatureCollection","features":[{"type":"Feature","geometry":{"type":"Point","coordinates":[1,1]},"properties":{"id":"x"}},{"type":"Feature","geometry":{"type":"Point","coordinates":[2,2]},"properties":{"id":"x"}}]}"#;
    assert_eq!(
        GlobeDataLoader::load(text.as_bytes()).unwrap_err(),
        GlobeDataError::DuplicateNode("x".into())
    );
}

#[test]
fn malformed_inputs_are_rejected() {
    assert!(matches!(
        GlobeDataLoader::load(br#"{"type":"Feature"}"#),
        Err(GlobeDataError::UnsupportedFormat(_))
    ));
    assert!(matches!(
        GlobeDataLoader::load(b"nope"),
        Err(GlobeDataError::Malformed(_))
    ));
    assert!(matches!(
        GlobeDataLoader::load(b"[]"),
        Err(GlobeDataError::Malformed(_))
    ));
}
