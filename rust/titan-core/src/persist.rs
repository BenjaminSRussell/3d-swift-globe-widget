//! Bookmark and session persistence: JSON byte-compatible with the previous Swift `Codable`
//! implementation (`JSONEncoder` with `.prettyPrinted` + `.sortedKeys` + `.iso8601` dates;
//! `UUID` as an upper-case string). Decoding accepts anything the Swift code wrote.

use crate::data::{CoreDataset, CoreEdge, CoreGlobeError, CoreNode, validate_dataset};
use serde_json::{Map, Number, Value};
use std::collections::HashMap;

pub const CURRENT_SESSION_VERSION: i64 = 1;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreBookmark {
    /// UUID string (normalised to upper case).
    pub id: String,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub distance_meters: f64,
    pub pitch: f64,
    pub heading: f64,
    /// Seconds since the Unix epoch (whole seconds).
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CoreSession {
    pub version: i64,
    pub dataset: CoreDataset,
    pub bookmarks: Vec<CoreBookmark>,
}

fn malformed(s: impl Into<String>) -> CoreGlobeError {
    CoreGlobeError::Malformed { s: s.into() }
}

// ------------------------------------------------------------------ dates (ISO 8601, UTC)

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn format_iso8601(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn parse_iso8601(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (
        num(0..4)?,
        num(5..7)?,
        num(8..10)?,
        num(11..13)?,
        num(14..16)?,
        num(17..19)?,
    );
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let offset = match &s[19..] {
        "Z" => 0,
        z if z.len() == 6 && (z.starts_with('+') || z.starts_with('-')) && &z[3..4] == ":" => {
            let v = z[1..3].parse::<i64>().ok()? * 3600 + z[4..6].parse::<i64>().ok()? * 60;
            if z.starts_with('-') { -v } else { v }
        }
        _ => return None,
    };
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + se - offset)
}

// ------------------------------------------------------------------ UUID

fn normalise_uuid(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let ok = b.len() == 36
        && b.iter().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                *c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        });
    ok.then(|| s.to_uppercase())
}

// ------------------------------------------------------------------ Swift-style JSON writer

/// Swift `Double.description` with a trailing ".0" removed (JSONEncoder output).
fn swift_double(f: f64) -> String {
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    let sci = format!("{f:e}"); // shortest round-trip digits, e.g. "1.5e-5"
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let x: i32 = exp.parse().unwrap_or(0);
    if (-4..16).contains(&x) {
        let s = format!("{f}"); // shortest decimal, never exponent form
        s.strip_suffix(".0").map_or(s.clone(), str::to_string)
    } else {
        let sign = if x < 0 { '-' } else { '+' };
        format!("{mant}e{sign}{:02}", x.abs())
    }
}

fn write_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(out: &mut String, v: &Value, depth: usize) {
    let pad = |out: &mut String, d: usize| out.push_str(&"  ".repeat(d));
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => out.push_str(&i.to_string()),
            (_, Some(u)) => out.push_str(&u.to_string()),
            _ => out.push_str(&swift_double(n.as_f64().unwrap_or(0.0))),
        },
        Value::String(s) => write_str(out, s),
        Value::Array(a) if a.is_empty() => {
            // Foundation quirk: an empty container pretty-prints as "[", blank line, indent, "]".
            out.push_str("[\n\n");
            pad(out, depth);
            out.push(']');
        }
        Value::Array(a) => {
            out.push_str("[\n");
            for (i, item) in a.iter().enumerate() {
                pad(out, depth + 1);
                write_value(out, item, depth + 1);
                out.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
            }
            pad(out, depth);
            out.push(']');
        }
        Value::Object(m) if m.is_empty() => {
            out.push_str("{\n\n");
            pad(out, depth);
            out.push('}');
        }
        Value::Object(m) => {
            out.push_str("{\n");
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            for (i, k) in keys.iter().enumerate() {
                pad(out, depth + 1);
                write_str(out, k);
                out.push_str(" : ");
                write_value(out, &m[*k], depth + 1);
                out.push_str(if i + 1 < keys.len() { ",\n" } else { "\n" });
            }
            pad(out, depth);
            out.push('}');
        }
    }
}

