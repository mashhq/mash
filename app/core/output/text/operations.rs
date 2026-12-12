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
    if let Some(chapters) = &value.chapters {
        super::chapters::outline(out, chapters);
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

pub(super) fn service_started(out: &mut String, value: &crate::core::stack::StartResponse) {
    line(
        out,
        &format!(
            "The Mash service {} is running at {}.",
            safe(&value.version),
            safe(&value.url)
        ),
    );
    line(
        out,
        &format!(
            "This computer is {}/{}; its token is saved for Mash as {}.",
            safe(&value.group_id),
            safe(&value.node_id),
            safe(&value.token_env)
        ),
    );
    line(
        out,
        &format!(
            "Settings and credentials: {}",
            safe(&value.directory.display().to_string())
        ),
    );
    line(out, "Next: mash init");
}

pub(super) fn insights_runtime(out: &mut String, value: &crate::core::stack::insights::Response) {
    use crate::core::stack::insights::Outcome;
    let megabytes = (value.environment_bytes + value.python_bytes + value.uv_bytes) / 1_000_000;
    line(
        out,
        &match value.outcome {
            Outcome::Installed => format!(
                "The Mash Insights runtime {} is installed.",
                safe(&value.version)
            ),
            Outcome::Upgraded => format!(
                "The Mash Insights runtime was upgraded to {}.",
                safe(&value.version)
            ),
            Outcome::Repaired => format!(
                "The Mash Insights runtime {} was repaired.",
                safe(&value.version)
            ),
            Outcome::Current => format!(
                "The Mash Insights runtime {} is already installed; nothing changed.",
                safe(&value.version)
            ),
            Outcome::Removed => format!(
                "The Mash Insights runtime was removed, freeing {megabytes} MB. Saved reports were kept."
            ),
            Outcome::NotInstalled => {
                "No Mash Insights runtime is installed here; nothing changed.".to_owned()
            }
        },
    );
    if let Some(directory) = &value.directory {
        line(
            out,
            &format!(
                "It is in {} and takes {megabytes} MB with its Python.",
                safe(&directory.display().to_string())
            ),
        );
    }
    if value.restarted {
        line(out, "The Mash service was restarted.");
    }
}

pub(super) fn exported(
    out: &mut String,
    value: &crate::core::archive::Exported,
) -> Result<(), serde_json::Error> {
    line(
        out,
        &format!(
            "Mash history exported to {}",
            safe(&value.directory.display().to_string())
        ),
    );
    json(out, "Archive", &value.manifest)
}

pub(super) fn imported(
    out: &mut String,
    value: &crate::core::archive::Imported,
) -> Result<(), serde_json::Error> {
    line(
        out,
        &format!("Mash history imported for machine {}", safe(&value.machine)),
    );
    line(out, &format!("Search ready: {}", value.search_ready));
    json(out, "Receipt", &value.receipt)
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
