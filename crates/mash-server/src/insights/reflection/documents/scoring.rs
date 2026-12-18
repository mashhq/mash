//! Score canonical report candidates once and retain completed decisions.
use super::{Work, native::Driver};
use crate::{
    AppError,
    insights::{
        analysis::Cancellation,
        budget,
        reflection::{
            Request,
            input::{Input, Operation},
            period,
            sections::service,
        },
        source,
    },
};
use mash_llm::decisions::{Scoring, carries, score_missing, scorer};
use mash_protocol::insights::{
    analysis_result::Result as AnalysisResult, document_sections::Page,
    documents::PreparedDocument, reflection::Candidates,
};
use mash_search::config::Decisions;
use serde::de::DeserializeOwned;
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

const DEADLINE: Duration = Duration::from_secs(120);
static SCORING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(in crate::insights) fn unchanged(original: &Page, current: &Page) -> Result<(), AppError> {
    if current.context.source_revision != original.context.source_revision
        || current.context.history_fingerprint != original.context.history_fingerprint
        || current.memory_fingerprint != original.memory_fingerprint
    {
        return Err(AppError::usage(
            "The report's evidence changed. Reload before explicitly generating a section.",
        ));
    }
    Ok(())
}

pub(in crate::insights) async fn prepare(
    driver: &Driver<'_>,
    prepared: &PreparedDocument,
    original: &Page,
    decisions: Option<&Decisions>,
) -> Result<Option<Page>, AppError> {
    let Some(decisions) = decisions.filter(|_| !original.context.chats.is_empty()) else {
        return Ok(None);
    };
    let _guard = SCORING.lock().await;
    let current = driver.read(prepared).await?;
    unchanged(original, &current)?;
    let scorer = scorer(decisions);
    let limit = decisions.max_prompts_per_month;
    let found: Candidates = run(
        driver,
        prepared,
        Operation::Prompts {
            limit,
            scorer: Some(scorer.clone()),
        },
    )
    .await?;
    source::current(
        driver.app,
        driver.identity,
        prepared.report.definition.scope.nodes.clone(),
        &current.context.source_revision,
    )
    .await
    .map_err(|error| error.1)?;
    if found.prompts <= u64::from(limit)
        && found.candidates.is_empty()
        && found.dropped == 0
        && carries(&current.context, &scorer, false)
    {
        return Ok(Some(current));
    }
    let prompts = found.prompts;
    let candidates = found.candidates.len();
    let reused = found.reused;
    let Scoring { pushback, stopped } =
        score_missing(decisions, found, scorer, decisions.endpoint()).await?;
    tracing::info!(
        prompts,
        candidates,
        reused,
        scores = pushback.scores.len(),
        input_tokens = pushback.input_tokens,
        stopped = ?stopped,
        "reflection_decisions"
    );
    if let Some(refusal) = stopped
        && pushback.scores.is_empty()
    {
        return Err(refusal.into());
    }
    let skipped = pushback.skipped.is_some();
    let scorer = pushback.scorer.clone();
    let kept: Result<AnalysisResult, AppError> = run(
        driver,
        prepared,
        Operation::Reflection {
            writeup: None,
            fingerprint: None,
            pushback: Some(Box::new(pushback)),
        },
    )
    .await;
    if let Some(refusal) = stopped {
        if let Err(error) = kept {
            tracing::warn!(kind = ?error.error.kind, "could not retain completed friction scores");
        }
        return Err(refusal.into());
    }
    let AnalysisResult::ReflectionResult(reflection) = kept? else {
        return Err(AppError::internal(
            "Unexpected decision service storage result.",
        ));
    };
    let latest = driver.read(prepared).await?;
    unchanged(original, &latest)?;
    if !carries(&latest.context, &scorer, skipped)
        || latest.context.friction != reflection.context.friction
        || latest.context.friction_unmeasured != reflection.context.friction_unmeasured
    {
        return Err(AppError::internal(
            "The report did not retain its friction scores. No section was written.",
        ));
    }
    Ok(Some(latest))
}

async fn run<T: DeserializeOwned>(
    driver: &Driver<'_>,
    prepared: &PreparedDocument,
    operation: Operation,
) -> Result<T, AppError> {
    let permit = tokio::time::timeout(
        DEADLINE,
        driver.app.insights_capacity.clone().acquire_owned(),
    )
    .await
    .map_err(|_| AppError::query_timeout(DEADLINE))?
    .map_err(|_| AppError::internal("Insights capacity unavailable"))?;
    let deadline = Instant::now() + DEADLINE;
    let cancelled = Cancellation(Arc::new(AtomicBool::new(false)));
    let work = Work {
        deadline,
        cancelled: &cancelled.0,
        max_bytes: budget::DECODED_BYTES,
    };
    let source_scope = service::scope(&prepared.report.definition, &work)
        .map_err(|_| AppError::usage("The report scope could not be resolved."))?;
    let input = Input {
        operation,
        period: period::resolve(&prepared.period, &work)
            .map_err(|_| AppError::usage("The report period could not be resolved."))?,
        scope: Some(source_scope),
        nodes: prepared.report.definition.scope.nodes.clone(),
        claim: None,
    };
    let request = Request {
        app: driver.app,
        identity: driver.identity,
        client: driver.client,
        asking: driver.asking.clone(),
        reports: driver
            .app
            .insights_reports
            .as_deref()
            .map(std::path::PathBuf::as_path),
        deadline,
        cancelled: cancelled.0.clone(),
    };
    let bytes = request.run(input, permit).await.map_err(|error| error.1)?;
    mash_protocol::insights::answer(&bytes, Some(DEADLINE))
}
