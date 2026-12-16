//! A client session with a front: this test executable started as `front`,
//! with `MASH_BIN` naming a fake back end in its own directory.
use super::fake;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(30);

/// A directory holding the installed fake `mash`.
pub struct Installation {
    directory: tempfile::TempDir,
}

impl Installation {
    pub fn new(build: &str) -> Self {
        let installation = Self {
            directory: tempfile::tempdir().unwrap(),
        };
        installation.install(build);
        installation
    }

    pub fn program(&self) -> PathBuf {
        self.directory.path().join("mash")
    }

    /// Installs `build` as an installer does: a new file moved into place.
    /// The file is a script that runs this executable as the fake, which
    /// is much smaller to write than a copy of it.
    #[cfg(unix)]
    pub fn install(&self, build: &str) {
        use std::os::unix::fs::PermissionsExt;
        let program = self.program();
        std::fs::write(fake::behaviour_file(&program), build).unwrap();
        let staged = self.directory.path().join(".staged");
        let script = format!(
            "#!/bin/sh\n# {build}\n{}={} exec {} \"$@\"\n",
            fake::PROGRAM,
            shlex::try_quote(program.to_str().unwrap()).unwrap(),
            shlex::try_quote(std::env::current_exe().unwrap().to_str().unwrap()).unwrap(),
        );
        std::fs::write(&staged, script).unwrap();
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&staged, &program).unwrap();
    }

    #[cfg(not(unix))]
    pub fn install(&self, _build: &str) {
        unreachable!("the front's upgrade tests run on Unix");
    }

    pub fn writes(&self) -> String {
        std::fs::read_to_string(fake::writes_file(&self.program())).unwrap_or_default()
    }

    pub fn start(&self) -> Client {
        let mut front = Command::new(std::env::current_exe().unwrap())
            .arg("front")
            .env("MASH_BIN", self.program())
            .current_dir(self.directory.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let input = front.stdin.take();
        let output = BufReader::new(front.stdout.take().unwrap());
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            for line in output.lines() {
                let Ok(line) = line else { break };
                let message: Value =
                    serde_json::from_str(&line).expect("the front writes only JSON-RPC");
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        Client {
            front,
            input,
            messages,
            seen: Vec::new(),
        }
    }
}

pub struct Client {
    front: Child,
    input: Option<ChildStdin>,
    messages: Receiver<Value>,
    /// Every message received, in order.
    pub seen: Vec<Value>,
}

impl Client {
    pub fn send(&mut self, message: &Value) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{message}").unwrap();
        input.flush().unwrap();
    }

    pub fn initialize(&mut self) -> Value {
        self.send(
            &json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "front-test", "version": "1"}}}),
        );
        let answer = self.answer(0);
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        answer
    }

    pub fn call(&mut self, id: u64, tool: &str, arguments: &Value) {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments}}));
    }

    pub fn list(&mut self, id: u64) -> Vec<String> {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/list"}));
        self.answer(id)["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Waits for the answer to `id`, keeping everything before it.
    pub fn answer(&mut self, id: u64) -> Value {
        let answers = |message: &Value| message["id"] == id && message.get("method").is_none();
        if let Some(answer) = self.seen.iter().find(|message| answers(message)) {
            return answer.clone();
        }
        loop {
            let message = self
                .messages
                .recv_timeout(WAIT)
                .unwrap_or_else(|_| panic!("no answer to {id}; seen {:?}", self.seen));
            self.seen.push(message.clone());
            if answers(&message) {
                return message;
            }
        }
    }

    /// Where the first message matching `test` came, among those seen.
    pub fn position(&self, test: impl Fn(&Value) -> bool) -> Option<usize> {
        self.seen.iter().position(test)
    }

    pub fn changed(&self) -> usize {
        self.seen
            .iter()
            .filter(|message| message["method"] == "notifications/tools/list_changed")
            .count()
    }

    /// Closes the client's side of the session; answers still arrive.
    pub fn close_input(&mut self) {
        self.input = None;
    }

    /// Closes the session and waits for the front to exit.
    pub fn close(mut self) {
        self.input = None;
        let deadline = std::time::Instant::now() + WAIT;
        while std::time::Instant::now() < deadline {
            if let Some(status) = self.front.try_wait().unwrap() {
                assert!(status.success(), "the front exited with {status}");
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.front.kill();
        panic!("the front did not exit when its session closed");
    }
}

/// The text of a tool result's content blocks, in order.
pub fn texts(answer: &Value) -> Vec<String> {
    answer["result"]["content"]
        .as_array()
        .map_or_else(Vec::new, |blocks| {
            blocks
                .iter()
                .map(|block| block["text"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
}

pub fn is_error(answer: &Value) -> bool {
    answer["result"]["isError"] == true
}
