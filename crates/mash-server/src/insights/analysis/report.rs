//! Saved category refresh keeps source and file revisions independent.
mod complete;
use super::{Code, budget, category, dispatch, source, topics};
use crate::insights::reports::{self, service};
use crate::{ApiError, App, Identity, usage::Asking, window::Client};
use mash_protocol::{analytics::Text, insights::analysis};
use std::{
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};
use tokio::sync::OwnedSemaphorePermit;

pub(in crate::insights) struct Request<'a> {
    pub(in crate::insights) app: &'a App,
    pub(in crate::insights) identity: &'a Identity,
    pub(in crate::insights) client: Option<&'a Client>,
    pub(in crate::insights) asking: Asking,
    pub(in crate::insights) directory: PathBuf,
    pub(in crate::insights) deadline: Instant,
    pub(in crate::insights) cancelled: Arc<AtomicBool>,
}

enum Attempt {
    Complete(Vec<u8>),
    Rejected(Vec<u8>),
    Mismatch(Box<source::Claim>),
}

#[expect(
    clippy::too_many_arguments,
    reason = "the saved revision, canonical claim and admitted category inputs remain explicit"
)]
fn fit(
    saved: &mash_protocol::insights::reports::Saved,
    request: &analysis::Options,
    batch: Option<&analysis::EmbeddingBatch>,
    directory: &std::path::Path,
    canonical: mash_protocol::analytics::Dataset,
    claim: Option<source::Claim>,
    work: &topics::Work<'_>,
    timeout: Code,
) -> reports::Result<Attempt> {
    let saved_bytes =
        service::saved_bytes(saved, work)?.saturating_add(directory.as_os_str().len());
    let remaining = complete::remaining(work, saved_bytes)?;
    match category::attempt(
        canonical,
        claim,
        request,
        batch,
        Some(&saved.definition.analysis_presentation),
        &remaining,
        timeout,
    ) {
        category::Attempt::Mismatch(claim) => Ok(Attempt::Mismatch(claim)),
        category::Attempt::Rejected(error) => Ok(Attempt::Rejected(error)),
        category::Attempt::Complete(result) => {
            let remaining = super::reserve_batch(batch, work)?;
            let held = service::options_bytes(request, &remaining)?;
            let remaining = complete::remaining(
                &remaining,
                held.saturating_add(directory.as_os_str().len().saturating_mul(2)),
            )?;
            complete::finish(directory, saved, result, &remaining, timeout).map(Attempt::Complete)
        }
    }
}

impl Request<'_> {
    pub(in crate::insights) async fn run(
        self,
        refresh: Box<service::AnalysisRefresh>,
        permit: OwnedSemaphorePermit,
    ) -> Result<reports::Result<Vec<u8>>, ApiError> {
        let requested =
            Instant::now() + Duration::from_millis(u64::from(refresh.options.limits.timeout_ms));
        let deadline = self.deadline.min(requested);
        let timeout = if self.deadline < requested {
            Code::Deadline
        } else {
            Code::AnalysisTimeout
        };
        match tokio::time::timeout(
            deadline.saturating_duration_since(Instant::now()),
            self.execute(*refresh, permit, deadline, timeout),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Ok(Ok(dispatch::failure(
                timeout,
                "Analysis exceeded its execution deadline.",
            ))),
        }
    }

    async fn execute(
        self,
        refresh: service::AnalysisRefresh,
        mut permit: OwnedSemaphorePermit,
        deadline: Instant,
        timeout: Code,
    ) -> Result<reports::Result<Vec<u8>>, ApiError> {
        let service::AnalysisRefresh {
            report,
            options,
            claim,
            embedding_batch,
        } = refresh;
        let report = Arc::new(report);
        let options = Arc::new(options);
        let embedding = embedding_batch.map(Arc::new);
        let first = claim.query();
        let nodes = first.nodes.clone();
        let mut second = claim.projected(match options.text {
            analysis::Text::User => Text::User,
            analysis::Text::Dialogue => Text::Dialogue,
        });
        let mut query = Some(first);
        let mut claim = Some(claim);
        while let Some(selected) = query.take() {
            let canonical = match source::read(
                self.app,
                self.identity,
                self.client,
                self.asking.clone(),
                &selected,
            )
            .await
            {
                Ok(data) => data,
                Err(error) => return Ok(Ok(super::source_failure(&error))),
            };
            let expected = canonical.source_revision.clone();
            let saved = report.clone();
            let request = options.clone();
            let batch = embedding.clone();
            let directory = self.directory.clone();
            let signal = self.cancelled.clone();
            let Some((result, returned)) = dispatch::task(
                permit,
                deadline.saturating_duration_since(Instant::now()),
                move || {
                    let work = topics::Work {
                        deadline,
                        cancelled: &signal,
                        max_bytes: budget::DECODED_BYTES,
                    };
                    fit(
                        &saved,
                        &request,
                        batch.as_deref(),
                        &directory,
                        canonical,
                        claim,
                        &work,
                        timeout,
                    )
                },
            )
            .await?
            else {
                return Ok(Ok(dispatch::failure(
                    timeout,
                    "Analysis exceeded its execution deadline.",
                )));
            };
            permit = returned;
            match result {
                Err(error) => return Ok(Err(error)),
                Ok(Attempt::Rejected(error)) => return Ok(Ok(error)),
                Ok(Attempt::Mismatch(returned)) => {
                    claim = Some(*returned);
                    query = second.take();
                }
                Ok(Attempt::Complete(bytes)) => {
                    #[cfg(test)]
                    if let Some(pause) = &self.app.prepare_pause {
                        pause.arrived.notify_one();
                        pause.resume.notified().await;
                    }
                    if let Err(error) =
                        source::current(self.app, self.identity, nodes, &expected).await
                    {
                        return Ok(Ok(super::source_failure(&error)));
                    }
                    return Ok(Ok(bytes));
                }
            }
        }
        Ok(Ok(dispatch::failure(
            Code::InvalidDataset,
            "Analytical dataset does not match canonical history.",
        )))
    }
}
