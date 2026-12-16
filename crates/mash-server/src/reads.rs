//! Reading a chat's messages and memories by name: `view` around a message,
//! a page of a chat, a page of memories and one memory. Each read is masked
//! for the reader and recorded in the usage log.
use super::usage::{Asking, Read};
use super::window::{Client, fit_records};
use super::{ApiError, App, Identity, json, protocol};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_history::history::usage::{Operation, Reference};
use mash_model::AppError;

pub(super) async fn list_records(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
    asking: Asking,
    client: Option<Extension<Client>>,
    input: Result<Json<crate::records::List>, JsonRejection>,
) -> Result<Json<crate::records::Page>, ApiError> {
    let input = json(input)?;
    let node = input.node_id.clone().unwrap_or_else(|| id.node_id.clone());
    let mut read = Read::of(
        Operation::ListRecords,
        &input,
        &["query"],
        &["chat", "chats", "recalled_in"],
    );
    // A list filtered by chats names them, so forgetting one forgets the list.
    let chats = input.chat.iter().chain(&input.chats);
    read.named.extend(chats.map(|chat| Reference {
        node: node.clone(),
        chat: Some(chat.clone()),
        ..Reference::default()
    }));
    if let Some(recalled) = &input.recalled_in {
        read.named.push(Reference {
            node: recalled
                .node_id
                .clone()
                .unwrap_or_else(|| id.node_id.clone()),
            chat: Some(recalled.chat.clone()),
            ..Reference::default()
        });
    }
    let answer = app.store.list_records(&id, input).await.map_err(Into::into);
    asking.answered(&app, &id, read, &answer, |page: &crate::records::Page| {
        let records = page
            .records
            .iter()
            .map(|record| (record.node_id.as_deref(), &record.id));
        (count(page.records.len()), memories(records, &node))
    });
    let mut page = answer?;
    for record in &mut page.records {
        record.redact(app.store.responses());
        app.usage.mark(record);
    }
    let revisions = page
        .records
        .iter_mut()
        .flat_map(|record| &mut record.revisions);
    fit_records(
        client.as_deref(),
        revisions.map(|revision| &mut revision.body),
    );
    Ok(Json(page))
}

pub(super) async fn get_record(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
    asking: Asking,
    client: Option<Extension<Client>>,
    input: Result<Json<crate::records::Get>, JsonRejection>,
) -> Result<Json<crate::records::Record>, ApiError> {
    let input = json(input)?;
    let node = input.node_id.clone().unwrap_or_else(|| id.node_id.clone());
    let read = Read::of(Operation::GetRecord, &input, &[], &["id"]);
    let answer = app.store.get_record(&id, input).await.map_err(Into::into);
    asking.answered(
        &app,
        &id,
        read,
        &answer,
        |record: &crate::records::Record| {
            (
                Some(1),
                memories([(record.node_id.as_deref(), &record.id)], &node),
            )
        },
    );
    let mut record = answer?;
    record.redact(app.store.responses());
    app.usage.mark(&mut record);
    let revisions = record.revisions.iter_mut();
    fit_records(
        client.as_deref(),
        revisions.map(|revision| &mut revision.body),
    );
    Ok(Json(record))
}

/// Memories in answer order, each on the machine named, else on `node`.
pub(super) fn memories<'a>(
    records: impl IntoIterator<Item = (Option<&'a str>, &'a String)>,
    node: &str,
) -> Vec<Reference> {
    records
        .into_iter()
        .enumerate()
        .map(|(rank, (holder, id))| Reference {
            node: holder.unwrap_or(node).to_owned(),
            record: Some(id.clone()),
            rank: u32::try_from(rank).ok(),
            ..Reference::default()
        })
        .collect()
}

pub(super) fn count(length: usize) -> Option<u64> {
    u64::try_from(length).ok()
}

pub(super) async fn view(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
    client: Option<Extension<super::window::Client>>,
    asking: Asking,
    input: Result<Json<protocol::View>, JsonRejection>,
) -> Result<Json<protocol::HistoryWindow>, ApiError> {
    let input = json(input)?;
    if input.context > 1000 || input.id.is_empty() || input.id.len() > 4096 {
        return Err(AppError::usage("invalid view request").into());
    }
    let node = input.node_id.clone();
    let read = Read::of(Operation::View, &input, &[], &["id", "node_id"]);
    let answer = app.store.view(&id, input).await.map_err(Into::into);
    asking.answered(&app, &id, read, &answer, |window| messages(window, &node));
    Ok(masked(&app, client.as_deref(), answer?))
}

pub(super) async fn chat_page(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
    client: Option<Extension<super::window::Client>>,
    asking: Asking,
    input: Result<Json<protocol::ChatPage>, JsonRejection>,
) -> Result<Json<protocol::HistoryWindow>, ApiError> {
    let input = json(input)?;
    if input.limit == 0
        || input.limit > 500
        || input.chat_id.is_empty()
        || input.chat_id.len() > 4096
    {
        return Err(AppError::usage("invalid chat page request").into());
    }
    let node = input.node_id.clone();
    let mut read = Read::of(Operation::ReadChat, &input, &[], &["node_id", "chat_id"]);
    read.named.push(Reference {
        node: node.clone(),
        chat: Some(input.chat_id.clone()),
        ..Reference::default()
    });
    let answer = app.store.chat_page(&id, input).await.map_err(Into::into);
    asking.answered(&app, &id, read, &answer, |window| messages(window, &node));
    Ok(masked(&app, client.as_deref(), answer?))
}

/// The messages a window returned, in order, in its chat on `node`.
fn messages(window: &protocol::HistoryWindow, node: &str) -> (Option<u64>, Vec<Reference>) {
    let Some(chat) = &window.chat else {
        return (count(window.messages.len()), Vec::new());
    };
    let references = window
        .messages
        .iter()
        .enumerate()
        .map(|(rank, message)| Reference {
            node: node.to_owned(),
            chat: Some(chat.chat_id.clone()),
            message: Some(message.id.clone()),
            rank: u32::try_from(rank).ok(),
            ..Reference::default()
        })
        .collect();
    (count(window.messages.len()), references)
}

fn masked(
    app: &App,
    client: Option<&super::window::Client>,
    mut window: protocol::HistoryWindow,
) -> Json<protocol::HistoryWindow> {
    let redaction = app.store.responses();
    super::window::fit_messages(client, &mut window.messages);
    for message in &mut window.messages {
        message.mask_text(|text| redaction.text(text));
        redaction.attachments(&mut message.attachments);
        redaction.tools(&mut message.tools);
    }
    Json(window)
}
