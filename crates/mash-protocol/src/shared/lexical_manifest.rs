//! Lexical artifact identity is independent of dense models and recipes.
use super::revision::State;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    schema_version: u32,
    /// The interpretation part every agent shares; a change to one agent's
    /// reading reaches views as a change of the history state.
    interpretation_version: u32,
    representation_version: u32,
    history: State,
}

impl Manifest {
    pub fn new(history: State) -> Self {
        Self {
            schema_version: 1,
            interpretation_version: crate::ingest::certificate::SHARED_INTERPRETATION,
            representation_version: 1,
            history,
        }
    }

    pub fn matches(&self, history: Option<&State>) -> bool {
        self.schema_version == 1
            && self.representation_version == 1
            && self.interpretation_version == crate::ingest::certificate::SHARED_INTERPRETATION
            && self.history.validate().is_ok()
            && history == Some(&self.history)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lexical_identity_rejects_stale_history_and_unknown_versions() {
        let history = State::next(None, "a".repeat(64)).unwrap();
        let manifest = Manifest::new(history.clone());
        assert!(manifest.matches(Some(&history)));
        assert!(!manifest.matches(None));
        let changed = State::next(Some(&history), "b".repeat(64)).unwrap();
        assert!(!manifest.matches(Some(&changed)));
        for field in 0..3 {
            let mut unknown = manifest.clone();
            match field {
                0 => unknown.schema_version += 1,
                1 => unknown.interpretation_version += 1,
                _ => unknown.representation_version += 1,
            }
            assert!(!unknown.matches(Some(&history)));
        }
        assert_eq!(
            serde_json::from_str::<Manifest>(&serde_json::to_string(&manifest).unwrap()).unwrap(),
            manifest
        );
    }
}
