//! Score only on generation, with the same scope as the report and reusable paid results.
use crate::{
    AppError, Dash,
    insights::documents::{self, Page},
};

pub(super) async fn prepare(state: &Dash, page: &Page) -> Result<Option<Page>, AppError> {
    let (configuration, _, _) = crate::insights::assistant(state).await?;
    let Some(decisions) = configuration.decisions.as_ref() else {
        return Ok(None);
    };
    // Hold this across reading candidates, scoring and saving. A second section
    // must read the first one's kept scores, rather than pay for them again.
    let _guard = state.reflections.scoring.lock().await;
    let current = documents::read_prepared(state, page.prepared.clone()).await?;
    same_evidence(page, &current)?;
    let judged = super::super::decisions::judge(
        state,
        page.prepared.period.clone(),
        decisions,
        current.data.context,
        Some(page.prepared.report.definition.scope.clone()),
    )
    .await?;
    let refreshed = documents::read_prepared(state, page.prepared.clone()).await?;
    same_evidence(page, &refreshed)?;
    if refreshed.data.context.friction != judged.friction
        || refreshed.data.context.friction_unmeasured != judged.friction_unmeasured
    {
        return Err(AppError::internal(
            "The report did not retain its friction scores. No section was written.",
        ));
    }
    Ok(Some(refreshed))
}

fn same_evidence(original: &Page, current: &Page) -> Result<(), AppError> {
    if original.data.context.source_revision != current.data.context.source_revision
        || original.data.context.history_fingerprint != current.data.context.history_fingerprint
        || original.data.memory_fingerprint != current.data.memory_fingerprint
    {
        return Err(AppError::usage(
            "The report's evidence changed before writing. Reload it before explicitly trying again.",
        ));
    }
    Ok(())
}
