//! Logical tool invocations and the observations that support each measurement.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolCall {
    pub source_id: String,
    pub id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
    pub call_id: Option<String>,
    pub tool_name: Option<String>,
    pub tool_kind: Option<String>,
    pub call_message_id: Option<String>,
    pub result_message_id: Option<String>,
    pub status: Option<String>,
    pub duration_ms: Option<u64>,
    pub started_at: Option<i64>,
    pub completed_at: Option<i64>,
    pub duration_source: Option<crate::tools::DurationSource>,
    pub duration_message_id: Option<String>,
    pub pairing_status: PairingStatus,
    pub duration_status: DurationStatus,
    /// Endpoint observations permit exact recomputation after further scoping.
    pub call_execution: Option<crate::tools::Execution>,
    pub result_execution: Option<crate::tools::Execution>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PairingStatus {
    Paired,
    CallOnly,
    ResultOnly,
    Ambiguous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DurationStatus {
    Measured,
    Missing,
    Ambiguous,
}

impl ToolCall {
    pub(super) fn measure(&mut self) {
        let call = self.call_execution.as_ref();
        let result = self.result_execution.as_ref();
        let selected = result
            .filter(|value| value.duration_ms.is_some())
            .map(|value| (value, self.result_message_id.as_ref()))
            .or_else(|| {
                call.filter(|value| value.duration_ms.is_some())
                    .map(|value| (value, self.call_message_id.as_ref()))
            })
            .or_else(|| result.map(|value| (value, self.result_message_id.as_ref())))
            .or_else(|| call.map(|value| (value, self.call_message_id.as_ref())));
        if let Some((execution, message)) = selected {
            self.status = execution
                .status
                .as_ref()
                .map(|status| status.as_str().to_owned());
            self.started_at = execution.started_at_ms;
            self.completed_at = execution.completed_at_ms;
            if self.pairing_status != PairingStatus::Ambiguous {
                self.duration_ms = execution.duration_ms;
                self.duration_source = execution.duration_source;
                self.duration_message_id = execution.duration_ms.and(message.cloned());
            }
        }
        self.duration_status = if self.pairing_status == PairingStatus::Ambiguous {
            DurationStatus::Ambiguous
        } else if self.duration_ms.is_some() {
            DurationStatus::Measured
        } else {
            DurationStatus::Missing
        };
    }
}
