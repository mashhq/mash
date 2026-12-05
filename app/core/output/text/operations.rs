//! Readable evidence and mutation results; no parsing of serialized response maps.
use super::{json, line, safe, time};
use crate::core::models::{IndexResponse, ViewResponse};

pub(super) fn view(out: &mut String, value: &ViewResponse) -> Result<(), serde_json::Error> {
    line(
        out,
        &format!(
            "Mash view — {} · {} messages",
            safe(&value.id),
            value.messages.len()
        ),
    );
    if let Some(chat) = &value.chat {
        line(
            out,
            &format!(
                "Chat: {} · {} messages · omitted before: {} · omitted after: {}",
                safe(&chat.chat_id),
                chat.message_count,
                chat.omitted_before,
                chat.omitted_after
            ),
        );
    }
    if let Some(notice) = &value.notice {
        line(out, &format!("Notice: {}", safe(notice)));
    }
    for message in &value.messages {
        line(
            out,
            &format!(
                "\nMessage: {} · {} · ordinal={} · {}",
                safe(&message.id),
                message.role.as_str(),
                message.ordinal,
                time(message.created_at)
            ),
        );
        line(out, "Complete archived message:");
        for part in message.content.split('\n') {
            line(out, &format!("  | {}", safe(part)));
        }
        if !message.attachments.is_empty() {
            attachments(
                out,
                &crate::attachments::Listing {
                    message_id: message.id.clone(),
                    attachments: message.attachments.clone(),
                },
            )?;
        }
        tools(out, &message.tools);
    }
    Ok(())
}

/// Tool identities and outcomes; their inputs and outputs are in the message text.
fn tools(out: &mut String, value: &crate::tools::Activity) {
    let label = |value: Option<&str>| value.map_or_else(|| "unrecorded".to_owned(), safe);
    for call in &value.tool_calls {
        line(
            out,
            &format!(
                "Tool call: {} · call_id={}",
                label(call.name.as_deref()),
                label(call.call_id.as_deref())
            ),
        );
    }
    for result in &value.tool_results {
        let error = match result.is_error {
            Some(true) => "true",
            Some(false) => "false",
            None => "unrecorded",
        };
        line(
            out,
            &format!(
                "Tool result: call_id={} · is_error={error}",
                label(result.call_id.as_deref())
            ),
        );
    }
}

pub(super) fn publication(
    out: &mut String,
    value: &crate::shared::Publication,
) -> Result<(), serde_json::Error> {
    let value = value.summary();
    json(out, "Shared publication", &value.state)?;
    super::warning(out, "shared publication", value.error);
    Ok(())
}

pub(super) fn index(out: &mut String, value: &IndexResponse) -> Result<(), serde_json::Error> {
    line(
        out,
        &format!(
            "Mash index — {} sources uploaded, {} unchanged",
            value.summary.uploaded_sources, value.summary.unchanged_sources
        ),
    );
    line(
        out,
        &format!(
            "{} sources scanned, {} rejected · history revision {}",
            value.summary.scanned_sources,
            value.summary.rejected_sources,
            value.summary.history_revision
        ),
    );
    line(out, &format!("Total time: {} ms", value.total_milliseconds));
    if value.summary.malformed_records > 0 {
        json(out, "Record diagnostics", &value.summary.record_diagnostics)?;
    }
    if value.needs_retry() {
        line(
            out,
            "Some source scans are incomplete. Review the diagnostics and run mash index again.",
        );
    }
    Ok(())
}

fn counts(out: &mut String, value: &crate::export::HistoryCounts) {
    line(
        out,
        &format!(
            "Silver data: {} chats, {} messages · {} attachment files, {} bytes",
            value.chats, value.messages, value.attachment_files, value.attachment_bytes
        ),
    );
}

pub(super) fn exported(
    out: &mut String,
    value: &crate::export::Exported,
) -> Result<(), serde_json::Error> {
    line(
        out,
        &format!(
            "Mash silver exported to {}",
            safe(&value.directory.display().to_string())
        ),
    );
    line(out, &format!("Format version: {}", value.format_version));
    counts(out, &value.counts);
    json(out, "Silver", &value.silver)
}

pub(super) fn imported(
    out: &mut String,
    value: &crate::export::Imported,
) -> Result<(), serde_json::Error> {
    line(
        out,
        &format!(
            "Mash silver imported into {}",
            safe(&value.database.display().to_string())
        ),
    );
    counts(out, &value.counts);
    line(out, &format!("Search ready: {}", value.search_ready));
    json(out, "Silver", &value.silver)?;
    json(out, "Next action", &value.recommended_action)
}

pub(super) fn attachments(
    out: &mut String,
    value: &crate::attachments::Listing,
) -> Result<(), serde_json::Error> {
    line(
        out,
        &format!(
            "Mash attachments — message {} · {} files",
            safe(&value.message_id),
            value.attachments.len()
        ),
    );
    for attachment in &value.attachments {
        line(
            out,
            &format!(
                "  {} · {} · {}",
                safe(&attachment.id),
                safe(&attachment.name),
                safe(&attachment.media_type)
            ),
        );
        json(out, "    Availability", &attachment.availability)?;
        json(out, "    Bytes", &attachment.bytes)?;
        json(out, "    Digest", &attachment.digest)?;
        line(out, &format!("    Redacted: {}", attachment.redacted));
    }
    if !value.attachments.is_empty() {
        line(
            out,
            "Use get_attachment with these message/attachment IDs and the same shared node scope as this request.",
        );
    }
    Ok(())
}
