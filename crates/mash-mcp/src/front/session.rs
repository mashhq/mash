//! The agent's session: routes each message between the client and the
//! current back end, and replaces the back end when the installed program
//! changes.
use super::back_end::{BackEnd, Event, Pending, Sent};
use super::message::{INVALID_REQUEST, Kind, METHOD_NOT_FOUND, Message, PARSE_ERROR};
use super::program::{Identity, Program};
use super::{START_BOUND, mash_call_tool};
use crate::AppError;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// With no back end running, how often a request may try to start one
/// from a program that already failed to start.
const RETRY: Duration = Duration::from_secs(5);

/// A program that failed to start.
struct Failure {
    identity: Option<Identity>,
    /// The whole explanation, for the call that found it.
    message: String,
    /// The program and what went wrong, for notes on later answers.
    reason: String,
    at: Instant,
}

pub(super) struct Session {
    program: Program,
    arguments: Vec<OsString>,
    output: tokio::io::Stdout,
    /// The client's `initialize` parameters, replayed to every back end.
    initialize: Option<Value>,
    back_end: Option<BackEnd>,
    failure: Option<Failure>,
    /// Requests that arrived while the back end was being replaced.
    held: VecDeque<Message>,
    draining: bool,
    /// The client closed its input; nothing new starts.
    closing: bool,
    next_id: u64,
    generations: u64,
    /// Requests back ends sent the client: the front's identifier for each,
    /// with the back end's generation and its own identifier.
    asked: HashMap<u64, (u64, Value)>,
}

enum Input {
    Client(Option<String>),
    BackEnd(Option<Event>),
}

impl Session {
    pub fn new(program: Program, arguments: Vec<OsString>) -> Self {
        Self {
            program,
            arguments,
            output: tokio::io::stdout(),
            initialize: None,
            back_end: None,
            failure: None,
            held: VecDeque::new(),
            draining: false,
            closing: false,
            next_id: 0,
            generations: 0,
            asked: HashMap::new(),
        }
    }

    pub async fn serve(mut self) -> Result<(), AppError> {
        let (lines, mut client) = mpsc::channel(64);
        tokio::spawn(async move {
            let mut input = BufReader::new(tokio::io::stdin()).lines();
            while let Ok(Some(line)) = input.next_line().await {
                if lines.send(Some(line)).await.is_err() {
                    return;
                }
            }
            let _ = lines.send(None).await;
        });
        loop {
            let input = match self.back_end.as_mut() {
                Some(back_end) => tokio::select! {
                    line = client.recv() => Input::Client(line.flatten()),
                    event = back_end.events.recv() => Input::BackEnd(event),
                },
                None => Input::Client(client.recv().await.flatten()),
            };
            match input {
                Input::Client(None) => break,
                Input::Client(Some(line)) => self.on_client(&line).await?,
                Input::BackEnd(event) => self.on_back_end(event).await?,
            }
        }
        // The client stopped sending, but may still read: pass on what the
        // back end answers until it exits, so work it accepted is neither
        // cut short nor left unanswered.
        self.closing = true;
        if let Some(back_end) = self.back_end.as_mut() {
            back_end.close_input();
        }
        while let Some(back_end) = self.back_end.as_mut() {
            match back_end.events.recv().await {
                Some(Event::Message(message)) => {
                    let _ = self.on_back_end(Some(Event::Message(message))).await;
                }
                Some(Event::Closed(_)) | None => break,
            }
        }
        Ok(())
    }

    async fn write(&mut self, message: &Message) -> Result<(), AppError> {
        let line = message.line();
        self.output
            .write_all(line.as_bytes())
            .await
            .and(self.output.flush().await)
            .map_err(|_| AppError::internal("the MCP client stopped reading"))
    }

