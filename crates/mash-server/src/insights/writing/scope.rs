//! Resolve the service's report revision before looking at writing receipts.
use crate::{
    AppError,
    insights::{
        analysis::Cancellation,
        reports::{documents::service, runtime},
    },
};
use mash_protocol::insights::{
    documents::{
        Action, Documents, MonthPreset, PreparedDocument, ReportSection, ReportSectionKind,
    },
    report_writing::SectionTarget,
};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

const PREPARE_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) struct Scope {
    pub(super) prepared: PreparedDocument,
    pub(super) section: Option<ReportSectionKind>,
}

impl super::Job {
    pub(super) async fn month(&self, preset: MonthPreset) -> Result<Scope, AppError> {
        let prepared = self.prepare(Action::Month { preset }).await?;
        Ok(Scope {
            prepared,
            section: None,
        })
    }

    pub(super) async fn section(&self, target: SectionTarget) -> Result<Scope, AppError> {
        let action = target.preset.map_or_else(
            || Action::Prepare {
                id: target.id.clone(),
                expected_revision: target.expected_revision,
            },
            |preset| Action::Month { preset },
        );
        let prepared = self.prepare(action).await?;
        if prepared.report.id != target.id
            || prepared.report.revision != target.expected_revision
            || prepared.scope_key != target.expected_scope_key
        {
            return Err(AppError::usage(
                "The report scope or revision changed. Reload it before continuing.",
            ));
        }
        let section = written(&prepared)
            .find_map(|(id, kind)| (id == target.section_id).then_some(kind))
            .ok_or_else(|| AppError::usage("Choose an enabled written report section."))?;
        Ok(Scope {
            prepared,
            section: Some(section),
        })
    }

    async fn prepare(&self, action: Action) -> Result<PreparedDocument, AppError> {
        let permit = tokio::time::timeout(
            PREPARE_TIMEOUT,
            self.app.insights_capacity.clone().acquire_owned(),
        )
        .await
        .map_err(|_| AppError::query_timeout(PREPARE_TIMEOUT))?
        .map_err(|_| AppError::internal("Insights capacity unavailable"))?;
        let cancelled = Cancellation(Arc::new(AtomicBool::new(false)));
        let context = runtime::Context {
            app: &self.app,
            identity: &self.identity,
            client: self.client.as_ref(),
            asking: self.asking.clone(),
            reports: self
                .app
                .insights_reports
                .as_deref()
                .map(std::path::PathBuf::as_path),
            deadline: Instant::now() + PREPARE_TIMEOUT,
            cancelled: cancelled.0.clone(),
        };
        let answer = context
            .run(
                runtime::Request::Document(Box::new(service::Request {
                    request: action,
                    question_periods: true,
                })),
                permit,
            )
            .await
            .map_err(|error| error.1)?;
        let documents: Documents = mash_protocol::insights::answer(&answer, Some(PREPARE_TIMEOUT))?;
        let prepared = documents
            .prepared
            .ok_or_else(|| AppError::internal("Missing prepared report."))?;
        let allowed = crate::analytics::nodes(&self.app, &self.identity);
        if prepared
            .report
            .definition
            .scope
            .nodes
            .as_ref()
            .is_some_and(|nodes| nodes.iter().any(|node| !allowed.contains(node)))
        {
            return Err(AppError::usage("Selected report machines are unavailable."));
        }
        Ok(prepared)
    }
}

pub(super) fn written(
    prepared: &PreparedDocument,
) -> impl Iterator<Item = (&str, ReportSectionKind)> {
    use ReportSectionKind as Kind;
    prepared
        .report
        .definition
        .sections
        .iter()
        .filter_map(|section| match section {
            ReportSection::Builtin {
                id,
                kind,
                enabled: true,
                ..
            } if matches!(
                kind,
                Kind::Summary
                    | Kind::Topics
                    | Kind::Priorities
                    | Kind::Observations
                    | Kind::Projects
                    | Kind::Friction
                    | Kind::Automations
                    | Kind::Questions
                    | Kind::TimePattern
            ) =>
            {
                Some((id.as_str(), *kind))
            }
            _ => None,
        })
}
