//! Service-owned report starts and read-only receipt polling.
mod month;
mod scope;

use super::reflection::documents::{native::Driver, scoring, writer};
use crate::assistant::Service;
use crate::{ApiError, App, AppError, Identity, usage::Asking, window::Client};
use axum::{
    Json,
    extract::{Extension, State},
};
use mash_history::history::report_writing::{Reservation, Scope as ReceiptScope};
use mash_llm::reflection::Allowance;
use mash_protocol::insights::{
    document_sections::{ReportSectionKind, WritingStatus},
    documents::PreparedDocument,
    report_writing::Action,
};
use std::sync::LazyLock;

static INSTANCE: LazyLock<Option<String>> = LazyLock::new(|| {
    let mut random = [0; 16];
    getrandom::fill(&mut random).ok()?;
    Some(blake3::hash(&random).to_hex().as_str()[..32].to_owned())
});

fn instance() -> Result<&'static str, AppError> {
    INSTANCE
        .as_deref()
        .ok_or_else(|| AppError::internal("Could not establish report writing instance."))
}

#[derive(Clone)]
struct Job {
    app: App,
    identity: Identity,
    client: Option<Client>,
    asking: Asking,
}

pub(crate) async fn run(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<Client>>,
    asking: Asking,
    Json(action): Json<Action>,
) -> Result<Json<WritingStatus>, ApiError> {
    let job = Job {
        app,
        identity,
        client: client.map(|Extension(client)| client),
        asking,
    };
    let answer = match action {
        Action::SectionStatus { target } => {
            let scope = job.section(target).await?;
            job.status(&scope.prepared, scope.section).await?
        }
        Action::MonthStatus { preset } => {
            let scope = job.month(preset).await?;
            job.status(&scope.prepared, None).await?
        }
        Action::StartSection {
            target,
            attempt,
            consent,
            require_decisions,
        } => {
            if !consent {
                return Err(AppError::usage("Confirm sending this report's selected history to your configured model service.").into());
            }
            let scope = job.section(target).await?;
            let kind = scope
                .section
                .ok_or_else(|| AppError::internal("Missing report section."))?;
            job.start_section(scope.prepared, kind, attempt, require_decisions)
                .await?
        }
        Action::StartMonth {
            preset,
            require_decisions,
        } => {
            let scope = job.month(preset).await?;
            job.start_month(scope.prepared, require_decisions).await?
        }
    };
    Ok(Json(answer))
}

impl Job {
    fn driver(&self) -> Driver<'_> {
        Driver {
            app: &self.app,
            identity: &self.identity,
            client: self.client.as_ref(),
            asking: self.asking.clone(),
        }
    }

    async fn status(
        &self,
        prepared: &PreparedDocument,
        section: Option<ReportSectionKind>,
    ) -> Result<WritingStatus, AppError> {
        self.app
            .store
            .history()
            .report_writing_status(&self.identity, receipt_scope(prepared, section)?)
            .await
    }

    async fn reserve(
        &self,
        prepared: &PreparedDocument,
        section: Option<ReportSectionKind>,
        attempt: &str,
    ) -> Result<Reservation, AppError> {
        self.app
            .store
            .history()
            .report_writing_reserve(&self.identity, receipt_scope(prepared, section)?, attempt)
            .await
    }

    async fn start_section(
        self,
        prepared: PreparedDocument,
        kind: ReportSectionKind,
        attempt: String,
        require_decisions: bool,
    ) -> Result<WritingStatus, AppError> {
        if let Some(status) = self
            .app
            .store
            .history()
            .report_writing_attempt(
                &self.identity,
                receipt_scope(&prepared, Some(kind))?,
                &attempt,
            )
            .await?
        {
            return Ok(status);
        }
        let model = self.model(require_decisions)?;
        let reserved = self.reserve(&prepared, Some(kind), &attempt).await?;
        if reserved.started {
            let run = Finish::new(&self, &prepared, Some(kind), &attempt);
            tokio::spawn(async move {
                let result = async {
                    let driver = self.driver();
                    let page = driver.read(&prepared).await?;
                    let scored = scoring::prepare(
                        &driver,
                        &prepared,
                        &page,
                        model.limits.decisions.as_ref(),
                    )
                    .await?;
                    writer::write(
                        &driver,
                        &prepared,
                        scored.as_ref().unwrap_or(&page),
                        kind,
                        model,
                        Allowance {
                            tokens: 100_000,
                            lookups: 10,
                            fresh: None,
                        },
                    )
                    .await
                    .map(|_| ())
                }
                .await;
                run.finish(result).await;
            });
        }
        Ok(reserved.status)
    }

    fn model(&self, require_decisions: bool) -> Result<Service, AppError> {
        let model = self.app.assistant.service(&self.identity.group_id)?;
        if require_decisions && model.limits.decisions.is_none() {
            return Err(AppError::configuration(
                "Configure [decisions] for this group on the Mash service to write a reflection with friction counts.",
            ));
        }
        Ok(model)
    }
}

fn receipt_scope(
    prepared: &PreparedDocument,
    section: Option<ReportSectionKind>,
) -> Result<ReceiptScope<'_>, AppError> {
    Ok(ReceiptScope {
        scope_key: &prepared.scope_key,
        section,
        instance: instance()?,
    })
}

struct Receipt {
    job: Job,
    scope_key: String,
    section: Option<ReportSectionKind>,
    attempt: String,
}

impl Receipt {
    async fn finish(self, failure: Option<&str>) {
        let Ok(instance) = instance() else { return };
        let scope = ReceiptScope {
            scope_key: &self.scope_key,
            section: self.section,
            instance,
        };
        let history = self.job.app.store.history();
        // This only settles the reserved receipt. Model work is already over.
        for delay in [Some(1), Some(2), None] {
            match history
                .report_writing_finish(&self.job.identity, scope, &self.attempt, failure)
                .await
            {
                Ok(()) => return,
                Err(error)
                    if error.error.retryable
                        && let Some(seconds) = delay =>
                {
                    tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
                }
                Err(error) => {
                    tracing::warn!(kind = ?error.error.kind, "could not record report writing outcome");
                    return;
                }
            }
        }
    }
}

struct Finish(Option<Receipt>);

impl Finish {
    fn new(
        job: &Job,
        prepared: &PreparedDocument,
        section: Option<ReportSectionKind>,
        attempt: &str,
    ) -> Self {
        Self(Some(Receipt {
            job: job.clone(),
            scope_key: prepared.scope_key.clone(),
            section,
            attempt: attempt.to_owned(),
        }))
    }

    async fn finish(mut self, result: Result<(), AppError>) {
        if let Some(receipt) = self.0.take() {
            let failure = result.err().map(|error| error.error.message);
            receipt.finish(failure.as_deref()).await;
        }
    }
}

impl Drop for Finish {
    fn drop(&mut self) {
        if let Some(receipt) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(receipt.finish(Some(
                "Writing stopped unexpectedly. Read the report before explicitly trying again.",
            )));
        }
    }
}
