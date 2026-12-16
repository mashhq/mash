//! Native memory operations share the service's canonical transaction boundary.
use super::usage::{Asking, Read};
use super::window::{Client, fit_records};
use super::{ApiError, App, Identity, json, mutations};
use axum::{
    Json,
    extract::{Extension, Request, State, rejection::JsonRejection},
};
use mash_history::history::usage::Operation;
use mash_protocol::insights::forget::Forgot;
use mash_protocol::shared::{activity::Kind, client::records::Capture};
use mash_storage::records;

pub(super) async fn mutate(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<records::Receipt>, ApiError> {
    let runtime = app.insights.clone();
    let group = identity.group_id.clone();
    let (receipt, forgot) = mutations::run(
        app,
        identity,
        request,
        Kind::Memory,
        |store, identity, input: records::Mutation| async move {
            let forgot = matches!(input.change, records::Change::Forget { .. });
            let receipt = store.mutate_record(&identity, input).await?;
            Ok((receipt, forgot))
        },
    )
    .await?;
    // The record is gone from canonical history: now the Insights copies written with
    // it, as after a chat is forgotten.
    if forgot && let Some(runtime) = runtime {
        runtime
            .forget_reflections(&group, Forgot::Record(&receipt.record_id))
            .await;
    }
    Ok(Json(receipt))
}

pub(super) async fn extract(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<records::extraction::Result>, ApiError> {
    mutations::run(
        app,
        identity,
        request,
        Kind::Memory,
        |store, identity, input: records::extraction::Request| async move {
            store.extract_records(&identity, input).await
        },
    )
    .await
    .map(Json)
    .map_err(Into::into)
}

pub(super) async fn capture(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Capture>, JsonRejection>,
) -> Result<Json<records::capture::Response>, ApiError> {
    let input = json(input)?;
    Ok(Json(
        app.store
            .record_capture(&identity, input.policy, input.request)
            .await?,
    ))
}

pub(super) async fn matches(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<records::matches::Request>, JsonRejection>,
) -> Result<Json<records::matches::Response>, ApiError> {
    Ok(Json(
        app.store.record_matches(&identity, json(input)?).await?,
    ))
}

pub(super) async fn extraction(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<records::extraction::Inspect>, JsonRejection>,
) -> Result<Json<records::extraction::State>, ApiError> {
    Ok(Json(
        app.store
            .extraction_checkpoint(&identity, json(input)?)
            .await?,
    ))
}

pub(super) async fn recall(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    asking: Asking,
    client: Option<Extension<Client>>,
    input: Result<Json<records::recall::Request>, JsonRejection>,
) -> Result<Json<records::recall::Response>, ApiError> {
    let input = json(input)?;
    let read = Read::of(Operation::RecallRecords, &input, &["query"], &[]);
    // An index lists a project's records without anyone asking for one of
    // them. The hook's is what a session was shown; any other (`mash
    // status`, an agent looking the list over) is recorded without a count
    // or the records it listed, so it is neither a read of them nor a miss.
    let listing = input.format == records::recall::Format::Index && !asking.injected();
    let answer = app
        .store
        .recall_records(&identity, input)
        .await
        .map_err(Into::into);
    asking.answered(
        &app,
        &identity,
        read,
        &answer,
        |found: &records::recall::Response| {
            if listing {
                return (None, Vec::new());
            }
            // Recall reads the group's machines, so each item names the
            // machine that saved it; one that names none is the asker's.
            let items = found
                .records
                .iter()
                .map(|item| (item.node_id.as_deref(), &item.id));
            // An index answers with lines instead of records.
            let lines = found.index.iter().flat_map(|index| &index.lines);
            let lines = lines.map(|line| (line.node_id.as_deref(), &line.id));
            let references = super::reads::memories(items.chain(lines), &identity.node_id);
            (super::reads::count(references.len()), references)
        },
    );
    let mut answer = answer?;
    fit_records(
        client.as_deref(),
        answer.records.iter_mut().map(|item| &mut item.body),
    );
    Ok(Json(answer))
}

/// The records that need the person. Not a read in the usage log: nobody
/// asked for these records, the queue offered them.
pub(super) async fn queue(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<Client>>,
    input: Result<Json<records::queue::Request>, JsonRejection>,
) -> Result<Json<records::queue::Response>, ApiError> {
    let mut queue = app.store.record_queue(&identity, json(input)?).await?;
    let entries = queue.items.iter_mut().flat_map(|item| &mut item.records);
    let revisions = entries.flat_map(|entry| &mut entry.record.revisions);
    fit_records(
        client.as_deref(),
        revisions.map(|revision| &mut revision.body),
    );
    Ok(Json(queue))
}

/// The person's decision about a record on any machine of the caller's
/// group, written under that machine's lock like its own changes.
pub(super) async fn review(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<records::Receipt>, ApiError> {
    mutations::run(
        app,
        identity,
        request,
        Kind::Memory,
        |store, identity, input: records::review::Request| async move {
            store.review_record(&identity, input).await
        },
    )
    .await
    .map(Json)
    .map_err(Into::into)
}
