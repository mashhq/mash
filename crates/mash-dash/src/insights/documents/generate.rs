//! Explicit generation of one enabled written section.
use super::{ReadRequest, read};
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use mash_app::core::insights::{document_sections, documents::ReportSection};
use std::{
    collections::BTreeSet,
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

static RUNNING: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);

struct Running(String);

impl Running {
    fn claim(key: String) -> Result<Self, AppError> {
        if !RUNNING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.clone())
        {
            return Err(AppError::configuration(
                "This report section is already being written.",
            ));
        }
        Ok(Self(key))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
    }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "GenerateReportSection")]
struct Request {
    id: String,
    expected_revision: u64,
    section_id: String,
    consent: bool,
}

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route("/api/insights/documents/generate", post_with(handle,
        crate::contract::changes::<document_sections::SectionResult>(
            "/api/insights/documents/generate",
            "Explicitly generate one enabled report section with scoped lookups and one correction. Other sections are preserved. No automatic retry.",
        )))
}

async fn handle(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Request>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid section generation request.")));
    };
    match run(&state, request).await {
        Ok(result) => Json(result).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn run(state: &Dash, request: Request) -> Result<document_sections::SectionResult, AppError> {
    if !request.consent {
        return Err(AppError::usage(
            "Confirm sending this report's selected history to your configured model service.",
        ));
    }
    let _permit = crate::insights::interpret::permit(state)?;
    let page = read(
        state,
        ReadRequest {
            id: request.id,
            expected_revision: request.expected_revision,
        },
    )
    .await?;
    let kind = page
        .prepared
        .report
        .definition
        .sections
        .iter()
        .find_map(|section| match section {
            ReportSection::Builtin {
                id,
                kind,
                enabled: true,
                ..
            } if *id == request.section_id => Some(*kind),
            _ => None,
        })
        .ok_or_else(|| AppError::usage("Choose an enabled written report section."))?;
    let _running = Running::claim(format!("{}:{kind:?}", page.prepared.scope_key))?;
    crate::insights::reflection::section::write(state, &page, kind).await
}

#[cfg(test)]
mod tests {
    use super::Running;

    #[test]
    fn duplicate_writing_is_refused_until_the_attempt_ends() {
        let first = Running::claim("test:summary".into()).unwrap();
        assert!(Running::claim("test:summary".into()).is_err());
        let other = Running::claim("test:topics".into()).unwrap();
        drop(first);
        assert!(Running::claim("test:summary".into()).is_ok());
        drop(other);
    }
}
