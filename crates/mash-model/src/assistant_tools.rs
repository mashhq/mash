//! Read-only tool declarations shared by Mashy requests and configuration.
use crate::{AppError, redaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_TOOLS: usize = 6;
const MAX_SETS: usize = 32;
const MAX_SCHEMA_BYTES: usize = 4_096;
const MAX_DESCRIPTION_BYTES: usize = 600;

pub type ToolSets = BTreeMap<String, Vec<CallerTool>>;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CallerTool {
    pub name: String,
    pub description: String,
    /// An object JSON Schema. The caller validates arguments before execution.
    pub input_schema: Value,
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        && !redaction::credentials(name)
}

pub fn validate_tools(tools: &[CallerTool]) -> Result<(), AppError> {
    if tools.len() > MAX_TOOLS {
        return Err(AppError::usage("too many Mashy caller tools"));
    }
    let mut names = BTreeSet::new();
    for tool in tools {
        let schema = tool.input_schema.to_string();
        if !valid_name(&tool.name)
            || !names.insert(&tool.name)
            || tool.description.trim().is_empty()
            || tool.description.len() > MAX_DESCRIPTION_BYTES
            || tool.input_schema.get("type").and_then(Value::as_str) != Some("object")
            || schema.len() > MAX_SCHEMA_BYTES
        {
            return Err(AppError::usage(
                "caller tools need distinct names, bounded descriptions and object input schemas",
            ));
        }
        // A redacted schema could change permitted values. Refuse the definition.
        if redaction::credentials(&schema)
            || redaction::private(&schema) != schema
            || redaction::credentials(&tool.description)
            || redaction::private(&tool.description) != tool.description
        {
            return Err(AppError::usage(
                "remove private text and credentials from caller tool definitions",
            ));
        }
    }
    Ok(())
}

pub fn validate_sets(sets: &ToolSets) -> Result<(), AppError> {
    if sets.len() > MAX_SETS {
        return Err(AppError::configuration(
            "too many registered Mashy tool sets",
        ));
    }
    for (name, tools) in sets {
        if !valid_name(name) || tools.is_empty() {
            return Err(AppError::configuration(
                "a registered Mashy tool set needs a valid name and at least one tool",
            ));
        }
        validate_tools(tools).map_err(|error| {
            AppError::configuration(format!("Mashy tool set {name}: {}", error.error.message))
        })?;
    }
    Ok(())
}
