//! Saved records as a list shows them, and the queue of those that need the
//! person.
use super::text::formatting::{json, line, time};
use super::text::safe;
use crate::records::queue;
use serde::Serialize;

/// One record as a list shows it: what it says, where it applies and where
/// it came from. `get_record` has the quotes, history and links.
#[derive(Serialize)]
struct Memory<'a> {
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    node_id: Option<&'a str>,
    kind: &'static str,
    state: String,
    statement: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    rationale: &'a str,
    scope: &'a crate::records::Scope,
    /// The project it belongs to; `scope` is what it was saved under.
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<&'a crate::projects::Reference>,
    review: crate::records::Review,
    recorded_by: &'a str,
    recorded_at: i64,
    revision: i64,
    /// What it is about, when its saver chose one of the topic icons.
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<crate::records::TopicIcon>,
    evidence: Vec<Source<'a>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    evidence_stale: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    conflicted: bool,
    /// Since when it holds and, once replaced or withdrawn, until when (Unix ms).
    #[serde(skip_serializing_if = "Option::is_none")]
    valid_from: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    valid_until: Option<i64>,
    /// In a ranked list: where the query's words were found.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    matched: &'a [crate::records::Field],
    #[serde(skip_serializing_if = "Option::is_none")]
    reads: Option<&'a crate::records::Reads>,
    /// The person's reviews of this revision; `state` and `review` already
    /// read as they decided.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    reviews: &'a [crate::records::review::Applied],
}

/// The message a record cites.
#[derive(Serialize)]
struct Source<'a> {
    chat_id: &'a str,
    message_id: &'a str,
}

impl<'a> Memory<'a> {
    /// The record at its current revision; a record without one is not listed.
    fn of(record: &'a crate::records::Record) -> Option<Self> {
        let revision = record
            .revisions
            .iter()
            .find(|revision| revision.revision == record.current_revision)
            .or_else(|| record.revisions.first())?;
        let state = serde_json::to_value(&revision.body.details)
            .ok()
            .and_then(|details| details.get("state")?.as_str().map(str::to_owned))
            .unwrap_or_default();
        Some(Self {
            id: &record.id,
            node_id: record.node_id.as_deref(),
            kind: revision.body.details.kind(),
            state,
            statement: &revision.body.statement,
            rationale: &revision.body.rationale,
            scope: &record.scope,
            project: record.project.as_ref(),
            review: revision.body.review,
            recorded_by: &revision.body.recorded_by,
            recorded_at: revision.recorded_at,
            revision: revision.revision,
            icon: revision.body.icon.filter(|icon| icon.known()),
            evidence: revision
                .evidence
                .iter()
                .map(|evidence| Source {
                    chat_id: &evidence.chat_id,
                    message_id: &evidence.message_id,
                })
                .collect(),
            evidence_stale: !revision.evidence_current,
            conflicted: record.conflicted,
            valid_from: record.valid_from,
            valid_until: record.valid_until,
            matched: &record.matched,
            reads: record.reads.as_ref(),
            reviews: &record.reviews,
        })
    }
}

#[derive(Serialize)]
pub(super) struct Memories<'a> {
    records: Vec<Memory<'a>>,
    next_offset: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<&'a crate::records::Cursor>,
}

impl<'a> From<&'a crate::records::Page> for Memories<'a> {
    fn from(value: &'a crate::records::Page) -> Self {
        Self {
            records: value.records.iter().filter_map(Memory::of).collect(),
            next_offset: value.next_offset,
            next_cursor: value.next_cursor.as_ref(),
        }
    }
}

pub(super) fn scope(value: &crate::records::Scope) -> String {
    use crate::records::Scope;
    match value {
        Scope::Personal => "personal".into(),
        Scope::Repository { identity } => format!("repository {}", safe(identity)),
        Scope::LocalProject { path } => format!("project {}", safe(path)),
        Scope::Chat { id } => format!("chat {}", safe(id)),
    }
}

/// The list as text.
pub(super) fn text(out: &mut String, page: &crate::records::Page) -> Result<(), serde_json::Error> {
    let value = &Memories::from(page);
    line(
        out,
        &format!("Mash records — {} results", value.records.len()),
    );
    for (index, record) in value.records.iter().enumerate() {
        line(
            out,
            &format!(
                "\n{}. {} · {} · {}",
                index + 1,
                record.kind,
                safe(&record.state),
                scope(record.scope)
            ),
        );
        if let Some(project) = record.project {
            line(out, &format!("  Project: {}", safe(&project.name)));
        }
        line(out, &format!("  Statement: {}", safe(record.statement)));
        if !record.rationale.is_empty() {
            line(out, &format!("  Why: {}", safe(record.rationale)));
        }
        line(
            out,
            &format!(
                "  Recorded: {} by {} · revision {} · {}",
                time(Some(record.recorded_at)),
                safe(record.recorded_by),
                record.revision,
                serde_json::to_string(&record.review)?.trim_matches('"')
            ),
        );
        if record.evidence_stale {
            line(
                out,
                "  Its source messages have changed since it was recorded.",
            );
        }
        if record.conflicted {
            line(out, "  Conflicts with another record; see get_record.");
        }
        if let Some(reads) = record.reads {
            line(
                out,
                &format!(
                    "  Reads: asked for {} times (last {}) · shown by the hook {} times",
                    reads.asked,
                    time(reads.last_asked_at),
                    reads.injected
                ),
            );
        }
        line(out, &format!("  Record: {}", safe(record.id)));
        if let Some(node) = record.node_id {
            line(out, &format!("  Node: {}", safe(node)));
        }
        for source in &record.evidence {
            line(
                out,
                &format!(
                    "  Source: chat {} · message {}",
                    safe(source.chat_id),
                    safe(source.message_id)
                ),
            );
        }
    }
    if value.records.is_empty() {
        line(
            out,
            "No records returned; this does not prove that nothing was decided.",
        );
    }
    if let Some(next) = value.next_offset {
        line(
            out,
            &format!("\nNext offset: {next}. Repeat list_records with this offset for more."),
        );
    }
    if let Some(cursor) = value.next_cursor {
        json(out, "Next cursor", cursor)?;
    }
    line(
        out,
        "get_record has each record's quotes, history and links.",
    );
    Ok(())
}

/// The queue in brief: each item's reason and its records as a list shows
/// them.
#[derive(Serialize)]
pub(super) struct NeedsReview<'a> {
    items: Vec<QueueItem<'a>>,
    total: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    scan_limited: bool,
    queue_revision: &'a str,
}

#[derive(Serialize)]
struct QueueItem<'a> {
    reason: queue::Reason,
    since: i64,
    records: Vec<Memory<'a>>,
}

impl<'a> From<&'a queue::Response> for NeedsReview<'a> {
    fn from(value: &'a queue::Response) -> Self {
        let item = |item: &'a queue::Item| QueueItem {
            reason: item.reason,
            since: item.since,
            records: item
                .records
                .iter()
                .filter_map(|entry| Memory::of(&entry.record))
                .collect(),
        };
        Self {
            items: value.items.iter().map(item).collect(),
            total: value.total,
            scan_limited: value.scan_limited,
            queue_revision: &value.queue_revision,
        }
    }
}
