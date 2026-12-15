//! View build evidence reported for one node's current silver revision.
use super::silver_revision::State;
use crate::views::config::Build;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SharedViewsManifest")]
pub struct Manifest {
    pub(super) schema_version: u32,
    /// The interpretation part every agent shares; a change to one agent's
    /// reading reaches views as a change of the silver state.
    pub(super) interpretation_version: u32,
    pub build: Build,
    pub(super) model_generation: String,
    pub silver: State,
}

impl Manifest {
    pub(super) fn new(build: Build, model_generation: String, silver: State) -> Self {
        Self {
            schema_version: 1,
            interpretation_version: crate::silver::certificate::SHARED_INTERPRETATION,
            build,
            model_generation,
            silver,
        }
    }
}