fn to_swift_json(v: &Value) -> Vec<u8> {
    let mut s = String::new();
    write_value(&mut s, v, 0);
    s.into_bytes()
}

fn num(f: f64) -> Value {
    Number::from_f64(f).map_or(Value::Null, Value::Number)
}

// ------------------------------------------------------------------ value <-> structs

fn bookmark_value(b: &CoreBookmark) -> Value {
    let mut m = Map::new();
    m.insert(
        "id".into(),
        Value::String(normalise_uuid(&b.id).unwrap_or_else(|| b.id.to_uppercase())),
    );
    m.insert("name".into(), Value::String(b.name.clone()));
    m.insert("center".into(), {
        let mut c = Map::new();
        c.insert("latitude".into(), num(b.latitude));
        c.insert("longitude".into(), num(b.longitude));
        Value::Object(c)
    });
    m.insert("distanceMeters".into(), num(b.distance_meters));
    m.insert("pitch".into(), num(b.pitch));
    m.insert("heading".into(), num(b.heading));
    m.insert(
        "createdAt".into(),
        Value::String(format_iso8601(b.created_at)),
    );
    Value::Object(m)
}

fn decode_err(what: &str) -> CoreGlobeError {
    malformed(format!("decoding failed: {what}"))
}

fn f64_of(o: &Map<String, Value>, k: &str) -> Result<f64, CoreGlobeError> {
    o.get(k)
        .and_then(Value::as_f64)
        .ok_or_else(|| decode_err(k))
}

fn str_of(o: &Map<String, Value>, k: &str) -> Result<String, CoreGlobeError> {
    o.get(k)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| decode_err(k))
}

fn int_of(o: &Map<String, Value>, k: &str) -> Result<i64, CoreGlobeError> {
    o.get(k)
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
        })
        .ok_or_else(|| decode_err(k))
}

fn decode_bookmark(v: &Value) -> Result<CoreBookmark, CoreGlobeError> {
    let o = v.as_object().ok_or_else(|| decode_err("bookmark"))?;
    let center = o
        .get("center")
        .and_then(Value::as_object)
        .ok_or_else(|| decode_err("center"))?;
    Ok(CoreBookmark {
        id: normalise_uuid(&str_of(o, "id")?).ok_or_else(|| decode_err("id"))?,
        name: str_of(o, "name")?,
        latitude: f64_of(center, "latitude")?,
        longitude: f64_of(center, "longitude")?,
        distance_meters: f64_of(o, "distanceMeters")?,
        pitch: f64_of(o, "pitch")?,
        heading: f64_of(o, "heading")?,
        created_at: parse_iso8601(&str_of(o, "createdAt")?)
            .ok_or_else(|| decode_err("createdAt"))?,
    })
}

fn decode_bookmarks(v: &Value) -> Result<Vec<CoreBookmark>, CoreGlobeError> {
    v.as_array()
        .ok_or_else(|| decode_err("bookmarks"))?
        .iter()
        .map(decode_bookmark)
        .collect()
}

fn dataset_value(d: &CoreDataset) -> Value {
    let nodes = d
        .nodes
        .iter()
        .map(|n| {
            let mut m = Map::new();
            m.insert("id".into(), Value::String(n.id.clone()));
            m.insert("name".into(), Value::String(n.name.clone()));
            m.insert("coordinate".into(), {
                let mut c = Map::new();
                c.insert("latitude".into(), num(n.latitude));
                c.insert("longitude".into(), num(n.longitude));
                Value::Object(c)
            });
            m.insert("intensity".into(), Value::from(n.intensity));
            m.insert(
                "properties".into(),
                Value::Object(
                    n.properties
                        .iter()
                        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                        .collect(),
                ),
            );
            Value::Object(m)
        })
        .collect();
    let edges = d
        .edges
        .iter()
        .map(|e| {
            let mut m = Map::new();
            m.insert("from".into(), Value::String(e.from.clone()));
            m.insert("to".into(), Value::String(e.to.clone()));
            m.insert("weight".into(), num(e.weight));
            Value::Object(m)
        })
        .collect();
    let mut m = Map::new();
    m.insert("nodes".into(), Value::Array(nodes));
    m.insert("edges".into(), Value::Array(edges));
    Value::Object(m)
}

