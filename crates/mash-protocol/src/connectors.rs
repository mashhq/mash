//! Host-side client for one local connector process.

use crate::AppError;
use mash_ingest::{
    NormalizedMessage,
    connector::{self, Chat, Event, Failure, PendingRead, ReadOutcome, Request, Source},
};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, ChildStdin},
    time::timeout,
};

pub mod control;
pub mod manifest;
mod output;
pub mod pool;
pub mod registry;
pub mod report;
mod signed;

const STARTUP: Duration = Duration::from_secs(10);
const STALL: Duration = Duration::from_secs(60);
const MAX_SOURCES: usize = 100_000;
const MAX_BATCH_ROWS: usize = 128;

pub struct Process {
    child: Child,
    input: ChildStdin,
    output: Option<output::Output>,
    buffer: Vec<u8>,
    sequence: u64,
    watch_push: bool,
    read_batch: bool,
    read_current: bool,
    parse_cache: ParseCache,
}

enum ParseCache {
    Unsupported,
    Available,
    Enabled,
}

pub struct Discovery {
    pub sources: Vec<Source>,
    pub complete: bool,
}

pub struct Snapshot {
    pub source: Source,
    pub chat: Option<Box<Chat>>,
    pub outcome: ReadOutcome,
    pub malformed_records: u64,
    pub first_record_issue: Option<mash_model::diagnostics::RecordIssue>,
}

pub(crate) enum ReadError {
    Connector(AppError),
    Staging(AppError),
}

#[derive(Debug)]
pub(crate) enum ScanError {
    Connector(AppError),
    Discovery(AppError),
}

impl Process {
    /// The caller resolves the executable from an installed connector manifest.
    pub async fn start(
        program: &Path,
        args: &[OsString],
        roots: Vec<PathBuf>,
        authoritative: bool,
    ) -> Result<Self, AppError> {
        if !program.is_absolute() {
            return Err(AppError::configuration(
                "connector executable must be an absolute path",
            ));
        }
        let mut child = mash_model::platform::connector_command(program)
            .args(args)
            .spawn()
            .map_err(|_| AppError::configuration("could not start the installed connector"))?;
        let input = child.stdin.take().ok_or_else(protocol_error)?;
        let output = child.stdout.take().ok_or_else(protocol_error)?;
        let mut process = Self {
            child,
            input,
            output: Some(output::Output::Direct(output)),
            buffer: Vec::new(),
            sequence: 0,
            watch_push: false,
            read_batch: false,
            read_current: false,
            parse_cache: ParseCache::Unsupported,
        };
        timeout(STARTUP, process.configure(roots, authoritative))
            .await
            .map_err(|_| stalled())??;
        Ok(process)
    }

    async fn configure(
        &mut self,
        roots: Vec<PathBuf>,
        authoritative: bool,
    ) -> Result<(), AppError> {
        self.send(&Request::Hello {
            version: connector::VERSION,
        })
        .await?;
        let Event::Hello {
            version: connector::VERSION,
            watch_push,
            read_batch,
            read_current,
            parse_cache,
            ..
        } = self.receive().await?
        else {
            return Err(AppError::configuration(
                "connector protocol version does not match Mash",
            ));
        };
        self.watch_push = watch_push;
        self.read_batch = read_batch;
        self.read_current = read_current;
        if parse_cache {
            self.parse_cache = ParseCache::Available;
        }
        self.send(&Request::Configure {
            roots,
            authoritative,
        })
        .await?;
        match self.receive().await? {
            Event::Configured {} => Ok(()),
            Event::Failed { reason, .. } => Err(failed(reason)),
            _ => Err(protocol_error()),
        }
    }

    /// Only the shipped readers are given a private directory for parse state.
    pub(crate) async fn configure_parse_cache(
        &mut self,
        directory: PathBuf,
    ) -> Result<(), AppError> {
        self.send(&Request::SetParseCache { directory }).await?;
        match self.receive().await? {
            Event::ParseCacheConfigured { enabled } => {
                tracing::debug!(enabled, "configured connector parse cache");
                if enabled {
                    self.parse_cache = ParseCache::Enabled;
                }
                Ok(())
            }
            _ => Err(protocol_error()),
        }
    }

