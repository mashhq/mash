//! Parse independent snapshots concurrently and stream each in scan order.
use super::{Reply, cache::Cache};
use mash_ingest::{
    HistorySource, ParsedFile, Parser, SourceStamp, codex_session_source,
    connector::{self, Event, Failure, MAX_PARALLEL_READS, PendingRead, ReadOutcome, Source},
    ingestion, parse_source_with_retries, resume,
};
use mash_model::{AppError, provider::Provider};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Write},
};

const BATCH_ROWS: usize = 32;
const BATCH_TEXT_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy)]
pub(super) enum Revision {
    Exact,
    Current,
}

impl Revision {
    fn accepts(self, requested: &Source, observed: &Source) -> bool {
        match self {
            Self::Exact => requested == observed,
            Self::Current => requested.key == observed.key,
        }
    }
}

pub(super) fn identity(provider: Provider, history: &HistorySource, stamp: &SourceStamp) -> Source {
    let (size_bytes, revision) = stamp.checkpoint();
    Source {
        key: ingestion::Source::from_native(provider, &history.identity).key,
        revision: revision.to_owned(),
        size_bytes: Some(size_bytes),
        activity_ns: Some(stamp.activity_ns.unwrap_or(stamp.modified_ns)),
    }
}

pub(super) fn one(
    provider: Provider,
    source: &Source,
    history: Option<&HistorySource>,
    request_id: u64,
    cache: Option<&Cache>,
    reply: &mut Reply<impl Write>,
) -> io::Result<()> {
    emit(
        provider,
        source,
        request_id,
        parse(provider, source, history, cache, Revision::Exact),
        Revision::Exact,
        reply,
    )
}

pub(super) fn batch(
    provider: Provider,
    reads: &[PendingRead],
    sources: &BTreeMap<String, HistorySource>,
    cache: Option<&Cache>,
    revision: Revision,
    reply: &mut Reply<impl Write>,
) -> io::Result<()> {
    let mut keys = BTreeSet::new();
    let mut requests = BTreeSet::new();
    if !(1..=MAX_PARALLEL_READS).contains(&reads.len())
        || reads
            .iter()
            .any(|read| !keys.insert(&read.source.key) || !requests.insert(read.request_id))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid reader batch",
        ));
    }
    std::thread::scope(|scope| {
        let tasks = reads
            .iter()
            .map(|read| {
                std::thread::Builder::new().spawn_scoped(scope, || {
                    parse(
                        provider,
                        &read.source,
                        sources.get(&read.source.key),
                        cache,
                        revision,
                    )
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        for (request, task) in reads.iter().zip(tasks) {
            let parsed = task
                .join()
                .map_err(|_| io::Error::other("history reader thread failed"))?;
            emit(
                provider,
                &request.source,
                request.request_id,
                parsed,
                revision,
                reply,
            )?;
            reply.flush()?;
        }
        Ok(())
    })
}

struct Prepared<'a> {
    history: &'a HistorySource,
    stamp: SourceStamp,
    parsed: ParsedFile,
    inbox_problem: Option<String>,
}

fn parse<'a>(
    provider: Provider,
    accepted: &Source,
    history: Option<&'a HistorySource>,
    cache: Option<&Cache>,
    revision: Revision,
) -> Result<Prepared<'a>, Failure> {
    let history = history.ok_or(Failure::SourceChanged)?;
    let mut stamp = SourceStamp::file(0, 0);
    if matches!(revision, Revision::Exact) {
        stamp = history.stamp().map_err(|error| read_failure(&error))?;
        if !revision.accepts(accepted, &identity(provider, history, &stamp)) {
            return Err(Failure::SourceChanged);
        }
    }
    let (parsed, inbox_problem) =
        match parse_history(history, &mut stamp, provider, &accepted.key, cache) {
            Ok(parsed) => (parsed, None),
            Err(error)
                if provider == Provider::Custom
                    && error.error.kind == mash_model::ErrorKind::Usage =>
            {
                stamp
                    .verify(&history.identity)
                    .map_err(|error| read_failure(&error))?;
                (
                    ParsedFile {
                        chat: None,
                        malformed_records: 0,
                        first_record_issue: Some(
                            mash_model::diagnostics::RecordIssue::unsupported(
                                provider,
                                &history.identity.path,
                            ),
                        ),
                    },
                    Some(error.error.message.chars().take(1024).collect()),
                )
            }
            Err(error) => return Err(read_failure(&error)),
        };
    if provider == Provider::Codex
        && let Some(session) = history.identity.session.as_deref()
    {
        confirm_codex_revision(history, session, &mut stamp)?;
    }
    Ok(Prepared {
        history,
        stamp,
        parsed,
        inbox_problem,
    })
}

