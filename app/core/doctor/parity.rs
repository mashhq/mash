//! The #332 feature x agent parity matrix, as `mash doctor` reports it.
//!
//! The single source of truth is the checked-in data file the connector
//! SDK's enforcement test keeps honest
//! (`connector-sdk/parity_matrix.json`, run against the Tier A staged
//! stores by `connector-sdk/tests/test_parity_matrix.py`). This module
//! only embeds and renders that file; it never restates the matrix.

use super::{Check, Finding};
use serde_json::Value;

const MATRIX: &str = include_str!("../../../connector-sdk/parity_matrix.json");

/// One finding per connector, in the matrix's own order, each naming the
/// ten features and how that agent's history populates them.
pub(super) fn findings() -> Vec<Finding> {
    let Ok(document) = serde_json::from_str::<Value>(MATRIX) else {
        return vec![Finding::found(
            Check::ParityMatrix,
            super::State::Problem,
            "The parity matrix data could not be read.",
        )];
    };
    let features: Vec<&str> = document["features"]
        .as_array()
        .map(|features| {
            features
                .iter()
                .filter_map(|feature| feature["key"].as_str())
                .collect()
        })
        .unwrap_or_default();
    let Some(connectors) = document["connectors"].as_object() else {
        return Vec::new();
    };
    let mut names: Vec<&String> = connectors.keys().collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let cells: Vec<String> = features
                .iter()
                .map(|feature| {
                    let value = connectors[name]["features"][feature]["value"]
                        .as_str()
                        .unwrap_or("never");
                    format!("{feature} {value}")
                })
                .collect();
            Finding::ok(Check::ParityMatrix, format!("{name}: {}", cells.join(", ")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_renders_one_finding_per_connector() {
        let findings = findings();
        assert_eq!(findings.len(), 11);
        assert!(
            findings
                .iter()
                .all(|finding| finding.check == Check::ParityMatrix)
        );
        let text = findings
            .iter()
            .map(|finding| finding.summary.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("claude: origin never"));
        assert!(text.contains("projects always"));
        assert!(text.contains("opencode: origin never"));
    }

    #[test]
    fn matrix_covers_the_ten_features() {
        let document: Value = serde_json::from_str(MATRIX).unwrap();
        assert_eq!(document["features"].as_array().unwrap().len(), 10);
    }
}
