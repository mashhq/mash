//! The separately shipped reader program. Each process runs one agent reader.

use mash_ingest::{
    HistorySource,
    connector::{self, Event, Failure, Request},
    discovery,
};
use mash_model::provider::Provider;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    io::{self, BufWriter, Read, Write},
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex},
};

#[path = "agent_connector/cache.rs"]
mod cache;
#[path = "agent_connector/read.rs"]
mod read;
#[path = "agent_connector/watch.rs"]
mod watch;

fn main() -> ExitCode {
    let Some(reader) = Reader::from_args(std::env::args_os().skip(1)) else {
        eprintln!("invalid history reader arguments");
        return ExitCode::FAILURE;
    };
    if let Err(error) = serve(&reader, io::stdin().lock(), BufWriter::new(io::stdout())) {
        eprintln!("history connector stopped: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

struct Reader {
    provider: Provider,
    retired_exporters: BTreeSet<String>,
}

impl Reader {
    fn from_args(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        let name = args.next()?;
        if name == "legacy-inbox" {
            let mut retired_exporters = BTreeSet::new();
            for name in args {
                let name = name.into_string().ok()?;
                if !mash_model::provider::valid_exporter(&name)
                    || retired_exporters.len() == mash_ingest::inbox::format::MAX_EXPORTERS
                    || !retired_exporters.insert(name)
                {
                    return None;
                }
            }
            return Some(Self {
                provider: Provider::Custom,
                retired_exporters,
            });
        }
        let provider = Provider::ALL
            .iter()
            .copied()
            .find(|provider| *provider != Provider::Custom && name == provider.as_str())?;
        args.next().is_none().then_some(Self {
            provider,
            retired_exporters: BTreeSet::new(),
        })
    }

    fn discover(
        &self,
        roots: &[PathBuf],
        authoritative: bool,
    ) -> Result<discovery::Discovery, mash_model::AppError> {
        if self.provider == Provider::Custom {
            return mash_ingest::inbox::discover_except(
                roots,
                authoritative,
                &self.retired_exporters,
            );
        }
        discovery::discover_history_files(self.provider, roots, authoritative)
    }
}

fn serve(
    reader: &Reader,
    mut input: impl Read,
    output: impl Write + Send + 'static,
) -> io::Result<()> {
    let mut reply = Reply {
        output: Arc::new(Mutex::new(output)),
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
        parse_cache: cache::Cache::supported(reader.provider),
        watch_push: true,
        read_current: true,
    })?;
    reply.flush()?;
    serve_requests(reader, input, reply)
}

fn serve_requests(
    reader: &Reader,
    mut input: impl Read,
    mut reply: Reply<impl Write + Send + 'static>,
) -> io::Result<()> {
    let provider = reader.provider;
    let mut roots = None;
    let mut sources = BTreeMap::new();
    let mut watcher = None;
    let mut push = None;
    let mut parse_cache = None;
    while let Some(request) = connector::receive(&mut input)? {
        match request {
            Request::Configure {
                roots: configured,
                authoritative,
            } => {
                watcher = None;
                push = None;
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
                        reader,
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
                read::batch(
                    provider,
                    &reads,
                    &sources,
                    parse_cache.as_ref(),
                    read::Revision::Exact,
                    &mut reply,
                )?;
            }
            Request::ReadCurrent { reads } => {
                read::batch(
                    provider,
                    &reads,
                    &sources,
                    parse_cache.as_ref(),
                    read::Revision::Current,
                    &mut reply,
                )?;
            }
            Request::Watch { enabled } => {
                push = None;
                let roots = roots.as_ref().map(|(paths, _)| paths.as_slice());
                configure_watch(provider, roots, enabled, &mut watcher, &mut reply)?;
            }
            Request::WatchPush {} => {
                watcher = None;
                let roots = roots.as_ref().map(|(paths, _)| paths.as_slice());
                configure_push(provider, roots, &mut push, &mut reply)?;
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

fn configure_watch(
    provider: Provider,
    roots: Option<&[PathBuf]>,
    enabled: bool,
    watcher: &mut Option<watch::Subscription>,
    reply: &mut Reply<impl Write>,
) -> io::Result<()> {
    if enabled {
        let Some(subscription) =
            roots.and_then(|roots| watch::Subscription::start(provider, roots).ok())
        else {
            return reply.failed(None, Failure::InvalidConfiguration);
        };
        *watcher = Some(subscription);
    } else {
        *watcher = None;
    }
    reply.send(&Event::Watching {})
}

fn configure_push(
    provider: Provider,
    roots: Option<&[PathBuf]>,
    push: &mut Option<watch::Push>,
    reply: &mut Reply<impl Write + Send + 'static>,
) -> io::Result<()> {
    if push.is_none()
        && let Some(roots) = roots
    {
        *push = start_push(provider, roots, reply)?;
    }
    if push.is_some() {
        reply.send(&Event::Watching {})
    } else {
        reply.failed(None, Failure::InvalidConfiguration)
    }
}

struct Reply<W> {
    output: Arc<Mutex<W>>,
    buffer: Vec<u8>,
}

impl<W: Write> Reply<W> {
    fn send(&mut self, event: &Event) -> io::Result<()> {
        let prefix = connector::encode_payload(&mut self.buffer, event)?;
        let mut output = self
            .output
            .lock()
            .map_err(|_| io::Error::other("reply writer stopped"))?;
        output.write_all(&prefix)?;
        output.write_all(&self.buffer)
    }

    fn failed(&mut self, request_id: Option<u64>, reason: Failure) -> io::Result<()> {
        self.send(&Event::Failed { request_id, reason })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output
            .lock()
            .map_err(|_| io::Error::other("reply writer stopped"))?
            .flush()
    }
}

fn start_push(
    provider: Provider,
    roots: &[PathBuf],
    reply: &Reply<impl Write + Send + 'static>,
) -> io::Result<Option<watch::Push>> {
    let mut changes = Reply {
        output: Arc::clone(&reply.output),
        buffer: Vec::new(),
    };
    match watch::Subscription::start(provider, roots) {
        Ok(subscription) => watch::Push::start(subscription, move |changed| {
            changes.send(&if changed {
                Event::Changed {}
            } else {
                Event::WatchStopped {}
            })?;
            changes.flush()
        })
        .map(Some),
        Err(_) => Ok(None),
    }
}

fn scan(
    reader: &Reader,
    roots: &[PathBuf],
    authoritative: bool,
    reach: &discovery::Reach,
    request_id: u64,
    reply: &mut Reply<impl Write>,
) -> io::Result<BTreeMap<String, HistorySource>> {
    let provider = reader.provider;
    let discovery = match reader.discover(roots, authoritative) {
        Ok(discovery) => discovery,
        Err(error) => {
            let reason = match error.error.kind {
                mash_model::ErrorKind::Configuration => Failure::InvalidConfiguration,
                _ => Failure::ReadFailed,
            };
            reply.failed(Some(request_id), reason)?;
            return Ok(BTreeMap::new());
        }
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
