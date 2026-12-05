//! Typed model attribution and tool execution publication records.
use prost::Message;

#[derive(Clone, PartialEq, Message)]
pub struct ToolActivity {
    #[prost(message, optional, tag = "3")]
    pub model: Option<ModelAttribution>,
    #[prost(message, repeated, tag = "1")]
    pub calls: Vec<ToolCall>,
    #[prost(message, repeated, tag = "2")]
    pub results: Vec<ToolResult>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ToolCall {
    #[prost(message, optional, tag = "4")]
    pub execution: Option<Execution>,
    #[prost(string, optional, tag = "1")]
    pub name: Option<String>,
    #[prost(string, optional, tag = "2")]
    pub call_id: Option<String>,
    /// Opaque provider JSON, not a generic model for known protocol fields.
    #[prost(string, optional, tag = "3")]
    pub input_json: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ToolResult {
    #[prost(message, optional, tag = "3")]
    pub execution: Option<Execution>,
    #[prost(string, optional, tag = "1")]
    pub call_id: Option<String>,
    #[prost(bool, optional, tag = "2")]
    pub is_error: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ModelAttribution {
    #[prost(string, optional, tag = "1")]
    pub observed: Option<String>,
    #[prost(string, optional, tag = "2")]
    pub requested: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Execution {
    #[prost(string, optional, tag = "1")]
    pub status: Option<String>,
    #[prost(uint64, optional, tag = "2")]
    pub duration_ms: Option<u64>,
    #[prost(int64, optional, tag = "3")]
    pub started_at_ms: Option<i64>,
    #[prost(int64, optional, tag = "4")]
    pub completed_at_ms: Option<i64>,
    /// 0 is absent, 1 is provider duration, 2 is execution boundaries.
    #[prost(uint32, tag = "5")]
    pub duration_source: u32,
}

impl From<&crate::tools::ModelAttribution> for ModelAttribution {
    fn from(value: &crate::tools::ModelAttribution) -> Self {
        Self {
            observed: value.observed.clone(),
            requested: value.requested.clone(),
        }
    }
}

impl From<ModelAttribution> for crate::tools::ModelAttribution {
    fn from(value: ModelAttribution) -> Self {
        Self {
            observed: value.observed,
            requested: value.requested,
        }
    }
}

impl From<&crate::tools::Execution> for Execution {
    fn from(value: &crate::tools::Execution) -> Self {
        Self {
            status: value
                .status
                .as_ref()
                .map(|status| status.as_str().to_owned()),
            duration_ms: value.duration_ms,
            started_at_ms: value.started_at_ms,
            completed_at_ms: value.completed_at_ms,
            duration_source: match value.duration_source {
                None => 0,
                Some(crate::tools::DurationSource::Provider) => 1,
                Some(crate::tools::DurationSource::ExecutionBoundaries) => 2,
            },
        }
    }
}

impl TryFrom<Execution> for crate::tools::Execution {
    type Error = crate::AppError;
    fn try_from(value: Execution) -> Result<Self, Self::Error> {
        Ok(Self {
            status: value.status.map(crate::tools::ExecutionStatus::from),
            duration_ms: value.duration_ms,
            started_at_ms: value.started_at_ms,
            completed_at_ms: value.completed_at_ms,
            duration_source: match value.duration_source {
                0 => None,
                1 => Some(crate::tools::DurationSource::Provider),
                2 => Some(crate::tools::DurationSource::ExecutionBoundaries),
                _ => return Err(super::invalid("unsupported tool duration source")),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_and_execution_metadata_survive_protobuf_roundtrip() {
        let mut activity = crate::tools::Activity::call(Some("shell"), Some("call"), None);
        activity.model = Some(crate::tools::ModelAttribution {
            observed: Some("actual-model".into()),
            requested: Some("auto".into()),
        });
        activity.tool_calls[0].execution = Some(crate::tools::Execution::provider(
            Some("completed".into()),
            Some(0),
        ));
        let mut result = crate::tools::Activity::result(Some("call"), Some(false));
        result.tool_results[0].execution = Some(crate::tools::Execution::boundaries(
            Some("completed".into()),
            Some(10),
            Some(25),
        ));
        activity.extend(result);
        let bytes = ToolActivity::try_from(&activity).unwrap().encode_to_vec();
        let decoded =
            crate::tools::Activity::try_from(ToolActivity::decode(bytes.as_slice()).unwrap())
                .unwrap();
        assert_eq!(decoded, activity);
        decoded.validate().unwrap();
        let mut invalid = Execution::from(decoded.tool_calls[0].execution.as_ref().unwrap());
        invalid.duration_source = 99;
        assert!(crate::tools::Execution::try_from(invalid).is_err());
    }
}
