use super::{DecisionHistory, Lookup, LookupView, Response};
use super::{clip, provenance, resolve_chat, text};
use crate::{AppError, config::ResolvedConfig};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Decision {
    basis: Basis,
    statement: String,
    rationale: Option<String>,
    quote: Option<String>,
    subject: Option<String>,
    decided_by: Option<String>,
    state: Option<String>,
    review: Option<String>,
    conflicted: Option<bool>,
    effective_at: Option<String>,
    ended_at: Option<String>,
    recorded_at: String,
    cited_at: String,
    record_id: Option<String>,
    chat_id: String,
    lookup: Lookup,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Basis {
    SavedDecision,
    RecordedChoice,
}

pub(super) async fn run(
    configuration: &ResolvedConfig,
    input: DecisionHistory,
) -> Result<Response, AppError> {
    let mut query = input.query(jiff::Timestamp::now().as_millisecond())?;
    let server = super::super::required_shared(configuration)?;
    if let Some(chat) = input.chat {
        let exact = resolve_chat(server, chat).await?;
        if let Some(scope) = &mut query.selection {
            scope.chats = Some(vec![exact]);
        }
    }
    let result = crate::shared::client::analytics::query(server, &query).await?;
    let policy = configuration.redaction.output();
    let decisions = result
        .rows
        .iter()
        .map(|row| {
            let raw = |name| text(&result, row, name);
            let malformed = || AppError::internal("decision history row lacks evidence");
            let field = |name| raw(name).ok_or_else(malformed);
            let shown = |name| raw(name).map(|value| clip(&policy.text(&value), 850));
            Ok(Decision {
                basis: if raw("record_id").is_some() {
                    Basis::SavedDecision
                } else {
                    Basis::RecordedChoice
                },
                statement: shown("statement").ok_or_else(malformed)?,
                rationale: shown("rationale"),
                quote: shown("quote"),
                subject: shown("subject"),
                decided_by: shown("decided_by"),
                state: shown("state"),
                review: shown("review"),
                conflicted: raw("conflicted").and_then(|value| value.parse().ok()),
                effective_at: raw("effective_at"),
                ended_at: raw("ended_at"),
                recorded_at: field("recorded_at")?,
                cited_at: field("cited_at")?,
                record_id: raw("record_id"),
                chat_id: field("chat_id")?,
                lookup: Lookup {
                    view: LookupView {
                        id: field("message_id")?,
                        shared: field("node")?,
                    },
                },
            })
        })
        .collect::<Result<_, AppError>>()?;
    Ok(Response::Decisions {
        decisions,
        provenance: provenance(query, result),
    })
}

#[cfg(test)]
pub(super) fn statement() -> crate::analytics::Query {
    DecisionHistory {
        project: Some("example/repo".into()),
        chat: None,
        nodes: None,
        subject: Some("selected approach".into()),
        after_ms: None,
        before_ms: Some(50_000),
    }
    .query(50_001)
    .unwrap()
}
