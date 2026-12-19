//! The separately shipped reader program. Each process runs one agent reader.

use mash_ingest::{
    HistorySource,
    connector::{self, Event, Failure, Request},
    discovery,
};
use mash_model::provider::Provider;
use std::{
    collections::BTreeMap,
    io::{self, BufWriter, Read, Write},
    path::PathBuf,
    process::ExitCode,
};

#[path = "agent_connector/cache.rs"]
mod cache;
#[path = "agent_connector/read.rs"]
mod read;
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
        read_batch: true,
        parse_cache: cache::Cache::supported(provider),
    })?;
    reply.flush()?;
    serve_requests(provider, input, reply)
}

fn serve_requests(
    provider: Provider,
    mut input: impl Read,
    mut reply: Reply<impl Write>,
) -> io::Result<()> {
    let mut roots = None;
    let mut sources = BTreeMap::new();
    let mut watcher = None;
    let mut parse_cache = None;
    while let Some(request) = connector::receive(&mut input)? {
        match request {
            Request::Configure {
                roots: configured,
                authoritative,
            } => {
                watcher = None;
                parse_cache = None;
                roots = Some((configured, authoritative));
                sources.clear();
                reply.send(&Event::Configured {})?;
            }
            Request::SetParseCache { directory } => {
                drop(parse_cache.take());
                parse_cache = roots
                    .as_ref()
                    .and_then(|_| cache::Cache::open(&directory, provider));
                reply.send(&Event::ParseCacheConfigured {
                    enabled: parse_cache.is_some(),
                })?;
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
                read::one(
                    provider,
                    &source,
                    sources.get(&source.key),
                    request_id,
                    parse_cache.as_ref(),
                    &mut reply,
                )?;
            }
            Request::ReadBatch { reads } => {
                read::batch(provider, &reads, &sources, parse_cache.as_ref(), &mut reply)?;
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
        let source = read::identity(provider, &history, &stamp);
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
