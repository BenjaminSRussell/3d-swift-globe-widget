//! Environment overrides for `Configuration.fromEnvironment` (port).

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EnvOverrides {
    pub data_path: Option<String>,
    pub bookmarks_path: Option<String>,
    /// `Some` when `TITAN_AUTOFIT` is set.
    pub auto_fit: Option<bool>,
    pub arc_seconds: Option<f64>,
}

/// `TITAN_DATA`, `TITAN_BOOKMARKS`, `TITAN_AUTOFIT` (0/false/no/off disable), `TITAN_ARC_SECONDS` (> 0).
#[uniffi::export]
pub fn parse_env_overrides(env: HashMap<String, String>) -> EnvOverrides {
    let non_empty = |k: &str| env.get(k).filter(|v| !v.is_empty()).cloned();
    EnvOverrides {
        data_path: non_empty("TITAN_DATA"),
        bookmarks_path: non_empty("TITAN_BOOKMARKS"),
        auto_fit: env
            .get("TITAN_AUTOFIT")
            .map(|v| !["0", "false", "no", "off"].contains(&v.to_lowercase().as_str())),
        arc_seconds: env
            .get("TITAN_ARC_SECONDS")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|s| *s > 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let e: HashMap<String, String> = [
            ("TITAN_DATA", "/x.json"),
            ("TITAN_AUTOFIT", "OFF"),
            ("TITAN_ARC_SECONDS", "2.5"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .into();
        let o = parse_env_overrides(e);
        assert_eq!(o.data_path.as_deref(), Some("/x.json"));
        assert_eq!(o.auto_fit, Some(false));
        assert_eq!(o.arc_seconds, Some(2.5));
        assert_eq!(parse_env_overrides(HashMap::new()).auto_fit, None);
    }
}