fn decode_dataset(v: &Value) -> Result<CoreDataset, CoreGlobeError> {
    let o = v.as_object().ok_or_else(|| decode_err("dataset"))?;
    let mut nodes = Vec::new();
    for n in o
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| decode_err("nodes"))?
    {
        let n = n.as_object().ok_or_else(|| decode_err("node"))?;
        let c = n
            .get("coordinate")
            .and_then(Value::as_object)
            .ok_or_else(|| decode_err("coordinate"))?;
        let mut props = HashMap::new();
        for (k, v) in n
            .get("properties")
            .and_then(Value::as_object)
            .ok_or_else(|| decode_err("properties"))?
        {
            props.insert(
                k.clone(),
                v.as_str()
                    .ok_or_else(|| decode_err("property"))?
                    .to_string(),
            );
        }
        nodes.push(CoreNode {
            id: str_of(n, "id")?,
            name: str_of(n, "name")?,
            latitude: f64_of(c, "latitude")?,
            longitude: f64_of(c, "longitude")?,
            intensity: int_of(n, "intensity")?,
            properties: props,
        });
    }
    let mut edges = Vec::new();
    for e in o
        .get("edges")
        .and_then(Value::as_array)
        .ok_or_else(|| decode_err("edges"))?
    {
        let e = e.as_object().ok_or_else(|| decode_err("edge"))?;
        edges.push(CoreEdge {
            from: str_of(e, "from")?,
            to: str_of(e, "to")?,
            weight: f64_of(e, "weight")?,
        });
    }
    Ok(CoreDataset { nodes, edges })
}

fn parse(data: &[u8]) -> Result<Value, CoreGlobeError> {
    serde_json::from_slice(data).map_err(|e| malformed(format!("not JSON ({e})")))
}

// ------------------------------------------------------------------ exported API

#[uniffi::export]
pub fn bookmarks_decode(data: Vec<u8>) -> Result<Vec<CoreBookmark>, CoreGlobeError> {
    decode_bookmarks(&parse(&data)?)
}

#[uniffi::export]
pub fn bookmarks_encode(bookmarks: Vec<CoreBookmark>) -> Vec<u8> {
    to_swift_json(&Value::Array(
        bookmarks.iter().map(bookmark_value).collect(),
    ))
}

#[uniffi::export]
pub fn bookmarks_remove(bookmarks: Vec<CoreBookmark>, id: String) -> Vec<CoreBookmark> {
    let id = id.to_uppercase();
    bookmarks
        .into_iter()
        .filter(|b| b.id.to_uppercase() != id)
        .collect()
}

#[uniffi::export]
pub fn bookmarks_rename(
    mut bookmarks: Vec<CoreBookmark>,
    id: String,
    name: String,
) -> Vec<CoreBookmark> {
    let id = id.to_uppercase();
    if let Some(b) = bookmarks.iter_mut().find(|b| b.id.to_uppercase() == id) {
        b.name = name;
    }
    bookmarks
}

#[uniffi::export]
pub fn session_export(session: CoreSession) -> Vec<u8> {
    let mut m = Map::new();
    m.insert("version".into(), Value::from(session.version));
    m.insert("dataset".into(), dataset_value(&session.dataset));
    m.insert(
        "bookmarks".into(),
        Value::Array(session.bookmarks.iter().map(bookmark_value).collect()),
    );
    to_swift_json(&Value::Object(m))
}

