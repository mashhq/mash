//! Model selection and measured tool execution from VS Code's persisted schema.
use crate::tools::{Execution, ModelAttribution};
use serde::Deserialize;

#[cfg(test)]
#[path = "metadata_tests.rs"]
mod tests;

#[derive(Deserialize)]
pub struct ResultMetadata {
    pub metadata: Option<ResponseMetadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponseMetadata {
    pub resolved_model: Option<String>,
}

pub fn attribution(turn: &super::models::Turn) -> Option<ModelAttribution> {
    let observed = ModelAttribution::observed(
        turn.result
            .as_ref()
            .and_then(|result| result.metadata.as_ref())
            .and_then(|metadata| metadata.resolved_model.as_deref()),
    );
    let requested = ModelAttribution::requested(turn.model_id.as_deref());
    match (observed, requested) {
        (Some(mut observed), Some(requested)) => {
            observed.requested = requested.requested;
            Some(observed)
        }
        (observed, requested) => observed.or(requested),
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ToolData {
    #[serde(rename_all = "camelCase")]
    Terminal {
        terminal_command_state: Option<TerminalState>,
    },
    #[serde(rename_all = "camelCase")]
    Subagent {
        started_at: Option<i64>,
        duration: Option<i64>,
        is_active: Option<bool>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalState {
    duration: Option<i64>,
    exit_code: Option<i64>,
}

pub fn execution(value: Option<&serde_json::Value>) -> Option<Execution> {
    // Tool-specific payload remains canonical opaque JSON. Read only the
    // measured fields of the two kinds whose units the upstream schema defines.
    match serde_json::from_value::<ToolData>(value?.clone()).ok()? {
        ToolData::Terminal {
            terminal_command_state: Some(state),
        } => {
            let status = state
                .exit_code
                .map(|code| if code == 0 { "completed" } else { "failed" }.to_owned());
            Execution::provider(
                status,
                state.duration.and_then(|value| u64::try_from(value).ok()),
            )
            .present()
        }
        ToolData::Subagent {
            started_at,
            duration,
            is_active,
        } => {
            let status =
                is_active.map(|active| if active { "running" } else { "completed" }.to_owned());
            let mut execution =
                Execution::provider(status, duration.and_then(|value| u64::try_from(value).ok()));
            execution.started_at_ms = started_at.filter(|value| *value >= 0);
            execution.present()
        }
        _ => None,
    }
}
