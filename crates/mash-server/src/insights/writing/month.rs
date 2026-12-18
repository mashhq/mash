//! A monthly preset starts once and shares one bounded writing allowance.
use super::{Finish, Job, receipt_scope, scope};
use crate::{
    AppError,
    assistant::Service,
    insights::reflection::documents::{scoring, writer},
};
use mash_llm::reflection::{Allowance, FreshConversation, correctable};
use mash_protocol::insights::{
    document_sections::{Page, WritingStatus},
    documents::{PreparedDocument, ReportSectionKind},
};

fn attempt(key: &str) -> String {
    blake3::hash(key.as_bytes()).to_hex().as_str()[..32].to_owned()
}

impl Job {
    pub(super) async fn start_month(
        self,
        prepared: PreparedDocument,
        require_decisions: bool,
    ) -> Result<WritingStatus, AppError> {
        let current = self.status(&prepared, None).await?;
        if !matches!(current, WritingStatus::Idle) {
            return Ok(current);
        }
        let model = self.model(require_decisions)?;
        let page = self.driver().read(&prepared).await?;
        let kinds: Vec<_> = scope::written(&prepared).map(|(_, kind)| kind).collect();
        // A partial, stale or migrated report needs an explicit section action.
        if page.context.chats.is_empty()
            || page.sections.iter().any(|section| section.result.is_some())
            || kinds.is_empty()
        {
            return Ok(WritingStatus::Idle);
        }
        let id = attempt(&format!("{}:automatic-month", prepared.scope_key));
        let reserved = self.reserve(&prepared, None, &id).await?;
        if reserved.started {
            let run = Finish::new(&self, &prepared, None, &id);
            tokio::spawn(async move {
                let result = self.write_month(&prepared, &page, &kinds, &id, model).await;
                run.finish(result).await;
            });
        }
        Ok(reserved.status)
    }

    async fn write_month(
        &self,
        prepared: &PreparedDocument,
        page: &Page,
        kinds: &[ReportSectionKind],
        parent: &str,
        model: Service,
    ) -> Result<(), AppError> {
        let count = u32::try_from(kinds.len())
            .map_err(|_| AppError::internal("too many report sections"))?;
        let tokens = model
            .config
            .reflection_max_tokens
            .checked_div(count)
            .ok_or_else(|| AppError::internal("no report sections"))?;
        let lookups = 10 / kinds.len();
        let driver = self.driver();
        let mut fresh = FreshConversation::default();
        let mut scored = model.limits.decisions.is_none();
        let mut failed = false;
        let mut stopped: Option<String> = None;
        for &kind in kinds {
            if !matches!(
                self.status(prepared, Some(kind)).await?,
                WritingStatus::Idle
            ) {
                continue;
            }
            let scope = receipt_scope(prepared, Some(kind))?;
            let id = attempt(&format!("automatic:{}:{kind:?}", prepared.scope_key));
            let reserved = self
                .app
                .store
                .history()
                .report_writing_reserve_section(&self.identity, scope, &id, parent)
                .await?;
            if !reserved.started {
                continue;
            }
            let run = Finish::new(self, prepared, Some(kind), &id);
            let result = if let Some(reason) = &stopped {
                Err(AppError::usage(reason))
            } else {
                async {
                    let current = driver.read(prepared).await?;
                    scoring::unchanged(page, &current)?;
                    if current
                        .sections
                        .iter()
                        .any(|section| section.kind == kind && section.result.is_some())
                    {
                        return Ok(());
                    }
                    let current = if scored {
                        current
                    } else {
                        let updated = scoring::prepare(
                            &driver,
                            prepared,
                            &current,
                            model.limits.decisions.as_ref(),
                        )
                        .await?;
                        scored = true;
                        updated.unwrap_or(current)
                    };
                    writer::write(
                        &driver,
                        prepared,
                        &current,
                        kind,
                        model.clone(),
                        Allowance {
                            tokens,
                            lookups,
                            fresh: Some(&mut fresh),
                        },
                    )
                    .await
                    .map(|_| ())
                }
                .await
            };
            failed |= result.is_err();
            if let Err(error) = &result
                && !correctable(error)
            {
                stopped = Some(error.error.message.clone());
            }
            run.finish(result).await;
        }
        if failed {
            Err(AppError::usage(
                "Some sections could not be written. Retry those sections individually.",
            ))
        } else {
            Ok(())
        }
    }
}