    pub(crate) const fn supports_parse_cache(&self) -> bool {
        matches!(self.parse_cache, ParseCache::Available)
    }

    pub fn read_width(&self, requested: usize) -> usize {
        if self.read_batch {
            requested.clamp(1, connector::MAX_PARALLEL_READS)
        } else {
            1
        }
    }

    async fn subscribe(&mut self, dirty: tokio::sync::mpsc::Sender<()>) -> Result<(), AppError> {
        if !self.watch_push {
            return Ok(());
        }
        let Some(output::Output::Direct(stdout)) = self.output.take() else {
            return Err(protocol_error());
        };
        self.output = Some(output::Output::subscribe(stdout, dirty));
        self.send(&Request::WatchPush {}).await?;
        match self.receive().await? {
            Event::Watching {} => Ok(()),
            Event::Failed {
                reason: Failure::InvalidConfiguration,
                ..
            } => {
                tracing::debug!("connector could not attach a watch");
                Ok(())
            }
            Event::Failed { reason, .. } => Err(failed(reason)),
            _ => Err(protocol_error()),
        }
    }

    fn stopped(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(format!("child exited ({status})")),
            Ok(None) if self.output.as_ref().is_some_and(output::Output::alive) => None,
            Ok(None) => Some("connector subscription stopped".into()),
            Err(_) => Some("could not check connector process".into()),
        }
    }

    #[tracing::instrument(name = "connector_scan", skip_all)]
    pub(crate) async fn scan(
        &mut self,
        sessions: Option<BTreeSet<String>>,
    ) -> Result<Discovery, ScanError> {
        let request_id = self.next_request().map_err(ScanError::Connector)?;
        self.send(&Request::Scan {
            request_id,
            sessions,
        })
        .await
        .map_err(ScanError::Connector)?;
        let mut keys = BTreeSet::new();
        let mut sources = Vec::new();
        loop {
            match self.receive().await.map_err(ScanError::Connector)? {
                Event::Source {
                    request_id: id,
                    source,
                } if id == request_id => {
                    validate_source(&source).map_err(ScanError::Connector)?;
                    if sources.len() == MAX_SOURCES || !keys.insert(source.key.clone()) {
                        return Err(ScanError::Connector(protocol_error()));
                    }
                    sources.push(source);
                }
                Event::ScanFinished {
                    request_id: id,
                    complete,
                } if id == request_id => {
                    return Ok(Discovery { sources, complete });
                }
                Event::Failed {
                    request_id: Some(id),
                    reason,
                } if id == request_id => return Err(ScanError::Discovery(failed(reason))),
                _ => return Err(ScanError::Connector(protocol_error())),
            }
        }
    }

    #[tracing::instrument(name = "connector_read_batch", skip_all, fields(sources = sources.len()))]
    pub async fn start_reads(
        &mut self,
        sources: Vec<Source>,
    ) -> Result<Vec<PendingRead>, AppError> {
        if sources.len() > self.read_width(connector::MAX_PARALLEL_READS) {
            return Err(protocol_error());
        }
        let mut reads = Vec::with_capacity(sources.len());
        for source in sources {
            validate_source(&source)?;
            reads.push(PendingRead {
                request_id: self.next_request()?,
                source,
            });
        }
        match reads.as_slice() {
            [] => {}
            _ if self.read_current => {
                self.send(&Request::ReadCurrent {
                    reads: reads.clone(),
                })
                .await?;
            }
            [read] => {
                self.send(&Request::Read {
                    request_id: read.request_id,
                    source: read.source.clone(),
                })
                .await?;
            }
            _ => {
                self.send(&Request::ReadBatch {
                    reads: reads.clone(),
                })
                .await?;
            }
        }
        Ok(reads)
    }

    /// `stage` must only write disposable local staging. The caller may use
    /// staged records after a matching, complete snapshot has been returned.
    #[tracing::instrument(name = "connector_read", skip_all)]
    pub(crate) async fn receive_read<S, F>(
        &mut self,
        read: PendingRead,
        mut staged: S,
        mut stage: impl FnMut(S, &Chat, Vec<NormalizedMessage>) -> F + Send,
    ) -> Result<(Snapshot, S), ReadError>
    where
        S: Send,
        F: Future<Output = Result<S, AppError>> + Send,
    {
        let PendingRead { request_id, source } = read;
        let mut chat = None;
        loop {
            match self.receive().await.map_err(ReadError::Connector)? {
                Event::Chat {
                    request_id: id,
                    chat: metadata,
                } if id == request_id && chat.is_none() => {
                    chat = Some(metadata);
                }
                Event::Messages {
                    request_id: id,
                    rows,
                } if id == request_id && (1..=MAX_BATCH_ROWS).contains(&rows.len()) => {
                    let metadata = chat
                        .as_deref()
                        .ok_or_else(|| ReadError::Connector(protocol_error()))?;
                    staged = stage(staged, metadata, rows)
                        .await
                        .map_err(ReadError::Staging)?;
                }
                Event::ReadFinished {
                    request_id: id,
                    source: observed,
                    outcome,
                    malformed_records,
                    first_record_issue,
                } if id == request_id
                    && (observed == source
                        || self.read_current
                            && observed.key == source.key
                            && (source.revision.is_empty() || !observed.revision.is_empty()))
                    && match outcome {
                        ReadOutcome::Complete => chat.is_some(),
                        ReadOutcome::Empty => chat.is_none(),
                        ReadOutcome::Incomplete => true,
                    } =>
                {
                    validate_source(&observed).map_err(ReadError::Connector)?;
                    return Ok((
                        Snapshot {
                            source: observed,
                            chat: chat.filter(|_| outcome == ReadOutcome::Complete),
                            outcome,
                            malformed_records,
                            first_record_issue,
                        },
                        staged,
                    ));
                }
                Event::Failed {
                    request_id: Some(id),
                    reason,
                } if id == request_id => return Err(ReadError::Connector(failed(reason))),
                _ => return Err(ReadError::Connector(protocol_error())),
            }
        }
    }

    pub async fn stop(mut self) -> Result<(), AppError> {
        self.send(&Request::Stop {}).await?;
        drop(self.input);
        let status = timeout(STARTUP, self.child.wait())
            .await
            .map_err(|_| stalled())?
            .map_err(|_| protocol_error())?;
        if status.success() {
            Ok(())
        } else {
            Err(protocol_error())
        }
    }

    fn next_request(&mut self) -> Result<u64, AppError> {
        self.sequence = self.sequence.checked_add(1).ok_or_else(protocol_error)?;
        Ok(self.sequence)
    }

    async fn send(&mut self, request: &Request) -> Result<(), AppError> {
        let prefix =
            connector::encode_payload(&mut self.buffer, request).map_err(|_| protocol_error())?;
        timeout(STALL, async {
            self.input.write_all(&prefix).await?;
            self.input.write_all(&self.buffer).await?;
            self.input.flush().await
        })
        .await
        .map_err(|_| stalled())?
        .map_err(|_| protocol_error())
    }

    async fn receive(&mut self) -> Result<Event, AppError> {
        let output = self.output.as_mut().ok_or_else(protocol_error)?;
        timeout(STALL, output.receive(&mut self.buffer))
            .await
            .map_err(|_| stalled())?
            .map_err(|_| protocol_error())
    }
}

fn validate_source(source: &Source) -> Result<(), AppError> {
    // Native file sources can use only their size and modification time.
    if source.key.is_empty()
        || [&source.key, &source.revision]
            .into_iter()
            .any(|value| value.len() > 256 || value.contains(char::is_control))
        || source.size_bytes.is_some_and(|size| size < 0)
        || source.activity_ns.is_some_and(|time| time < 0)
    {
        return Err(protocol_error());
    }
    Ok(())
}

fn failed(reason: Failure) -> AppError {
    match reason {
        Failure::SourceChanged => AppError::source_changed(),
        Failure::IncompatibleProtocol => {
            AppError::configuration("connector protocol version does not match Mash")
        }
        Failure::InvalidConfiguration => {
            AppError::configuration("connector refused its configuration")
        }
        Failure::ReadFailed => AppError::usage("connector could not read its source"),
    }
}

fn protocol_error() -> AppError {
    AppError::usage("connector closed its pipe or sent an invalid response")
}

fn stalled() -> AppError {
    AppError::usage("connector did not respond before its deadline")
}