    async fn on_client(&mut self, line: &str) -> Result<(), AppError> {
        let Ok(message) = serde_json::from_str::<Message>(line) else {
            let refusal = Message::failure(Value::Null, PARSE_ERROR, "Parse error", None);
            return self.write(&refusal).await;
        };
        match message.kind() {
            Some(Kind::Request { id, method }) => {
                let id = id.clone();
                match method {
                    "ping" => self.write(&Message::answer(id, json!({}))).await,
                    "initialize" => self.initialize(id, message.params).await,
                    _ if self.initialize.is_none() => {
                        let refusal =
                            Message::failure(id, METHOD_NOT_FOUND, "Method not found", None);
                        self.write(&refusal).await
                    }
                    _ if self.draining => {
                        self.held.push_back(message);
                        Ok(())
                    }
                    _ => self.admit(message).await,
                }
            }
            // The front sends each back end its own.
            Some(Kind::Notification {
                method: "notifications/initialized",
            }) => Ok(()),
            Some(Kind::Notification {
                method: "notifications/cancelled",
            }) => self.cancel(message).await,
            Some(Kind::Notification { .. }) => self.forward(&message).await,
            Some(Kind::Response { id }) => {
                let Some((generation, original)) =
                    id.as_u64().and_then(|id| self.asked.remove(&id))
                else {
                    return Ok(());
                };
                let mut answer = message.clone();
                answer.id = Some(original);
                match self.back_end.as_mut() {
                    Some(back_end) if back_end.generation == generation => {
                        let _ = back_end.send(&answer).await;
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
            None => {
                let refusal =
                    Message::failure(Value::Null, INVALID_REQUEST, "Invalid Request", None);
                self.write(&refusal).await
            }
        }
    }

    async fn initialize(&mut self, id: Value, params: Option<Value>) -> Result<(), AppError> {
        if self.initialize.is_some() {
            let refusal = Message::failure(id, INVALID_REQUEST, "already initialized", None);
            return self.write(&refusal).await;
        }
        let params = params.unwrap_or_else(|| json!({}));
        self.initialize = Some(params.clone());
        let answer = match self.replace(false).await {
            Ok(mut answer) => {
                answer["capabilities"]["tools"]["listChanged"] = Value::Bool(true);
                answer
            }
            Err(error) => json!({
                "protocolVersion": params["protocolVersion"],
                "capabilities": {"tools": {"listChanged": true}},
                "serverInfo": {"name": "mash", "version": env!("CARGO_PKG_VERSION")},
                "instructions": format!("{error} Its tools come back when it starts; until then mash_call reports why it cannot."),
            }),
        };
        self.write(&Message::answer(id, answer)).await
    }

    /// Sends a request on, first replacing the back end when the installed
    /// program changed or none is running.
    async fn admit(&mut self, message: Message) -> Result<(), AppError> {
        let identity = self.program.identity().await;
        if self.should_start(&identity) {
            if self
                .back_end
                .as_ref()
                .is_some_and(|back_end| !back_end.pending.is_empty())
            {
                self.draining = true;
                self.held.push_back(message);
                return Ok(());
            }
            if let Err(error) = self.replace(true).await {
                return self.refuse(&message, &error).await;
            }
        }
        self.dispatch(message).await
    }

    fn should_start(&self, identity: &Result<Identity, String>) -> bool {
        let tried = |failure: &Failure| match identity {
            Ok(identity) => failure.identity.as_ref() == Some(identity),
            Err(_) => failure.identity.is_none(),
        };
        match (&self.back_end, &self.failure) {
            (None, Some(failure)) => !tried(failure) || failure.at.elapsed() >= RETRY,
            (None, None) => true,
            (Some(back_end), failure) => {
                identity.as_ref().ok() != Some(&back_end.identity)
                    && !failure.as_ref().is_some_and(tried)
            }
        }
    }

    /// Starts a back end from the installed program. On success the one
    /// before it retires; on failure it keeps serving and the failure is
    /// kept to be reported. `announce` sends the client `list_changed`.
    async fn replace(&mut self, announce: bool) -> Result<Value, String> {
        let identity = self.program.identity().await;
        let path = self.program.path.display().to_string();
        let started = match identity.clone() {
            Ok(identity) => {
                self.generations += 1;
                self.next_id += 1;
                let initialize = (self.next_id, self.initialize.clone().unwrap_or_default());
                BackEnd::start(
                    &self.program,
                    &self.arguments,
                    identity,
                    self.generations,
                    initialize,
                    START_BOUND,
                )
                .await
            }
            Err(error) => Err(error),
        };
        match started {
            Ok((back_end, answer)) => {
                if let Some(old) = self.back_end.replace(back_end) {
                    old.retire();
                }
                self.failure = None;
                if announce {
                    let changed = Message::notification("notifications/tools/list_changed", None);
                    let _ = self.write(&changed).await;
                }
                Ok(answer)
            }
            Err(error) => {
                let kept = if self.back_end.is_some() {
                    " The Mash that was already running is kept, and answers later calls with a note saying so; this call was not run."
                } else {
                    " No Mash is running for this session; this call was not run."
                };
                let message = format!(
                    "The installed Mash ({path}) failed to start: {error}.{kept} Repair or reinstall Mash; the next call tries it again once the file changes."
                );
                self.failure = Some(Failure {
                    identity: identity.ok(),
                    message: message.clone(),
                    reason: format!("{path}: {error}"),
                    at: Instant::now(),
                });
                Err(message)
            }
        }
    }

    async fn dispatch(&mut self, mut message: Message) -> Result<(), AppError> {
        let method = message.method.clone().unwrap_or_default();
        let Some(client_id) = message.id.clone() else {
            return Ok(());
        };
        if self.back_end.is_none() {
            if method == "tools/list" {
                let answer = Message::answer(client_id, json!({"tools": [mash_call_tool()]}));
                return self.write(&answer).await;
            }
            let reason = self.failure.as_ref().map_or_else(
                || "No Mash back end is running for this session.".to_owned(),
                |failure| failure.message.clone(),
            );
            return self.refuse(&message, &reason).await;
        }
        let sent = match method.as_str() {
            "tools/list" => Sent::ToolsList,
            "tools/call" => {
                if let Err(reason) = unwrap_mash_call(&mut message) {
                    return self
                        .answer_error(client_id, true, &AppError::usage(reason))
                        .await;
                }
                Sent::ToolCall
            }
            _ => Sent::Other,
        };
        self.next_id += 1;
        let id = self.next_id;
        message.id = Some(id.into());
        let Some(back_end) = self.back_end.as_mut() else {
            return Ok(());
        };
        back_end.pending.insert(id, Pending { client_id, sent });
        if back_end.send(&message).await.is_err() {
            // Its reader reports the exit, which fails this call.
            return Ok(());
        }
        Ok(())
    }

    async fn on_back_end(&mut self, event: Option<Event>) -> Result<(), AppError> {
        match event {
            Some(Event::Message(message)) => match message.kind() {
                Some(Kind::Response { id }) => self.answered(id.as_u64(), message.clone()).await,
                Some(Kind::Request { id, .. }) => {
                    let Some(generation) =
                        self.back_end.as_ref().map(|back_end| back_end.generation)
                    else {
                        return Ok(());
                    };
                    self.next_id += 1;
                    self.asked.insert(self.next_id, (generation, id.clone()));
                    let mut request = message.clone();
                    request.id = Some(self.next_id.into());
                    self.write(&request).await
                }
                Some(Kind::Notification { .. }) => self.write(&message).await,
                None => Ok(()),
            },
            Some(Event::Closed(detail)) => self.closed(&detail).await,
            None => self.closed("its output closed").await,
        }
    }
}

mod answers;
use answers::unwrap_mash_call;
