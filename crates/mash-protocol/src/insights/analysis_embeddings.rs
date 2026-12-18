//! Installed analytical embedding results, shared without inference behavior.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Vector {
    pub fingerprint: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub vectors: Vec<Vector>,
    pub recipe: String,
    pub device: String,
    pub model: String,
    pub dimensions: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insights_embedding_wire_retains_required_fields_signed_values_and_strict_fields() {
        let encoded = r#"{"vectors":[{"fingerprint":"unit-1","values":[-1.0,0.0,0.5]}],"recipe":"recipe","device":"cpu","model":"model","dimensions":3}"#;
        let batch: Batch = serde_json::from_str(encoded).unwrap();
        assert_eq!(serde_json::to_string(&batch).unwrap(), encoded);
        assert!(
            serde_json::from_str::<Vector>(
                r#"{"fingerprint":"unit-1","values":[1.0],"extra":true}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<Batch>(
                &encoded.replace("\"dimensions\":3", "\"dimensions\":3,\"extra\":true")
            )
            .is_err()
        );
        assert!(serde_json::from_str::<Batch>(&encoded.replace(",\"dimensions\":3", "")).is_err());
    }
}
