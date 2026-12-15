//! One run: each planned chat read, masked and sent once, checked and kept,
//! in turn, until every chat is done, the person cancels, the group's
//! monthly limit is reached or the model service fails. A failed request
//! stops the run: the next chat would fail the same way, and nothing is
//! retried by itself.
use super::{Active, Service, plan::Planned, writer};
use crate::{App, AppError, Identity};
use mash_app::model::Endpoint;
use mash_app::shared::protocol::annotations::{Annotator, ChatRef, Fact, Run, RunState, State};
use mash_app::shared::server::store::{KeepAnnotation, PreparedAnnotation};
use std::sync::atomic::Ordering;

/// What one chat came to.
enum Done {
    Kept(State),
    /// The chat changed while it was read, or went: nothing was kept.
    Skipped,
}

pub(crate) async fn run(
    app: App,
    identity: Identity,
    service: Service,
    planned: Planned,
    active: Active,
) {
    let endpoint = Endpoint {
        base_url: &service.config.base_url,
        token: &service.token,
        model: &service.config.model,
        reasoning_effort: service.config.reasoning_effort,
    };
    let prompt = writer::prompt_digest();
    let limit = service
        .config
        .group(&identity.group_id)
        .and_then(|group| group.monthly_token_limit);
    for (chat, reason) in &planned.exclude {
        if active.cancel.load(Ordering::SeqCst) {
            break;
        }
        let result = exclude(&app, &identity, &service, &prompt, chat, reason, &active).await;
        record(&active, |run| match result {
            Ok(Done::Kept(_)) => run.excluded += 1,
            Ok(Done::Skipped) | Err(_) => {}
        });
    }
    let mut stopped = None;
    for chat in &planned.send {
        if active.cancel.load(Ordering::SeqCst) {
            break;
        }
        let spent = snapshot(&active).input_tokens + snapshot(&active).output_tokens;
        if limit.is_some_and(|limit| planned.estimate.month_used + spent >= limit) {
            stopped = Some("The group's monthly token limit was reached.".to_owned());
            break;
        }
        match annotate(&app, &identity, &service, &endpoint, &prompt, chat, &active).await {
            Ok(Done::Kept(State::Current)) => record(&active, |run| run.done += 1),
            Ok(Done::Kept(State::Excluded)) => record(&active, |run| run.excluded += 1),
            Ok(Done::Kept(_) | Done::Skipped) => record(&active, |run| run.failed += 1),
            Err(error) => {
                record(&active, |run| run.failed += 1);
                stopped = Some(error.error.message);
                break;
            }
        }
        persist(&app, &identity, &active).await;
    }
    record(&active, |run| {
        run.state = if stopped.is_some() {
            RunState::Stopped
        } else if active.cancel.load(Ordering::SeqCst) {
            RunState::Cancelled
        } else {
            RunState::Finished
        };
        run.message = stopped;
        run.finished_at = Some(jiff::Timestamp::now().as_millisecond());
        run.cost_usd = service
            .pricing
            .map(|price| price.cost(run.input_tokens, run.output_tokens));
    });
    persist(&app, &identity, &active).await;
    super::finished(&app, &identity.group_id);
}

fn record(active: &Active, change: impl FnOnce(&mut Run)) {
    if let Ok(mut run) = active.run.lock() {
        change(&mut run);
    }
}

fn snapshot(active: &Active) -> Run {
    match active.run.lock() {
        Ok(run) => run.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

async fn persist(app: &App, identity: &Identity, active: &Active) {
    let run = snapshot(active);
    if let Err(error) = app
        .store
        .history()
        .update_annotation_run(&identity.group_id, &run)
        .await
    {
        tracing::warn!(error = %error.error.message, "annotation run progress was not recorded");
    }
}

async fn read(
    app: &App,
    identity: &Identity,
    chat: &ChatRef,
) -> Result<Option<PreparedAnnotation>, AppError> {
    match app.store.annotation_input(identity, chat).await {
        Err(error) if error.error.kind == crate::ErrorKind::Conflict => Ok(None),
        other => other,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one keep names everything it was written from"
)]
async fn keep(
    app: &App,
    service: &Service,
    prompt: &str,
    chat: &ChatRef,
    prepared: &PreparedAnnotation,
    active: &Active,
    outcome: Result<&[Fact], (State, &str)>,
    tokens: (Option<u64>, Option<u64>),
) -> Result<Done, AppError> {
    let state = match outcome {
        Ok(_) => State::Current,
        Err((state, _)) => state,
    };
    let kept = app
        .store
        .keep_annotation(KeepAnnotation {
            prepared,
            chat: &chat.chat_id,
            annotator: Annotator::ChatFacets,
            annotator_version: writer::VERSION,
            model: &service.config.model,
            prompt_digest: prompt,
            run_id: Some(&active.id),
            outcome,
            input_tokens: tokens.0,
            output_tokens: tokens.1,
        })
        .await?;
    Ok(if kept {
        Done::Kept(state)
    } else {
        Done::Skipped
    })
}

async fn exclude(
    app: &App,
    identity: &Identity,
    service: &Service,
    prompt: &str,
    chat: &ChatRef,
    reason: &str,
    active: &Active,
) -> Result<Done, AppError> {
    let Some(prepared) = read(app, identity, chat).await? else {
        return Ok(Done::Skipped);
    };
    let outcome = Err((State::Excluded, reason));
    keep(
        app,
        service,
        prompt,
        chat,
        &prepared,
        active,
        outcome,
        (None, None),
    )
    .await
}

/// Read, send, check and keep one chat. An error is the model service
/// failing, which stops the run; the chat is recorded as failed first.
async fn annotate(
    app: &App,
    identity: &Identity,
    service: &Service,
    endpoint: &Endpoint<'_>,
    prompt: &str,
    chat: &ChatRef,
    active: &Active,
) -> Result<Done, AppError> {
    let Some(prepared) = read(app, identity, chat).await? else {
        return Ok(Done::Skipped);
    };
    if !prepared.person_spoke() {
        let outcome = Err((State::Excluded, "The chat has no dialogue from the person."));
        return keep(
            app,
            service,
            prompt,
            chat,
            &prepared,
            active,
            outcome,
            (None, None),
        )
        .await;
    }
    let written = match writer::annotate(endpoint, service.config.max_reply_tokens, &prepared).await
    {
        Ok(written) => written,
        Err(error) => {
            let outcome = Err((State::Failed, error.error.message.as_str()));
            keep(
                app,
                service,
                prompt,
                chat,
                &prepared,
                active,
                outcome,
                (None, None),
            )
            .await?;
            return Err(error);
        }
    };
    record(active, |run| {
        run.input_tokens += written.input_tokens.unwrap_or(0);
        run.output_tokens += written.output_tokens.unwrap_or(0);
    });
    let tokens = (written.input_tokens, written.output_tokens);
    match &written.outcome {
        Ok(facts) => {
            keep(
                app,
                service,
                prompt,
                chat,
                &prepared,
                active,
                Ok(facts),
                tokens,
            )
            .await
        }
        Err(reason) => {
            let outcome = Err((State::Failed, reason.as_str()));
            keep(
                app, service, prompt, chat, &prepared, active, outcome, tokens,
            )
            .await
        }
    }
}
