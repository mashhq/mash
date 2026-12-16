//! One back end: the installed `mash` serving MCP in its internal mode, as a
//! child process of the front.
use super::message::{Kind, Message};
use super::program::{Identity, Program};
use serde_json::Value;
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};

/// How long a retired back end may take to exit once its input closes. It
/// has no calls left, so it only needs to shut down.
const GRACE: Duration = Duration::from_secs(10);
/// How much of a back end's standard error is kept to explain a failure.
const KEPT_ERROR: usize = 4096;

/// What a back end's reader reports.
pub(super) enum Event {
    Message(Message),
    /// The process ended: its exit status and the start of its standard
    /// error.
    Closed(String),
}

/// What a request sent to a back end was, so its answer can be finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sent {
    ToolsList,
    ToolCall,
    Other,
}

pub(super) struct Pending {
    pub client_id: Value,
    pub sent: Sent,
}

pub(super) struct BackEnd {
    pub identity: Identity,
    pub generation: u64,
    input: Option<ChildStdin>,
    pub events: mpsc::Receiver<Event>,
    retire: Option<oneshot::Sender<()>>,
    stderr: Arc<Mutex<String>>,
    /// Requests sent and not yet answered, by the identifier the front gave
    /// them.
    pub pending: HashMap<u64, Pending>,
}

impl BackEnd {
    /// Starts `program`, initializes it with the client's own `initialize`
    /// parameters, and returns it with its answer. `id` is the identifier
    /// for the `initialize` request, which the front numbers.
    pub async fn start(
        program: &Program,
        arguments: &[std::ffi::OsString],
        identity: Identity,
        generation: u64,
        initialize: (u64, Value),
        bound: Duration,
    ) -> Result<(Self, Value), String> {
        let mut child = Command::new(&program.path)
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("could not run {}: {error}", program.path.display()))?;
        let stderr = Arc::new(Mutex::new(String::new()));
        let relay = child
            .stderr
            .take()
            .map(|output| tokio::spawn(relay_errors(output, stderr.clone())));
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("the back end's input and output could not be opened".to_owned());
        };
        let (sender, events) = mpsc::channel(256);
        let (retire, retired) = oneshot::channel();
        tokio::spawn(read(
            child,
            output,
            sender,
            retired,
            (stderr.clone(), relay),
        ));
        let mut back_end = Self {
            identity,
            generation,
            input: Some(input),
            events,
            retire: Some(retire),
            stderr,
            pending: HashMap::new(),
        };
        let (id, parameters) = initialize;
        // A program that exits at once closes its input before this is
        // written; its exit status and standard error, which the wait below
        // reports, say why better than the failed write.
        let _ = back_end
            .send(&Message::request(id.into(), "initialize", Some(parameters)))
            .await;
        let answer = tokio::time::timeout(bound, back_end.initialized(id))
            .await
            .map_err(|_| {
                format!(
                    "{} did not answer initialize within {} seconds{}",
                    program.path.display(),
                    bound.as_secs(),
                    back_end.errors()
                )
            })??;
        back_end
            .send(&Message::notification("notifications/initialized", None))
            .await?;
        Ok((back_end, answer))
    }

    async fn initialized(&mut self, id: u64) -> Result<Value, String> {
        while let Some(event) = self.events.recv().await {
            match event {
                Event::Closed(status) => {
                    return Err(format!("it exited before it was ready ({status})"));
                }
                Event::Message(message) => {
                    let Some(Kind::Response { id: answered }) = message.kind() else {
                        continue;
                    };
                    if answered.as_u64() != Some(id) {
                        continue;
                    }
                    return match (message.result, message.error) {
                        (Some(result), _) => Ok(result),
                        (None, error) => Err(format!(
                            "it refused initialize: {}",
                            error.unwrap_or(Value::Null)
                        )),
                    };
                }
            }
        }
        Err(format!("it stopped before it was ready{}", self.errors()))
    }

    /// Writes one message to the back end's input.
    pub async fn send(&mut self, message: &Message) -> Result<(), String> {
        let Some(input) = self.input.as_mut() else {
            return Err("the back end's input is closed".to_owned());
        };
        let line = message.line();
        let written = async {
            input.write_all(line.as_bytes()).await?;
            input.flush().await
        };
        written
            .await
            .map_err(|error| format!("the back end stopped reading: {error}"))
    }

    /// The start of what the back end wrote to standard error, for a message.
    pub fn errors(&self) -> String {
        let kept = self
            .stderr
            .lock()
            .map_or_else(|_| String::new(), |text| text.clone());
        let kept = kept.trim();
        if kept.is_empty() {
            String::new()
        } else {
            format!(": {kept}")
        }
    }

    /// Ends a back end that has no calls left: closes its input, and kills
    /// it if it has not exited after a grace period.
    pub fn retire(mut self) {
        self.input = None;
        if let Some(retire) = self.retire.take() {
            let _ = retire.send(());
        }
    }

    /// Closes the back end's input. It finishes what it accepted, answers,
    /// and exits by itself.
    pub fn close_input(&mut self) {
        self.input = None;
    }
}

/// Forwards every line the back end writes until it exits, then reports how
/// it exited. Retiring it stops the forwarding and bounds the wait.
async fn read(
    mut child: Child,
    output: tokio::process::ChildStdout,
    events: mpsc::Sender<Event>,
    mut retired: oneshot::Receiver<()>,
    (stderr, relay): (Arc<Mutex<String>>, Option<tokio::task::JoinHandle<()>>),
) {
    let mut lines = BufReader::new(output).lines();
    let mut retiring = false;
    loop {
        tokio::select! {
            _ = &mut retired, if !retiring => {
                retiring = true;
                break;
            }
            line = lines.next_line() => match line {
                Ok(Some(line)) => match serde_json::from_str::<Message>(&line) {
                    Ok(message) => {
                        if events.send(Event::Message(message)).await.is_err() {
                            retiring = true;
                            break;
                        }
                    }
                    Err(_) => eprintln!("mash mcp: the back end wrote a line that is not JSON-RPC"),
                },
                Ok(None) | Err(_) => break,
            },
        }
    }
    let status = if retiring {
        if let Ok(status) = tokio::time::timeout(GRACE, child.wait()).await {
            status
        } else {
            let _ = child.start_kill();
            child.wait().await
        }
    } else {
        child.wait().await
    };
    let status = status.map_or_else(|error| error.to_string(), |status| status.to_string());
    // Let the last of standard error arrive; a process it started may still
    // hold it open, so the wait is short.
    if let Some(relay) = relay {
        let _ = tokio::time::timeout(Duration::from_secs(1), relay).await;
    }
    let kept = stderr
        .lock()
        .map_or_else(|_| String::new(), |text| text.trim().to_owned());
    let detail = if kept.is_empty() {
        status
    } else {
        format!("{status}: {kept}")
    };
    let _ = events.send(Event::Closed(detail)).await;
}

/// Passes the back end's standard error through to the front's, which the
/// agent logs, and keeps the start of it to explain a failure.
async fn relay_errors(output: tokio::process::ChildStderr, kept: Arc<Mutex<String>>) {
    let mut lines = BufReader::new(output).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        eprintln!("{line}");
        if let Ok(mut kept) = kept.lock()
            && kept.len() < KEPT_ERROR
        {
            if !kept.is_empty() {
                kept.push('\n');
            }
            kept.push_str(&line);
        }
    }
}
