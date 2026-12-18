//! The separately shipped reader program. Each process runs one agent reader.

use mash_ingest::{
    HistorySource, Parser, SourceStamp,
    connector::{self, Event, Failure, ReadOutcome, Request, Source},
    discovery, ingestion, parse_source_with_retries,
};
use mash_model::{AppError, provider::Provider};
use std::{
    collections::BTreeMap,
    io::{self, BufWriter, Read, Write},
    path::PathBuf,
    process::ExitCode,
};

const BATCH_ROWS: usize = 32;
const BATCH_TEXT_BYTES: usize = 256 * 1024;
#[path = "agent_connector/watch.rs"]
mod watch;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(name), None) = (args.next(), args.next()) else {
        eprintln!("expected one agent reader name");
        return ExitCode::FAILURE;
    };
    let Some(provider) = Provider::ALL
        .iter()
        .copied()
        .find(|provider| *provider != Provider::Custom && name == provider.as_str())
    else {
        eprintln!("unknown agent reader");
        return ExitCode::FAILURE;
    };
    if let Err(error) = serve(
        provider,
        io::stdin().lock(),
        BufWriter::new(io::stdout().lock()),
    ) {
        eprintln!("history connector stopped: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn serve(provider: Provider, mut input: impl Read, output: impl Write) -> io::Result<()> {
    let mut reply = Reply {
        output,
        buffer: Vec::new(),
    };
    let Some(first) = connector::receive(&mut input)? else {
        return Ok(());
    };
    if !matches!(
        first,
        Request::Hello {
            version: connector::VERSION
        }
    ) {
        reply.failed(None, Failure::IncompatibleProtocol)?;
        return reply.flush();
    }
    reply.send(&Event::Hello {
        version: connector::VERSION,
        watch: true,
    })?;
    reply.flush()?;

    let mut roots = None;
    let mut sources = BTreeMap::new();
    let mut watcher = None;
    while let Some(request) = connector::receive(&mut input)? {
        match request {
            Request::Configure {
                roots: configured,
                authoritative,
            } => {
                watcher = None;
                roots = Some((configured, authoritative));
                sources.clear();
                reply.send(&Event::Configured {})?;
            }
            Request::Scan {
                request_id,
                sessions,
            } => match &roots {
                Some((configured, authoritative)) => {
                    let reach =
                        sessions.map_or_else(discovery::Reach::default, discovery::Reach::Sessions);
                    sources = scan(
                        provider,
                        configured,
                        *authoritative,
                        &reach,
                        request_id,
                        &mut reply,
                    )?;
                }
                None => reply.failed(Some(request_id), Failure::InvalidConfiguration)?,
            },
            Request::Read { request_id, source } => {
                read(
                    provider,
                    &source,
                    sources.get(&source.key),
                    request_id,
                    &mut reply,
                )?;
            }
            Request::Watch { enabled } => {
                let result = if enabled {
                    roots.as_ref().map_or_else(
                        || Err(io::Error::other("configure roots before watching")),
                        |(roots, _)| watch::Subscription::start(provider, roots).map(Some),
                    )
                } else {
                    Ok(None)
                };
                match result {
                    Ok(subscription) => {
                        watcher = subscription;
                        reply.send(&Event::Watching {})?;
                    }
                    Err(_) => reply.failed(None, Failure::InvalidConfiguration)?,
                }
            }
            Request::WaitForChange {} => match watcher.as_mut() {
                Some(subscription) => match subscription.wait() {
                    Ok(changed) => reply.send(&Event::Change { changed })?,
                    Err(_) => reply.failed(None, Failure::ReadFailed)?,
                },
                None => reply.failed(None, Failure::InvalidConfiguration)?,
            },
            Request::Stop {} => break,
            Request::Hello { .. } => reply.failed(None, Failure::InvalidConfiguration)?,
        }
        reply.flush()?;
    }
    Ok(())
}

struct Reply<W> {
    output: W,
    buffer: Vec<u8>,
}

impl<W: Write> Reply<W> {
    fn send(&mut self, event: &Event) -> io::Result<()> {
        connector::send(&mut self.output, &mut self.buffer, event)
    }

    fn failed(&mut self, request_id: Option<u64>, reason: Failure) -> io::Result<()> {
        self.send(&Event::Failed { request_id, reason })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

fn scan(
    provider: Provider,
    roots: &[PathBuf],
    authoritative: bool,
    reach: &discovery::Reach,
    request_id: u64,
    reply: &mut Reply<impl Write>,
) -> io::Result<BTreeMap<String, HistorySource>> {
    let Ok(discovery) = discovery::discover_history_files(provider, roots, authoritative) else {
        reply.failed(Some(request_id), Failure::ReadFailed)?;
        return Ok(BTreeMap::new());
    };
    let mut complete = discovery.complete;
    let mut sources = BTreeMap::new();
    for history in discovery
        .sources
        .into_iter()
        .filter(|source| reach.reads(provider, source))
    {
        let Ok(stamp) = history.stamp() else {
            complete = false;
            continue;
        };
        let source = identity(provider, &history, &stamp);
        let std::collections::btree_map::Entry::Vacant(slot) = sources.entry(source.key.clone())
        else {
            complete = false;
            continue;
        };
        slot.insert(history);
        reply.send(&Event::Source { request_id, source })?;
    }
    reply.send(&Event::ScanFinished {
        request_id,
        complete,
    })?;
    Ok(sources)
}

fn identity(provider: Provider, history: &HistorySource, stamp: &SourceStamp) -> Source {
    let (size_bytes, revision) = stamp.checkpoint();
    Source {
        key: ingestion::Source::from_native(provider, &history.identity).key,
        revision: revision.to_owned(),
        size_bytes: Some(size_bytes),
        activity_ns: Some(stamp.activity_ns.unwrap_or(stamp.modified_ns)),
    }
}

fn read(
    provider: Provider,
    accepted: &Source,
    history: Option<&HistorySource>,
    request_id: u64,
    reply: &mut Reply<impl Write>,
) -> io::Result<()> {
    let Some(history) = history else {
        return reply.failed(Some(request_id), Failure::SourceChanged);
    };
    let Ok(mut stamp) = history.stamp() else {
        return reply.failed(Some(request_id), Failure::ReadFailed);
    };
    if *accepted != identity(provider, history, &stamp) {
        return reply.failed(Some(request_id), Failure::SourceChanged);
    }
    let Ok(parsed) = parse_source_with_retries(history, &mut stamp, Parser::Native(provider))
    else {
        return reply.failed(Some(request_id), Failure::ReadFailed);
    };
    if *accepted != identity(provider, history, &stamp) || stamp.verify(&history.identity).is_err()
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
    reply.send(&Event::ReadFinished {
        request_id,
        source: identity(provider, history, &stamp),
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
