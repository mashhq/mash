//! Explicitly consented, source-grounded model assistance for Insights.
pub(super) mod model;
mod selection;
#[cfg(test)]
mod tests;
mod types;

use crate::{AppError, Dash, config, redaction};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response as HttpResponse},
};
use mash_app::core::insights;
use std::sync::Arc;
use types::{Kind, Request, Response, Source};

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route("/api/insights/interpret", post_with(handle, crate::contract::changes::<Response>(
        "/api/insights/interpret", "Interpret selected canonical dialogue or draft analytical SQL with explicit model consent.",
    )))
}

async fn handle(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Request>, JsonRejection>,
) -> HttpResponse {
    let Ok(Json(request)) = input else {
        return error(AppError::usage(
            "Invalid analytical interpretation request.",
        ));
    };
    match run(&state, request).await {
        Ok(response) => Json(response).into_response(),
        Err(failure) => error(failure),
    }
}

fn error(failure: AppError) -> HttpResponse {
    (StatusCode::BAD_REQUEST, Json(failure)).into_response()
}

async fn run(state: &Dash, request: Request) -> Result<Response, AppError> {
    validate(&request)?;
    let _permit = permit(state)?;
    let (configuration, assistant, token) = assistant(state).await?;
    let nodes = (!request.filters.nodes.is_empty()).then(|| request.filters.nodes.clone());
    let (selected, source_revision, sources) = if request.kind == Kind::Sql {
        (
            selection::Selection {
                messages: Vec::new(),
                matched: 0,
                truncated: false,
            },
            insights::revision(&configuration, nodes.clone()).await?,
            Vec::new(),
        )
    } else {
        let filters = &request.filters;
        let data = insights::source(
            &configuration,
            nodes.clone(),
            Some(mash_app::analytics::Selection {
                text: Some(mash_app::analytics::Text::Dialogue),
                start: filters.from,
                end: filters.to,
                projects: (!filters.projects.is_empty()).then(|| filters.projects.clone()),
                agents: (!filters.agents.is_empty()).then(|| filters.agents.clone()),
                exporters: (!filters.exporters.is_empty()).then(|| filters.exporters.clone()),
                ..Default::default()
            }),
        )
        .await?;
        let selected = selection::select(&data, filters);
        let sources = data
            .sources
            .into_iter()
            .map(|source| Source {
                id: source.id,
                node: source.node,
            })
            .collect();
        (selected, data.source_revision, sources)
    };
    let schema = if request.kind == Kind::Sql {
        let insights::Response::Schema(schema) =
            insights::run(&configuration, insights::Request::Schema).await?
        else {
            return Err(AppError::internal("read analytical schema"));
        };
        Some(schema)
    } else {
        None
    };
    let mut interpretation = if selected.messages.is_empty() && request.kind != Kind::Sql {
        types::Interpretation {
            sql: None,
            groups: Vec::new(),
        }
    } else {
        model::interpret(
            &assistant,
            &token,
            request.kind,
            &redaction::Policy::ON.text(&request.question),
            &request.filters,
            schema.as_ref(),
            &selected,
        )
        .await?
    };
    selection::validate(&mut interpretation, request.kind, &selected)?;
    if insights::revision(&configuration, nodes).await? != source_revision {
        return Err(AppError::new(
            9,
            crate::ErrorKind::SourceChanged,
            "History changed during interpretation. The result was discarded; run it again to use current history.",
            false,
        ));
    }
    Ok(Response {
        kind: request.kind,
        model: assistant.model,
        source_revision,
        sources,
        analyzed_messages: selected.messages.len(),
        matched_messages: selected.matched,
        truncated: selected.truncated,
        sql: interpretation.sql,
        groups: interpretation.groups,
    })
}

/// One of the questions Mashy answers at once, or the reason there is none.
pub(super) fn permit(state: &Dash) -> Result<tokio::sync::SemaphorePermit<'_>, AppError> {
    state.questions.try_acquire().map_err(|_| {
        AppError::configuration("The model is busy. Wait for the current question to finish.")
    })
}

/// The configuration with Mashy's model, as the Mash service offers it, and
/// this machine's credential for the service's gateway, when Mashy is on.
/// The model's key is the service's alone.
pub(crate) async fn assistant(
    state: &Dash,
) -> Result<(config::ResolvedConfig, config::Assistant, String), AppError> {
    let path = state.paths.config.clone();
    let configuration = tokio::task::spawn_blocking(move || config::load(path.as_deref()))
        .await
        .map_err(|_| AppError::internal("load analytical assistant configuration"))??;
    let assistant = mash_app::core::assistant::through_service(&configuration)
        .await?
        .filter(|assistant| assistant.enabled)
        .ok_or_else(|| {
            AppError::configuration(
                "Enable Mashy, and give the Mash service an [assistant] table naming your model service and this group.",
            )
        })?;
    let token = assistant.token().ok_or_else(|| {
        AppError::configuration("Set this machine's Mash service credential first.")
    })?;
    Ok((configuration, assistant, token))
}

fn validate(request: &Request) -> Result<(), AppError> {
    if !request.consent {
        return Err(AppError::usage(
            "Confirm sending this question and selected dialogue to your configured model service.",
        ));
    }
    if request.question.trim().is_empty() || request.question.chars().count() > 4000 {
        return Err(AppError::usage(
            "Provide a question of 1 to 4000 characters.",
        ));
    }
    let filters = &request.filters;
    if filters.agents.len() > mash_model::provider::Provider::ALL.len()
        || filters.exporters.len() > 100
        || filters
            .exporters
            .iter()
            .any(|name| !mash_model::provider::valid_exporter(name))
        || filters.projects.len() > 100
        || filters.nodes.len() > 100
        || filters
            .projects
            .iter()
            .chain(&filters.nodes)
            .any(|value| value.len() > 1000)
        || filters
            .from
            .zip(filters.to)
            .is_some_and(|(from, to)| from >= to)
    {
        return Err(AppError::usage("Invalid analytical source filters."));
    }
    Ok(())
}
