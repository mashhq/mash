//! Provider-recorded model attribution and execution measurements.
use serde::{Deserialize, Serialize};

use crate::AppError;

/// A response's reported model and the model requested for its enclosing turn.
/// Providers may route a request to another model. Missing identities stay absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelAttribution {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested: Option<String>,
}

impl ModelAttribution {
    pub fn observed(value: Option<&str>) -> Option<Self> {
        Some(Self {
            observed: Some(identity(value)?),
            requested: None,
        })
    }

    pub fn requested(value: Option<&str>) -> Option<Self> {
        Some(Self {
            observed: None,
            requested: Some(identity(value)?),
        })
    }

    pub(super) fn validate(&self) -> Result<(), AppError> {
        if (self.observed.is_none() && self.requested.is_none())
            || !self
                .observed
                .iter()
                .chain(self.requested.iter())
                .all(|value| valid_label(value))
        {
            return Err(AppError::usage("invalid model attribution"));
        }
        Ok(())
    }

    pub(super) fn retained_size(&self) -> usize {
        self.observed
            .iter()
            .chain(self.requested.iter())
            .map(String::capacity)
            .sum()
    }

    pub(super) fn map_strings(&mut self, map: impl Fn(&str) -> String) {
        for value in self.observed.iter_mut().chain(self.requested.iter_mut()) {
            *value = map(value);
        }
    }
}

fn identity(value: Option<&str>) -> Option<String> {
    value
        .filter(|value| valid_label(value) && *value != "<synthetic>")
        .map(str::to_owned)
}

fn valid_label(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= super::MAX_LABEL_BYTES
        && !value.contains(char::is_control)
}

/// Where a duration comes from. `Provider` and `ExecutionBoundaries` are the
/// agent's own execution measurements and never use message chronology.
/// `MessageBoundaries` is Mash's estimate from the timestamps of the message
/// that made the call and the message carrying its result. It belongs to a
/// derived tool row only and is never valid in a recorded `Execution`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DurationSource {
    Provider,
    ExecutionBoundaries,
    MessageBoundaries,
}

/// Known lifecycle states with unrecognized provider states retained verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(from = "String", into = "String")]
pub enum ExecutionStatus {
    Completed,
    Failed,
    Error,
    InProgress,
    Running,
    Pending,
    Other(String),
}

impl From<String> for ExecutionStatus {
    fn from(value: String) -> Self {
        match value.as_str() {
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "error" => Self::Error,
            "inProgress" => Self::InProgress,
            "running" => Self::Running,
            "pending" => Self::Pending,
            _ => Self::Other(value),
        }
    }
}

impl ExecutionStatus {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Error => "error",
            Self::InProgress => "inProgress",
            Self::Running => "running",
            Self::Pending => "pending",
            Self::Other(value) => value,
        }
    }
}

impl From<ExecutionStatus> for String {
    fn from(value: ExecutionStatus) -> Self {
        value.as_str().to_owned()
    }
}

/// The provider's execution fields for this invocation. Millisecond precision
/// is retained independently of the message's display timestamp.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Execution {
    /// Native status vocabulary, retained verbatim for forward compatibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ExecutionStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_source: Option<DurationSource>,
}

impl Execution {
    /// Explicit timestamps describe tool execution, never a request/result gap.
    pub fn boundaries(status: Option<String>, start: Option<i64>, end: Option<i64>) -> Self {
        let started_at_ms = start.filter(|time| *time >= 0);
        let completed_at_ms = end.filter(|time| *time >= 0);
        let duration_ms = started_at_ms
            .zip(completed_at_ms)
            .and_then(|(start, end)| end.checked_sub(start))
            .and_then(|duration| u64::try_from(duration).ok());
        Self {
            status: status.map(ExecutionStatus::from),
            started_at_ms,
            completed_at_ms,
            duration_ms,
            duration_source: duration_ms.map(|_| DurationSource::ExecutionBoundaries),
        }
    }

    pub fn provider(status: Option<String>, duration_ms: Option<u64>) -> Self {
        Self {
            status: status.map(ExecutionStatus::from),
            duration_ms,
            duration_source: duration_ms.map(|_| DurationSource::Provider),
            ..Self::default()
        }
    }

    pub fn present(self) -> Option<Self> {
        (self != Self::default()).then_some(self)
    }

    pub(super) fn validate(&self) -> Result<(), AppError> {
        if self
            .status
            .as_ref()
            .is_some_and(|value| !valid_label(value.as_str()))
            || self.duration_ms.is_some() != self.duration_source.is_some()
            || self.duration_source == Some(DurationSource::MessageBoundaries)
            || self
                .started_at_ms
                .into_iter()
                .chain(self.completed_at_ms)
                .any(|time| time < 0)
            || self
                .duration_ms
                .is_some_and(|duration| i64::try_from(duration).is_err())
        {
            return Err(AppError::usage("invalid tool execution measurement"));
        }
        if self.duration_source == Some(DurationSource::ExecutionBoundaries)
            && self
                .started_at_ms
                .zip(self.completed_at_ms)
                .and_then(|(start, end)| end.checked_sub(start))
                .and_then(|duration| u64::try_from(duration).ok())
                != self.duration_ms
        {
            return Err(AppError::usage("inconsistent tool execution boundaries"));
        }
        Ok(())
    }

    pub(super) fn retained_size(&self) -> usize {
        std::mem::size_of::<Self>()
            + self
                .status
                .as_ref()
                .map_or(0, |status| status.as_str().len())
    }

    pub(super) fn map_strings(&mut self, map: impl Fn(&str) -> String) {
        if let Some(status) = &mut self.status {
            *status = map(status.as_str()).into();
        }
    }
}
