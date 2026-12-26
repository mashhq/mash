//! The dashboard's console: the MCP tools as an agent sees them, over an
//! in-process connection, limited to the ones that only read.
//!
//! The contract lives here, with the application library, so the dashboard
//! and the MCP server agree on it without depending on each other: the MCP
//! server supplies the implementation, the dashboard holds only this trait.

use futures_util::future::BoxFuture;
use mash_model::AppError;

/// What the server publishes about itself: the same listing an agent reads.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Catalogue {
    build_revision: &'static str,
    contract_fingerprint: String,
    tools: Vec<rmcp::model::Tool>,
}

impl Catalogue {
    pub fn new(
        build_revision: &'static str,
        contract_fingerprint: String,
        tools: Vec<rmcp::model::Tool>,
    ) -> Self {
        Self {
            build_revision,
            contract_fingerprint,
            tools,
        }
    }

    /// The build this catalogue describes.
    pub fn build_revision(&self) -> &'static str {
        self.build_revision
    }

    /// The fingerprint of the tool contract this listing was taken from.
    pub fn contract_fingerprint(&self) -> &str {
        &self.contract_fingerprint
    }

    /// Every tool an agent sees, sorted by name.
    pub fn tools(&self) -> &[rmcp::model::Tool] {
        &self.tools
    }
}

/// A tool's answer as an agent receives it: the structured reply and the text
/// beside it. `failed` covers tool errors and rejected arguments alike.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Answer {
    failed: bool,
    reply: Option<serde_json::Value>,
    text: String,
}

impl Answer {
    pub fn new(failed: bool, reply: Option<serde_json::Value>, text: String) -> Self {
        Self {
            failed,
            reply,
            text,
        }
    }

    /// Whether the tool failed or turned its arguments down.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// The structured reply, when the tool gave one.
    pub fn reply(&self) -> Option<&serde_json::Value> {
        self.reply.as_ref()
    }
}

/// A read-only view of the tool surface: the catalogue, and calls to the
/// tools that only read.
pub trait Console: Send + Sync {
    /// What the server publishes about itself: the same listing an agent reads.
    fn catalogue(&self) -> Result<Catalogue, AppError>;

    /// Calls one tool exactly as a connected agent would. Tools not marked
    /// read-only are refused here, whatever the caller sends.
    ///
    /// Boxed so that the implementation is compiled where it lives and not
    /// again in the dashboard, which is where this future is polled.
    fn call<'a>(
        &'a self,
        name: &'a str,
        arguments: serde_json::Map<String, serde_json::Value>,
    ) -> BoxFuture<'a, Result<Answer, AppError>>;
}

/// A console double for tests of console consumers: a fixed catalogue
/// holding one read-only `search` tool, a `help` call that answers, and any
/// other call refused as not read-only — the real console's contract shape,
/// with no server behind it.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Default)]
pub struct StubConsole;

#[cfg(any(test, feature = "test-support"))]
impl StubConsole {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Console for StubConsole {
    fn catalogue(&self) -> Result<Catalogue, AppError> {
        let search = serde_json::from_value(serde_json::json!({
            "name": "search",
            "description": "Search the saved chats.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true},
        }))
        .expect("the stub tool is a valid tool");
        Ok(Catalogue::new("test", "0".repeat(64), vec![search]))
    }

    fn call<'a>(
        &'a self,
        name: &'a str,
        _arguments: serde_json::Map<String, serde_json::Value>,
    ) -> BoxFuture<'a, Result<Answer, AppError>> {
        use futures_util::FutureExt;
        async move {
            Ok(match name {
                "help" => Answer::new(
                    false,
                    Some(serde_json::json!({"stub": true})),
                    "The stub console answers help.".to_owned(),
                ),
                _ => Answer::new(
                    true,
                    Some(serde_json::json!({"error": {
                        "kind": "not-read-only",
                        "message": "This tool changes data, so it can only be run by an agent or from the command line.",
                        "retryable": false,
                    }})),
                    "This tool changes data, so it can only be run by an agent or from the command line.".to_owned(),
                ),
            })
        }
        .boxed()
    }
}
