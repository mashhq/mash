use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

const DEADLINE: Duration = Duration::from_secs(30);

pub(super) struct Wire {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl Wire {
    pub(super) async fn start(config: &Path, models: &Path) -> Self {
        let exe = std::env::current_exe().unwrap();
        let home = config.with_file_name("home");
        std::fs::create_dir(&home).unwrap();
        let mut child = Command::new(&exe)
            .arg("fixture-front")
            .arg("--config")
            .arg(config)
            .arg("--models-dir")
            .arg(models)
            .current_dir(config.parent().unwrap())
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env_remove("MASH_USAGE")
            .env("MASH_BIN", &exe)
            .env("MASH_MCP_ALLOW_SQL", "1")
            .env("MASH_MCP_ALLOW_MASHY", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut wire = Self {
            child,
            input,
            output,
            id: 0,
        };
        let initialized = wire
            .request(
                "initialize",
                json!({
                    "protocolVersion":"2025-06-18", "capabilities":{},
                    "clientInfo":{"name":"tool-contract-fixture","version":"1"}
                }),
            )
            .await;
        assert_eq!(
            initialized["result"]["serverInfo"]["name"], "mash",
            "{initialized}"
        );
        wire.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await;
        wire
    }

    async fn send(&mut self, message: &Value) {
        self.input
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
        self.input.flush().await.unwrap();
    }

    pub(super) async fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await;
        timeout(DEADLINE, async {
            let mut line = String::new();
            loop {
                line.clear();
                assert_ne!(
                    self.output.read_line(&mut line).await.unwrap(),
                    0,
                    "{method} {params}: unexpected EOF"
                );
                let answer: Value = serde_json::from_str(&line).unwrap();
                if answer["id"] == id {
                    return answer;
                }
                assert!(
                    answer["method"].is_string(),
                    "{method} {params}: unexpected {answer}"
                );
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{method} {params}: no response within {DEADLINE:?}"))
    }

    pub(super) async fn close(self) {
        let Self {
            mut child, input, ..
        } = self;
        drop(input);
        assert!(
            timeout(DEADLINE, child.wait())
                .await
                .unwrap()
                .unwrap()
                .success()
        );
    }
}