fn read_failure(error: &AppError) -> Failure {
    match error.error.kind {
        mash_model::ErrorKind::SourceChanged => Failure::SourceChanged,
        _ => Failure::ReadFailed,
    }
}

fn confirm_codex_revision(
    history: &HistorySource,
    session: &str,
    stamp: &mut SourceStamp,
) -> Result<(), Failure> {
    let current = codex_session_source(&history.identity.path, session)
        .map_err(|_| Failure::ReadFailed)?
        .filter(|current| current.identity == history.identity)
        .ok_or(Failure::SourceChanged)?;
    // The logical content token came from discovery. Match a freshly read
    // token to the same physical snapshot as the parsed messages.
    stamp
        .verify(&history.identity)
        .map_err(|_| Failure::SourceChanged)?;
    stamp.content = current.content;
    stamp.activity_ns = current.activity_ns;
    Ok(())
}

fn parse_history(
    history: &HistorySource,
    stamp: &mut SourceStamp,
    provider: Provider,
    key: &str,
    cache: Option<&Cache>,
) -> Result<ParsedFile, AppError> {
    if let Some(cache) = cache.filter(|_| resume::applies(history, provider)) {
        match cache.parse(key, history, stamp, provider) {
            result @ Ok(_) => return result,
            Err(error) if error.error.kind == mash_model::ErrorKind::SourceChanged => {
                return Err(error);
            }
            Err(_) => {}
        }
    }
    parse_source_with_retries(history, stamp, Parser::Native(provider))
}

fn emit(
    provider: Provider,
    accepted: &Source,
    request_id: u64,
    prepared: Result<Prepared<'_>, Failure>,
    revision: Revision,
    reply: &mut Reply<impl Write>,
) -> io::Result<()> {
    let Prepared {
        history,
        stamp,
        parsed,
        inbox_problem,
    } = match prepared {
        Ok(prepared) => prepared,
        Err(failure) => return reply.failed(Some(request_id), failure),
    };
    let observed = identity(provider, history, &stamp);
    // Both parsers verify the stamp before and after consuming the source.
    // A current snapshot can still be published if the source grows after
    // that verification, even while the preceding batch reply is draining.
    if !revision.accepts(accepted, &observed)
        || matches!(revision, Revision::Exact) && stamp.verify(&history.identity).is_err()
    {
        return reply.failed(Some(request_id), Failure::SourceChanged);
    }
    let outcome = match parsed.chat {
        Some(chat) => {
            emit_chat(&chat, request_id, reply)?;
            ReadOutcome::Complete
        }
        _ if parsed.malformed_records > 0 || parsed.first_record_issue.is_some() => {
            ReadOutcome::Incomplete
        }
        _ => ReadOutcome::Empty,
    };
    if let Some(reason) = inbox_problem {
        reply.send(&Event::InboxReadProblem { request_id, reason })?;
    }
    reply.send(&Event::ReadFinished {
        request_id,
        source: observed,
        outcome,
        malformed_records: parsed.malformed_records,
        first_record_issue: parsed.first_record_issue,
    })
}

fn emit_chat(
    chat: &mash_ingest::Chat,
    request_id: u64,
    reply: &mut Reply<impl Write>,
) -> io::Result<()> {
    let metadata = ingestion::Chat::from_parsed(chat).map_err(read_error)?;
    let mut metadata = connector::Chat::from(metadata);
    if let Some(lineage) = &chat.claude_lineage {
        metadata.lineage.clone_from(lineage);
    }
    reply.send(&Event::Chat {
        request_id,
        chat: Box::new(metadata),
    })?;
    let mut rows = Vec::new();
    let mut text_bytes = 0;
    for row in chat.messages.rows().map_err(read_error)? {
        let row = row.map_err(read_error)?;
        text_bytes += row.content.len() + row.dialogue_text.as_ref().map_or(0, String::len);
        rows.push(row.into_owned());
        if rows.len() == BATCH_ROWS || text_bytes >= BATCH_TEXT_BYTES {
            reply.send(&Event::Messages {
                request_id,
                rows: std::mem::take(&mut rows),
            })?;
            text_bytes = 0;
        }
    }
    if !rows.is_empty() {
        reply.send(&Event::Messages { request_id, rows })?;
    }
    Ok(())
}

fn read_error(_: AppError) -> io::Error {
    io::Error::other("could not read agent history")
}
