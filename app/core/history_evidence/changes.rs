use super::{Chat, Limits, Lookup, LookupView, Query, QueryScope, Response, Scalar};
use super::{clip, provenance, resolve_chat, text};
use crate::{AppError, config::ResolvedConfig};
use mash_model::references::{Filter, Kind, Relation};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SQL: &str = include_str!("changes.sql");
const MONTH_MS: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    /// Copy lookup.view from a decision or another message.
    pub anchor: LookupView,
    /// Search this project across authorized machines for the given artifact.
    /// Without a project, read only the anchor's chat.
    pub project: Option<String>,
    /// A specific file, issue, pull request or commit. Required with a project.
    pub artifact: Option<Artifact>,
    /// Exclusive UTC epoch milliseconds. A project defaults to 30 days after the anchor.
    pub before_ms: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub kind: Kind,
    /// Relative file path, GitHub URL or owner/repo#number, or 7–40 character commit SHA.
    pub key: String,
}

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

impl Trace {
    fn artifact_filter(&self) -> Result<Option<Filter>, AppError> {
        if self.anchor.id.trim().is_empty()
            || self.anchor.shared.trim().is_empty()
            || self.anchor.id.len() > 4096
            || self
                .project
                .as_ref()
                .is_some_and(|p| p.trim().is_empty() || self.artifact.is_none())
        {
            return Err(AppError::usage(
                "Choose a message and its machine, and name an artifact for a project-wide trace.",
            ));
        }
        self.artifact
            .as_ref()
            .map(|artifact| Filter::new(artifact.kind, &artifact.key))
            .transpose()
    }

    fn query(
        &self,
        chat: &Chat,
        at: Option<i64>,
        filter: Option<Filter>,
    ) -> Result<Query, AppError> {
        let project = self.project.is_some();
        if self.before_ms.is_some() && at.is_none() {
            return Err(AppError::usage(
                "Choose a dated message when setting a time cutoff.",
            ));
        }
        let end = if project {
            let at = at.ok_or_else(|| {
                AppError::usage("Choose a dated message for a project-wide trace.")
            })?;
            Some(self.before_ms.unwrap_or(at.saturating_add(MONTH_MS)))
        } else {
            self.before_ms
        };
        if at.zip(end).is_some_and(|(at, end)| at >= end) {
            return Err(AppError::usage(
                "The end of the trace must be after the anchor.",
            ));
        }
        let scope = QueryScope {
            projects: self.project.clone().map(|p| vec![p]),
            start: at.filter(|_| project),
            end,
            ..QueryScope::default()
        };
        scope.validate()?;
        let parameters = BTreeMap::from([
            ("node".into(), Scalar::Text(chat.node.clone())),
            ("chat".into(), Scalar::Text(chat.chat_id.clone())),
            ("anchor".into(), Scalar::Text(self.anchor.id.clone())),
            ("project".into(), Scalar::Boolean(project)),
            ("anchor_ms".into(), Scalar::Integer(at.unwrap_or_default())),
            (
                "kind".into(),
                Scalar::Text(filter.as_ref().map_or("", |f| f.kind.as_str()).into()),
            ),
            (
                "key".into(),
                Scalar::Text(filter.map_or_else(String::new, |f| f.key)),
            ),
        ]);
        Ok(Query {
            nodes: (!project).then(|| vec![chat.node.clone()]),
            selection: Some(scope),
            sql: SQL.to_owned(),
            parameters,
            limits: Limits {
                max_rows: 24,
                max_bytes: 64_000,
                timeout_ms: 8_000,
            },
        })
    }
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
pub(super) fn statement() -> Query {
    let input = Trace {
        anchor: LookupView {
            id: "anchor".into(),
            shared: "node".into(),
        },
        project: Some("example/repo".into()),
        artifact: Some(Artifact {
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
