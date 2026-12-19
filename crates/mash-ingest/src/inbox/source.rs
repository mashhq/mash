//! One concrete file adapter for the versioned custom-agent inbox.
use super::{decode, format};
use crate::{AppError, Chat, HistorySource, ParsedFile, SourceIdentity, discovery::Discovery};
use mash_model::{platform::durable, provider::Provider};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// A custom source is exactly inbox/exporter/file, never a recursive tree or
/// a symbolic link. Files and exporter counts are bounded before parsing.
pub fn discover(roots: &[PathBuf], authoritative: bool) -> Result<Discovery, AppError> {
    discover_except(roots, authoritative, &BTreeSet::new())
}

pub fn discover_except(
    roots: &[PathBuf],
    authoritative: bool,
    retired_inboxes: &BTreeSet<String>,
) -> Result<Discovery, AppError> {
    let mut sources = Vec::new();
    let mut exporters = 0;
    let mut complete = true;
    for root in roots {
        if !root.exists() {
            if authoritative {
                return Err(AppError::configuration(
                    "configured custom inbox is missing",
                ));
            }
            complete = false;
            continue;
        }
        if root
            .symlink_metadata()
            .map_err(AppError::io)?
            .file_type()
            .is_symlink()
            || !root.is_dir()
        {
            return Err(AppError::configuration(
                "custom inbox must be a directory, not a link",
            ));
        }
        for (index, folder) in std::fs::read_dir(root).map_err(AppError::io)?.enumerate() {
            if index >= format::MAX_EXPORTERS * 4 {
                return Err(AppError::usage(
                    "custom inbox has too many directory entries",
                ));
            }
            let folder = folder.map_err(AppError::io)?;
            let name = folder.file_name();
            let Some(name) = name.to_str().filter(|name| format::valid_exporter(name)) else {
                continue;
            };
            if retired_inboxes.contains(name) {
                continue;
            }
            if !folder.file_type().map_err(AppError::io)?.is_dir() {
                continue;
            }
            exporters += 1;
            if exporters > format::MAX_EXPORTERS {
                return Err(AppError::usage("custom inbox exceeds 128 exporters"));
            }
            let mut chats = 0;
            for (index, entry) in std::fs::read_dir(folder.path())
                .map_err(AppError::io)?
                .enumerate()
            {
                if index >= format::MAX_CHATS * 3 + 128 {
                    return Err(AppError::usage(format!(
                        "custom exporter {name} has too many directory entries"
                    )));
                }
                let entry = entry.map_err(AppError::io)?;
                if !entry.file_type().map_err(AppError::io)?.is_file() {
                    continue;
                }
                let path = entry.path();
                if !matches!(
                    path.extension().and_then(|value| value.to_str()),
                    Some("json" | "jsonl")
                ) {
                    continue;
                }
                if path
                    .file_name()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| value.starts_with('.'))
                {
                    continue;
                }
                chats += 1;
                if chats > format::MAX_CHATS {
                    return Err(AppError::usage(format!(
                        "custom exporter {name} exceeds 10,000 chats"
                    )));
                }
                sources.push(HistorySource::file(path));
            }
        }
    }
    sources.sort_by(|left, right| left.identity.path.cmp(&right.identity.path));
    sources.dedup_by(|left, right| left.identity == right.identity);
    Ok(Discovery { sources, complete })
}

pub fn parse(path: &Path) -> Result<ParsedFile, AppError> {
    if path.metadata().map_err(AppError::io)?.len() > format::MAX_BYTES {
        return Err(AppError::usage("inbox file exceeds 256 MiB"));
    }
    let exporter = exporter(path)?;
    let bytes = durable::read(
        path,
        usize::try_from(format::MAX_BYTES)
            .map_err(|_| AppError::internal("inbox byte limit is out of range"))?,
    )
    .map_err(AppError::io)?;
    let export = decode(
        &bytes,
        exporter,
        path.extension().is_some_and(|value| value == "jsonl"),
    )?;
    normalized(path, exporter, export)
}

pub(super) fn exporter(path: &Path) -> Result<&str, AppError> {
    path.parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .filter(|name| format::valid_exporter(name))
        .ok_or_else(|| AppError::usage("inbox source has no valid exporter directory"))
}

pub(super) fn normalized(
    path: &Path,
    exporter: &str,
    export: super::Export,
) -> Result<ParsedFile, AppError> {
    let metadata = export.header.chat;
    let mut delivery = metadata.origin;
    if let Some(previous) = delivery
        .as_mut()
        .and_then(|value| value.continued_from.as_mut())
    {
        *previous = format::namespaced(exporter, previous);
    }
    let mut subagent = metadata.subagent;
    if let Some(parent) = subagent
        .as_mut()
        .and_then(|value| value.parent_chat_id.as_mut())
    {
        *parent = format::namespaced(exporter, parent);
    }
    let mut messages = export.messages;
    for message in &mut messages {
        format::namespace_message(exporter, &metadata.id, message);
    }
    let messages = crate::messages::Messages::stage(messages)?;
    let summary = messages.summary()?;
    Ok(ParsedFile {
        chat: Some(Chat {
            id: format::namespaced(exporter, &metadata.id),
            provider: Provider::Custom,
            source: SourceIdentity::file(path),
            claude_lineage: None,
            origin: crate::subagent::Origin {
                delivery,
                ..crate::subagent::Origin::of(subagent)
            },
            title_origin: None,
            timestamp_origins: None,
            project: metadata.project,
            repository: metadata.repository,
            title: metadata.title.or(summary.title),
            created_at: metadata.created_at.or(summary.created_at),
            updated_at: metadata.updated_at.or(summary.updated_at),
            messages,
        }),
        malformed_records: 0,
        first_record_issue: None,
    })
}
