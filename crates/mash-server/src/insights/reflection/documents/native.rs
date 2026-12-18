//! Service-owned reporting uses the existing admission and evidence checks.
use super::{
    Request, Work,
    input::{Input, Operation},
};
use crate::{
    App, AppError, Identity,
    insights::{
        analysis::Cancellation,
        budget,
        reflection::{
            period,
            sections::{lookup, service},
        },
    },
    usage::Asking,
    window::Client,
};
use mash_protocol::insights::{
    document_sections::{Draft, Lookup, LookupResult, Page, SectionResult},
    documents::PreparedDocument,
};
use serde::de::DeserializeOwned;
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

const DEADLINE: Duration = Duration::from_secs(120);

pub(in crate::insights) struct Driver<'a> {
    pub app: &'a App,
    pub identity: &'a Identity,
    pub client: Option<&'a Client>,
    pub asking: Asking,
}

impl Driver<'_> {
    pub(in crate::insights) async fn read(
        &self,
        prepared: &PreparedDocument,
    ) -> Result<Page, AppError> {
        self.run(prepared, Operation::Read).await
    }

    pub(in crate::insights) async fn lookup(
        &self,
        prepared: &PreparedDocument,
        page: &Page,
        lookup: Lookup,
    ) -> Result<LookupResult, AppError> {
        self.run(
            prepared,
            Operation::Lookup(lookup::Request {
                lookup,
                expected_source_revision: page.context.source_revision.clone(),
                expected_history_fingerprint: page.context.history_fingerprint.clone(),
            }),
        )
        .await
    }

    pub(in crate::insights) async fn write(
        &self,
        prepared: &PreparedDocument,
        page: &Page,
        draft: Draft,
        model: &str,
    ) -> Result<SectionResult, AppError> {
        self.run(
            prepared,
            Operation::Section(Box::new(service::Section {
                kind: draft.kind(),
                draft: Some(draft),
                model: Some(model.into()),
                expected_history_fingerprint: Some(page.context.history_fingerprint.clone()),
                expected_memory_fingerprint: page.memory_fingerprint.clone(),
                expected_source_revision: Some(page.context.source_revision.clone()),
            })),
        )
        .await
    }

    async fn run<T: DeserializeOwned>(
        &self,
        prepared: &PreparedDocument,
        operation: Operation,
    ) -> Result<T, AppError> {
        let permit =
            tokio::time::timeout(DEADLINE, self.app.insights_capacity.clone().acquire_owned())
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
        let period = period::resolve(&prepared.period, &work)
            .map_err(|_| AppError::usage("The report period could not be resolved."))?;
        let input = Input {
            definition: prepared.report.definition.clone(),
            period,
            claim: None,
            operation,
        };
        let request = Request {
            app: self.app,
            identity: self.identity,
            client: self.client,
            asking: self.asking.clone(),
            reports: self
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
}
