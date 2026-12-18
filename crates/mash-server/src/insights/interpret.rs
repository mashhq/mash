//! Run each consented interpretation at the service that owns the history and model key.
mod model;
mod selection;
#[cfg(test)]
mod tests;

use super::source;
use crate::{ApiError, App, Identity, usage::Asking, window::Client};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};
use mash_protocol::{
    analytics::{self, RevisionQuery, Selection, SourceQuery, Text},
    insights::interpret::{Filters, Interpretation, Kind, Request, Response, Source},
};

pub(crate) async fn handle(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<Client>>,
    asking: Asking,
    input: Result<Json<Request>, JsonRejection>,
) -> Result<Json<Response>, ApiError> {
    let request = crate::json(input)?;
    request.validate()?;
    let service = app.assistant.service(&identity.group_id)?;
    let filters = &request.filters;
    let nodes = specified(&filters.nodes);
    let (selected, source_revision, sources) = if request.kind == Kind::Sql {
        let revision = app
            .store
            .history()
            .analytics_revision(
                &identity,
                &crate::analytics::nodes(&app, &identity),
                &RevisionQuery {
                    nodes: nodes.clone(),
                },
            )
            .await?;
        (
            selection::Selection {
                messages: Vec::new(),
                matched: 0,
                truncated: false,
            },
            revision.source_revision,
            Vec::new(),
        )
    } else {
        read_dialogue(
            &app,
            &identity,
            client.as_deref(),
            asking,
            nodes.clone(),
            filters,
        )
        .await?
    };

    let schema = (request.kind == Kind::Sql).then(analytics::schema);
    let model = service.config.model.clone();
    let mut interpretation = if selected.messages.is_empty() && schema.is_none() {
        Interpretation {
            sql: None,
            groups: Vec::new(),
        }
    } else {
        model::interpret(
            app.clone(),
            identity.clone(),
            service,
            &request,
            schema.as_ref(),
            &selected,
        )
        .await?
    };
    selection::validate(&mut interpretation, request.kind, &selected)?;
    source::current(&app, &identity, nodes, &source_revision).await?;
    Ok(Json(Response {
        kind: request.kind,
        model,
        source_revision,
        sources,
        analyzed_messages: selected.messages.len(),
        matched_messages: selected.matched,
        truncated: selected.truncated,
        sql: interpretation.sql,
        groups: interpretation.groups,
    }))
}

async fn read_dialogue(
    app: &App,
    identity: &Identity,
    client: Option<&Client>,
    asking: Asking,
    nodes: Option<Vec<String>>,
    filters: &Filters,
) -> Result<(selection::Selection, String, Vec<Source>), ApiError> {
    let admission = app
        .insights_capacity
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            mash_model::AppError::configuration(
                "Insights is busy. Wait for the current analysis to finish.",
            )
        })?;
    let data = source::read(
        app,
        identity,
        client,
        asking,
        &SourceQuery {
            nodes,
            selection: Some(Selection {
                text: Some(Text::Dialogue),
                start: filters.from,
                end: filters.to,
                projects: specified(&filters.projects),
                agents: specified(&filters.agents),
                exporters: specified(&filters.exporters),
                ..Default::default()
            }),
        },
    )
    .await?;
    let filters = filters.clone();
    tokio::task::spawn_blocking(move || {
        let _admission = admission;
        let selected = selection::select(&data, &filters);
        let sources = data
            .sources
            .into_iter()
            .map(|source| Source {
                id: source.id,
                node: source.node,
            })
            .collect();
        (selected, data.source_revision, sources)
    })
    .await
    .map_err(|_| mash_model::AppError::internal("select interpretation dialogue").into())
}

fn specified<T: Clone>(values: &[T]) -> Option<Vec<T>> {
    (!values.is_empty()).then(|| values.to_vec())
}
