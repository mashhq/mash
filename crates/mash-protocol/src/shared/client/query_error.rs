//! Preserve only recognized, content-free service error guidance.
use crate::{AppError, ErrorKind};

const MAX_BYTES: usize = 16 * 1024;

/// What a failed response said that this client acts on.
#[derive(Default)]
pub(super) struct Recognized {
    /// Content-free guidance rebuilt locally from a recognized error.
    pub(super) guidance: Option<AppError>,
    /// The Mash service itself answered 503 with a retryable error of its
    /// own: its mutation capacity, wait queue or database connections were
    /// taken. A bare 503, such as a proxy's for a service that is down, is
    /// not this. It decides only whether to wait, never what was committed.
    pub(super) busy: bool,
    /// A searched node does not have compatible, certified dense views.
    pub(super) search_index_stale: bool,
    /// The service's history database cancelled a statement at its time
    /// limit (SQLSTATE 57014): the service is up and its capacity free, but
    /// one statement, or a wait for this machine's lock, ran too long.
    pub(super) timed_out: bool,
    /// A record change's evidence item the service could not verify,
    /// rebuilt from the refusal's own recognized form.
    pub(super) citation: Option<AppError>,
    /// A record change the service refused in one of the exact,
    /// content-free forms `records::REFUSALS` lists.
    pub(super) record: Option<AppError>,
}

pub(super) async fn recognize(response: &mut reqwest::Response) -> Result<Recognized, AppError> {
    if response.status().is_success() || response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Ok(Recognized::default());
    }
    let unavailable = response.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE;
    let Some(error) = read(response).await else {
        return Ok(Recognized::default());
    };
    let busy = unavailable
        && error.error.retryable
        && matches!(
            error.error.kind,
            ErrorKind::SharedIndex | ErrorKind::Database
        );
    let timed_out = unavailable
        && error.error.kind == ErrorKind::Database
        && error.error.message.contains("(SQLSTATE 57014)");
    let search_index_stale = unavailable
        && error.error.kind == ErrorKind::SharedIndex
        && error.error.message == super::protocol::SEARCH_INDEX_STALE;
    let citation = crate::records::citation::Refusal::read(&error)
        .map(crate::records::citation::Refusal::error);
    let record = (error.error.kind == ErrorKind::Usage)
        .then(|| {
            crate::records::REFUSALS
                .into_iter()
                .find(|refusal| *refusal == error.error.message)
        })
        .flatten()
        .map(AppError::usage);
    match guidance(&error) {
        Some(error) if error.error.kind == ErrorKind::SchemaIncompatible => Err(error),
        guidance => Ok(Recognized {
            guidance,
            busy,
            search_index_stale,
            timed_out,
            citation,
            record,
        }),
    }
}

async fn read(response: &mut reqwest::Response) -> Option<AppError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_BYTES - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).ok()
}

fn guidance(error: &AppError) -> Option<AppError> {
    if error.error.kind == ErrorKind::SchemaIncompatible {
        return Some(AppError::new(
            5,
            ErrorKind::SchemaIncompatible,
            "Mash and the service use incompatible schemas. Upgrade Mash and the service, then retry; running Mash MCP sessions use the upgraded Mash from their next call.",
            false,
        ));
    }
    if error.error.kind != ErrorKind::Usage {
        return None;
    }
    // Reconstruct locally: never forward arbitrary response text, database
    // details, actions or retry policy from a server or intervening proxy.
    let message = match error.error.message.as_str() {
        crate::shared::EXACT_SEARCH_BUDGET_ERROR => crate::shared::EXACT_SEARCH_BUDGET_ERROR,
        // Installed servers may still use the previous, content-free wording.
        "exact query exceeded the shared search budget; narrow the query or metadata filters" => {
            crate::shared::EXACT_SEARCH_BUDGET_ERROR
        }
        "shared exact candidate budget reached (10000); narrow the query or metadata filters" => {
            "shared exact candidate budget reached (10000); narrow the query or metadata filters"
        }
        "query exceeded its time budget" => {
            "shared query exceeded its time budget; narrow the query or choose a smaller node"
        }
        "node is not in this group" => "shared query named a node outside this group",
        "query may only read; ATTACH and pragma are not allowed" => {
            "shared query may only read; ATTACH and pragma are not allowed"
        }
        "this target cannot group by role or chat" => {
            "shared query cannot group this target by role or chat"
        }
        "lexical matching vocabulary budget exceeded; narrow filters or use match_mode=strict" => {
            "lexical matching vocabulary budget exceeded; narrow filters or use match_mode=strict"
        }
        _ => return None,
    };
    Some(AppError::usage(message))
}
