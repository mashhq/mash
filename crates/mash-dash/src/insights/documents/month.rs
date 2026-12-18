//! Automatic first writing of the monthly preset, through the common section writer.
use super::{Page, generate, prepare_action, read_prepared, writing};
use crate::insights::reflection::section::{FreshConversation, correctable, write_bounded};
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use mash_app::core::insights::documents::{
    Action, MonthPreset, PreparedDocument, ReportSection, ReportSectionKind,
};
use std::sync::Arc;

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route("/api/insights/documents/month/generate", post_with(generate_route,
        crate::contract::changes::<writing::Status>("/api/insights/documents/month/generate",
            "Start the first writing of a monthly report. Existing or stale sections are never rewritten automatically. One shared token allowance covers independent section attempts; failures require explicit section retries.")))
        .api_route("/api/insights/documents/month/writing", post_with(status_route,
        crate::contract::changes::<writing::Status>("/api/insights/documents/month/writing",
            "Read automatic monthly writing status without reading dialogue or calling a model.")))
}

async fn generate_route(
    State(state): State<Arc<Dash>>,
    input: Result<Json<MonthPreset>, JsonRejection>,
) -> Response {
    let Ok(Json(preset)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid monthly report request.")));
    };
    let result = async {
        let prepared = prepare_action(&state, Action::Month { preset }).await?;
        start(state, prepared).await
    }
    .await;
    match result {
        Ok(status) => Json(status).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn status_route(
    State(state): State<Arc<Dash>>,
    input: Result<Json<MonthPreset>, JsonRejection>,
) -> Response {
    let Ok(Json(preset)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid monthly report request.")));
    };
    match prepare_action(&state, Action::Month { preset }).await {
        Ok(prepared) => Json(state.reflections.reports.status(&key(&prepared))).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

fn key(prepared: &PreparedDocument) -> String {
    format!("{}:automatic-month", prepared.scope_key)
}

fn attempt(key: &str) -> String {
    hex::encode(&blake3::hash(key.as_bytes()).as_bytes()[..16])
}

async fn start(state: Arc<Dash>, prepared: PreparedDocument) -> Result<writing::Status, AppError> {
    if prepared.preset.is_none() {
        return Err(AppError::usage("Only the monthly preset writes itself."));
    }
    let key = key(&prepared);
    let status = state.reflections.reports.status(&key);
    if !matches!(status, writing::Status::Idle) {
        return Ok(status);
    }
    let (_, assistant, _) = crate::insights::assistant(&state).await?;
    let tokens = assistant.reflection_max_tokens();
    let permit = state.questions.clone().try_acquire_owned().map_err(|_| {
        AppError::configuration("Mashy is busy. Wait for the current writing to finish.")
    })?;
    let page = read_prepared(&state, prepared).await?;
    // A partial, stale or migrated report needs the reader's explicit section
    // actions. Opening it must never repeat paid work or retry a failed run.
    if page.data.context.chats.is_empty()
        || page
            .data
            .sections
            .iter()
            .any(|section| section.result.is_some())
    {
        return Ok(writing::Status::Idle);
    }
    let kinds = written(&page.prepared);
    if kinds.is_empty() {
        return Ok(writing::Status::Idle);
    }
    let id = attempt(&key);
    let (status, started) = state.reflections.reports.reserve(key, id.clone())?;
    if !started {
        return Ok(status);
    }
    let mut guard = writing::Unfinished(Some((state.clone(), id)));
    tokio::spawn(async move {
        let _permit = permit;
        let result = write_all(&state, &page, &kinds, tokens).await;
        guard.finish(result.err().map(|error| error.error.message));
    });
    Ok(status)
}

fn written(prepared: &PreparedDocument) -> Vec<ReportSectionKind> {
    prepared
        .report
        .definition
        .sections
        .iter()
        .filter_map(|section| match section {
            ReportSection::Builtin { id, .. } => generate::kind(prepared, id).ok(),
            ReportSection::Chart { .. } | ReportSection::Question { .. } => None,
        })
        .collect()
}

async fn write_all(
    state: &Arc<Dash>,
    page: &Page,
    kinds: &[ReportSectionKind],
    total: u32,
) -> Result<(), AppError> {
    let count =
        u32::try_from(kinds.len()).map_err(|_| AppError::internal("too many report sections"))?;
    let tokens = total
        .checked_div(count)
        .ok_or_else(|| AppError::internal("no report sections"))?;
    let lookups = 10 / kinds.len();
    let mut failed = false;
    let mut stopped: Option<String> = None;
    let mut fresh = FreshConversation::default();
    for kind in kinds {
        let key = writing::key(&page.prepared, *kind);
        if !matches!(
            state.reflections.reports.status(&key),
            writing::Status::Idle
        ) {
            continue;
        }
        let id = attempt(&format!("automatic:{key}"));
        let (_, started) = state.reflections.reports.reserve(key, id.clone())?;
        if !started {
            continue;
        }
        let mut guard = writing::Unfinished(Some((state.clone(), id)));
        if let Some(reason) = &stopped {
            guard.finish(Some(reason.clone()));
            continue;
        }
        let result = async {
            let current = read_prepared(state, page.prepared.clone()).await?;
            if current.data.context.source_revision != page.data.context.source_revision
                || current.data.context.history_fingerprint != page.data.context.history_fingerprint
                || current.data.memory_fingerprint != page.data.memory_fingerprint
            {
                return Err(AppError::usage(
                    "The report's evidence changed. Reload before explicitly generating a section.",
                ));
            }
            // An explicit attempt may have completed while this batch waited.
            if current
                .data
                .sections
                .iter()
                .any(|section| section.kind == *kind && section.result.is_some())
            {
                return Ok(());
            }
            write_bounded(state, &current, *kind, tokens, lookups, Some(&mut fresh))
                .await
                .map(|_| ())
        }
        .await;
        failed |= result.is_err();
        if let Err(error) = &result
            && !correctable(error)
        {
            stopped = Some(error.error.message.clone());
        }
        guard.finish(result.err().map(|error| error.error.message));
    }
    if failed {
        Err(AppError::usage(
            "Some sections could not be written. Retry those sections individually.",
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