#[uniffi::export]
pub fn session_import(data: Vec<u8>) -> Result<CoreSession, CoreGlobeError> {
    let v = parse(&data)?;
    let o = v.as_object().ok_or_else(|| decode_err("session"))?;
    let session = CoreSession {
        version: int_of(o, "version")?,
        dataset: decode_dataset(o.get("dataset").ok_or_else(|| decode_err("dataset"))?)?,
        bookmarks: decode_bookmarks(o.get("bookmarks").ok_or_else(|| decode_err("bookmarks"))?)?,
    };
    if session.version > CURRENT_SESSION_VERSION {
        return Err(CoreGlobeError::UnsupportedFormat {
            s: format!("session version {}", session.version),
        });
    }
    validate_dataset(session.dataset.clone())?;
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bm(id: &str, name: &str, secs: i64) -> CoreBookmark {
        CoreBookmark {
            id: id.into(),
            name: name.into(),
            latitude: 39.0,
            longitude: -96.5,
            distance_meters: 8_000_000.0,
            pitch: 0.0,
            heading: 12.25,
            created_at: secs,
        }
    }

    #[test]
    fn dates_round_trip() {
        for s in [0, 1_764_900_000, 951_782_400, -86_400, 4_102_444_800] {
            assert_eq!(parse_iso8601(&format_iso8601(s)), Some(s));
        }
        assert_eq!(format_iso8601(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(
            parse_iso8601("2023-11-14T23:13:20+01:00"),
            Some(1_700_000_000)
        );
        assert_eq!(parse_iso8601("2023-11-14"), None);
    }

    #[test]
    fn swift_style_output() {
        let out = String::from_utf8(bookmarks_encode(vec![bm(
            "e621e1f8-c36c-495a-93fc-0c247a3e6e5f",
            "A/B \"x\"",
            1_700_000_000,
        )]))
        .unwrap();
        let want = "[\n  {\n    \"center\" : {\n      \"latitude\" : 39,\n      \"longitude\" : -96.5\n    },\n    \"createdAt\" : \"2023-11-14T22:13:20Z\",\n    \"distanceMeters\" : 8000000,\n    \"heading\" : 12.25,\n    \"id\" : \"E621E1F8-C36C-495A-93FC-0C247A3E6E5F\",\n    \"name\" : \"A\\/B \\\"x\\\"\",\n    \"pitch\" : 0\n  }\n]";
        assert_eq!(out, want);
        assert_eq!(
            bookmarks_decode(out.into_bytes()).unwrap()[0].name,
            "A/B \"x\""
        );
        assert_eq!(swift_double(1e16), "1e+16");
        assert_eq!(swift_double(0.00001), "1e-05");
        assert_eq!(swift_double(0.0001), "0.0001");
    }

    #[test]
    fn ops_and_session() {
        let l = vec![
            bm("E621E1F8-C36C-495A-93FC-0C247A3E6E5F", "a", 0),
            bm("00000000-0000-0000-0000-000000000001", "b", 5),
        ];
        assert_eq!(
            bookmarks_remove(l.clone(), "e621e1f8-c36c-495a-93fc-0c247a3e6e5f".into()).len(),
            1
        );
        assert_eq!(
            bookmarks_rename(
                l.clone(),
                "00000000-0000-0000-0000-000000000001".into(),
                "z".into()
            )[1]
            .name,
            "z"
        );
        let s = CoreSession {
            version: 1,
            dataset: CoreDataset {
                nodes: vec![],
                edges: vec![],
            },
            bookmarks: l,
        };
        let back = session_import(session_export(s.clone())).unwrap();
        assert_eq!(back, s);
        let mut future = s;
        future.version = 2;
        assert!(matches!(
            session_import(session_export(future)),
            Err(CoreGlobeError::UnsupportedFormat { .. })
        ));
    }
}
