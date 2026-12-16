//! One JSON-RPC message as the front sees it: a typed envelope whose
//! parameters, results and errors stay opaque. The front forwards what it
//! does not own unchanged, including fields a newer back end or client adds,
//! so it keeps those payloads as JSON instead of modelling MCP's methods.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The JSON-RPC version every message carries.
const VERSION: &str = "2.0";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct Message {
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
}

/// What a message is, by the fields it has.
pub(super) enum Kind<'a> {
    Request { id: &'a Value, method: &'a str },
    Notification { method: &'a str },
    Response { id: &'a Value },
}

impl Message {
    pub fn kind(&self) -> Option<Kind<'_>> {
        match (&self.id, &self.method) {
            (Some(id), Some(method)) => Some(Kind::Request { id, method }),
            (None, Some(method)) => Some(Kind::Notification { method }),
            (Some(id), None) => Some(Kind::Response { id }),
            (None, None) => None,
        }
    }

    pub fn request(id: Value, method: &str, params: Option<Value>) -> Self {
        Self {
            jsonrpc: VERSION.to_owned(),
            id: Some(id),
            method: Some(method.to_owned()),
            params,
            result: None,
            error: None,
        }
    }

    pub fn notification(method: &str, params: Option<Value>) -> Self {
        Self {
            jsonrpc: VERSION.to_owned(),
            id: None,
            method: Some(method.to_owned()),
            params,
            result: None,
            error: None,
        }
    }

    pub fn answer(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: VERSION.to_owned(),
            id: Some(id),
            method: None,
            params: None,
            result: Some(result),
            error: None,
        }
    }

    /// A JSON-RPC error, with Mash's typed error as its data when there is one.
    pub fn failure(id: Value, code: i64, message: &str, data: Option<Value>) -> Self {
        let mut error = json!({"code": code, "message": message});
        if let Some(data) = data {
            error["data"] = data;
        }
        Self {
            jsonrpc: VERSION.to_owned(),
            id: Some(id),
            method: None,
            params: None,
            result: None,
            error: Some(error),
        }
    }

    pub fn line(&self) -> String {
        // Serializing a struct of strings and JSON values cannot fail.
        let mut line = serde_json::to_string(self).unwrap_or_default();
        line.push('\n');
        line
    }
}

/// JSON-RPC's codes for the errors the front answers itself.
pub(super) const PARSE_ERROR: i64 = -32700;
pub(super) const INVALID_REQUEST: i64 = -32600;
pub(super) const METHOD_NOT_FOUND: i64 = -32601;
pub(super) const INTERNAL_ERROR: i64 = -32603;
