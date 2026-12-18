use super::{Context, MAX_RESULT, Memories, Reader, given, line, parse, read_error};
use axum::{
    Json,
    extract::{Extension, State},
};
use mash_model::redaction::Policy;
use mash_storage::records::{self, Record, Scope};
use std::fmt::Write as _;

pub(super) async fn run(
    context: &Context,
    reader: &mut Reader,
    arguments: &str,
) -> Result<String, String> {
    let input: Memories = parse(arguments)?;
    let words: Vec<_> = given(input.about).map_or_else(Vec::new, |about| {
        about.split_whitespace().map(str::to_lowercase).collect()
    });
    let (records, more) = list(context, input.kind, given(input.chat_id)).await?;
    let mut entries = Vec::new();
    for record in &records {
        let Some(revision) = record
            .revisions
            .iter()
            .find(|revision| revision.revision == record.current_revision)
        else {
            continue;
        };
        let body = &revision.body;
        let known = format!(
            "{} {} {} {}",
            body.statement,
            body.rationale,
            applies_to(record),
            body.details.kind()
        )
        .to_lowercase();
        if !body.statement.is_empty() && words.iter().all(|word| known.contains(word)) {
            entries.push((record, revision));
        }
    }
    if entries.is_empty() {
        return Ok(format!(
            "No saved memory matches, out of {} looked through. Memories hold only what was explicitly saved; search the chats for anything else.",
            records.len()
        ));
    }
    entries.sort_by_key(|(_, revision)| std::cmp::Reverse(revision.recorded_at));
    let skip = input.more.unwrap_or(0);
    let mut shown = format!("{} memories match. Newest first:\n", entries.len());
    if more {
        shown.push_str(
            "This search covered only the first 1000 memories; narrow it for a complete count.\n",
        );
    }
    let mut listed = 0;
    for (record, revision) in entries.iter().skip(skip) {
        let body = &revision.body;
        let mut entry = format!(
            "{} | saved {} | applies to {} | {}",
            body.details.kind(),
            reader.time(revision.recorded_at),
            line(applies_to(record), 200),
            line(&body.statement, 420),
        );
        if !body.rationale.is_empty() {
            let _ = write!(entry, " | why: {}", line(&body.rationale, 220));
        }
        if let Some(evidence) = revision.evidence.first() {
            let _ = write!(entry, " | from chat_id={}", evidence.chat_id);
        }
        if shown.chars().count() + entry.chars().count() > MAX_RESULT - 300 {
            break;
        }
        let _ = writeln!(shown, "m{} | {entry}", reader.remember(&record.id));
        listed += 1;
    }
    let next = skip.saturating_add(listed);
    if next < entries.len() {
        let _ = writeln!(
            shown,
            "{} more are not shown: list again with more={next}, or narrow with kind or about.",
            entries.len() - next
        );
    }
    Ok(shown)
}

async fn list(
    context: &Context,
    kind: Option<records::Kind>,
    chat: Option<String>,
) -> Result<(Vec<Record>, bool), String> {
    let mut found = Vec::new();
    let mut offset = 0;
    while offset < 1_000 {
        let Json(page) = crate::reads::list_records(
            State(context.app.clone()),
            Extension(context.identity.clone()),
            context.asking.clone(),
            None,
            Ok(Json(records::List {
                kind,
                chat: chat.clone(),
                limit: Some(100),
                offset,
                ..Default::default()
            })),
        )
        .await
        .map_err(read_error)?;
        found.extend(page.records.into_iter().map(|mut record| {
            record.redact(Policy::ON);
            record
        }));
        let Some(next) = page.next_offset.filter(|next| *next > offset) else {
            return Ok((found, false));
        };
        offset = next;
    }
    Ok((found, true))
}

fn applies_to(record: &Record) -> &str {
    match &record.scope {
        Scope::Personal => "every project",
        Scope::Repository { identity } => identity,
        Scope::LocalProject { path } => path,
        Scope::Chat { id } => id,
    }
}
