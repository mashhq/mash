//! Read watch notifications without taking ownership away from an active scan.
use mash_ingest::connector::{self, Event};
use mash_model::platform::connector::PipeOutput;
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    io::AsyncReadExt,
    sync::mpsc::{self, Receiver, Sender},
    task::JoinHandle,
};

pub(super) enum Output {
    Direct(PipeOutput),
    Watching(Relay),
}

pub(super) struct Relay {
    replies: Receiver<io::Result<Event>>,
    task: JoinHandle<()>,
    watch_failed: Arc<AtomicBool>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Output {
    pub(super) fn subscribe(mut stdout: PipeOutput, dirty: Sender<()>) -> Self {
        // A slow consumer applies backpressure to the connector. Keep only
        // one extra reply frame available while it processes the last one.
        let (sender, replies) = mpsc::channel(1);
        let watch_failed = Arc::new(AtomicBool::new(false));
        let failed = Arc::clone(&watch_failed);
        let task = tokio::spawn(async move {
            let mut buffer = Vec::new();
            loop {
                match read(&mut stdout, &mut buffer).await {
                    Ok(Event::Changed {}) => {
                        let _ = dirty.try_send(());
                    }
                    Ok(Event::WatchStopped {}) => {
                        failed.store(true, Ordering::Release);
                        let _ = dirty.try_send(());
                    }
                    Ok(reply) => {
                        if sender.send(Ok(reply)).await.is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        // Prompt the next pass to reconnect even if the
                        // connector stopped while the host was idle.
                        let _ = sender.try_send(Err(error));
                        let _ = dirty.try_send(());
                        break;
                    }
                }
            }
        });
        Self::Watching(Relay {
            replies,
            task,
            watch_failed,
        })
    }

    pub(super) fn alive(&self) -> bool {
        match self {
            Self::Direct(_) => true,
            Self::Watching(relay) => {
                !relay.task.is_finished() && !relay.watch_failed.load(Ordering::Acquire)
            }
        }
    }

    pub(super) async fn receive(&mut self, buffer: &mut Vec<u8>) -> io::Result<Event> {
        match self {
            Self::Direct(stdout) => read(stdout, buffer).await,
            Self::Watching(relay) => relay.replies.recv().await.unwrap_or_else(|| {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "connector output stopped",
                ))
            }),
        }
    }
}

async fn read(stdout: &mut PipeOutput, buffer: &mut Vec<u8>) -> io::Result<Event> {
    let mut prefix = [0; 4];
    stdout.read_exact(&mut prefix).await?;
    let length = connector::payload_length(prefix)?;
    buffer.resize(length, 0);
    stdout.read_exact(buffer).await?;
    connector::decode_payload(buffer)
}
