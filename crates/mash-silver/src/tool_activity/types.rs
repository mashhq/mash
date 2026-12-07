//! Canonical tool invocations and the observations supporting each measurement.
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
    /// The agent recorded the runtime itself.
    Measured,
    /// Estimated from the call's and the result's message timestamps.
    Derived,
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

    /// Estimate what the agent did not record from message timestamps: the
    /// start from the message that made the call, and a duration from there to
    /// the message carrying the result. A recorded runtime is never replaced,
    /// and a row with any recorded execution time keeps exactly those times.
    /// Equal timestamps are how adapters stamp one provider record split into
    /// several messages, so they say nothing about the runtime.
    pub(super) fn estimate(&mut self, called_at: Option<i64>, returned_at: Option<i64>) {
        if self.started_at.is_some() || self.completed_at.is_some() {
            return;
        }
        let Some(start) = called_at.filter(|time| *time >= 0) else {
            return;
        };
        self.started_at = Some(start);
        if self.duration_ms.is_some() || self.pairing_status != PairingStatus::Paired {
            return;
        }
        let Some(duration) = returned_at
            .filter(|end| *end > start)
            .and_then(|end| u64::try_from(end - start).ok())
        else {
            return;
        };
        self.completed_at = returned_at;
        self.duration_ms = Some(duration);
        self.duration_source = Some(crate::tools::DurationSource::MessageBoundaries);
        self.duration_message_id.clone_from(&self.result_message_id);
        self.duration_status = DurationStatus::Derived;
    }
}
