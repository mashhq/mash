use super::{Chat, Lookup, LookupView, Response, Trace};
use super::{clip, provenance, resolve_chat, text};
use crate::{AppError, config::ResolvedConfig};
use mash_model::references::{Kind, Relation};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Change {
    kind: Kind,
    key: String,
    repository: Option<String>,
    relation: Relation,
    chat_id: String,
    at: Option<String>,
    same_chat: bool,
    lookup: Lookup,
}

pub(super) async fn run(
    configuration: &ResolvedConfig,
    input: Trace,
) -> Result<Response, AppError> {
    let filter = input.artifact_filter()?;
    let server = super::super::required_shared(configuration)?;
    let anchor = &input.anchor;
    let window = crate::shared::client::view(server, &anchor.shared, &anchor.id, 0).await?;
    let message = window
        .messages
        .iter()
        .find(|message| message.id == anchor.id)
        .ok_or_else(|| AppError::usage("Copy lookup.view for a message, rather than a chat."))?;
    let chat = Chat {
        chat_id: window
            .chat
            .ok_or_else(|| AppError::not_found("The anchor has no available chat."))?
            .chat_id,
        node: anchor.shared.clone(),
    };
    let mut query = input.query(&chat, message.created_at, filter)?;
    if input.project.is_none() {
        let exact = resolve_chat(server, chat).await?;
        if let Some(scope) = &mut query.selection {
            scope.chats = Some(vec![exact]);
        }
    }
    let result = crate::shared::client::analytics::query(server, &query).await?;
    if result
        .rows
        .first()
        .is_some_and(|row| text(&result, row, "kind").is_none())
    {
        return Err(AppError::not_found(
            "The anchor is outside the selected history or changed during the trace.",
        ));
    }
    let output = configuration.redaction.output();
    let changes = result
        .rows
        .iter()
        .map(|row| {
            let invalid =
                || AppError::internal("change trace row lacks its typed reference or citation");
            let raw = |name| text(&result, row, name);
            let field = |name| raw(name).ok_or_else(invalid);
            let shown = |name| field(name).map(|value| clip(&output.text(&value), 600));
            let kind = [Kind::PullRequest, Kind::Issue, Kind::Commit, Kind::File]
                .into_iter()
                .find(|kind| raw("kind").as_deref() == Some(kind.as_str()))
                .ok_or_else(invalid)?;
            let relation = [
                Relation::Made,
                Relation::Edited,
                Relation::Read,
                Relation::Mentioned,
            ]
            .into_iter()
            .find(|relation| raw("relation").as_deref() == Some(relation.as_str()))
            .ok_or_else(invalid)?;
            let id = field("message_id")?;
            let node = field("node")?;
            Ok(Change {
                kind,
                relation,
                key: shown("key")?,
                repository: raw("repository").map(|value| clip(&output.text(&value), 600)),
                chat_id: field("chat_id")?,
                at: raw("at"),
                same_chat: field("same_chat")? == "true",
                lookup: Lookup {
                    view: LookupView { id, shared: node },
                },
            })
        })
        .collect::<Result<_, AppError>>()?;
    Ok(Response::Trace {
        anchor: input.anchor,
        changes,
        provenance: provenance(query, result),
    })
}

#[cfg(test)]
pub(super) fn statement() -> crate::analytics::Query {
    let input = Trace {
        anchor: LookupView {
            id: "anchor".into(),
            shared: "node".into(),
        },
        project: Some("example/repo".into()),
        artifact: Some(super::Artifact {
            kind: Kind::File,
            key: "src/lib.rs".into(),
        }),
        before_ms: None,
    };
    input
        .query(
            &Chat {
                chat_id: "chat".into(),
                node: "node".into(),
            },
            Some(1000),
            input.artifact_filter().unwrap(),
        )
        .unwrap()
}
