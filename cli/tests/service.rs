use super::{Command, Path, Value};
use mash_model::{provider::Provider, redaction::Policy};
use mash_server::test_support::Service;

pub(super) struct Fixture {
    pub directory: tempfile::TempDir,
    pub service: Service,
}

impl Fixture {
    pub async fn new() -> Self {
        Self::with_response_redaction(Policy::ON).await
    }

    pub async fn with_response_redaction(policy: Policy) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let service = Service::start_with_response_redaction(directory.path(), policy).await;
        Self::from_service(directory, service)
    }

    pub async fn with_models(models: &Path) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let service = Service::start_with_models(directory.path(), models).await;
        Self::from_service(directory, service)
    }

    fn from_service(directory: tempfile::TempDir, service: Service) -> Self {
        std::fs::create_dir(directory.path().join(".mash")).unwrap();
        let configuration = format!(
            "{}\n[views.query]\nintent='exact-mention'\n",
            service.configuration()
        );
        std::fs::write(directory.path().join("node.toml"), configuration).unwrap();
        Self { directory, service }
    }

    pub fn path(&self) -> &Path {
        self.directory.path()
    }

    pub fn configure(&self, edit: impl FnOnce(&mut toml::Table)) {
        let path = self.path().join("node.toml");
        let mut configuration: toml::Table =
            toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        edit(&mut configuration);
        std::fs::write(path, toml::to_string(&configuration).unwrap()).unwrap();
    }

    pub fn keep_usage_local(&self) {
        self.configure(|config| {
            config.insert(
                "usage".into(),
                toml::Value::Table(toml::toml! {
                    upload_diagnostics = false
                }),
            );
        });
    }

    pub fn provider(&self, provider: Provider, root: &Path) {
        self.configure(|config| {
            config["providers"].as_table_mut().unwrap().insert(
                provider.to_string(),
                toml::Value::try_from(toml::toml! {
                    roots = [(root.to_str().unwrap())]
                })
                .unwrap(),
            );
        });
    }

    pub fn command(&self, arguments: &[&str]) -> Command {
        Command::from_std(self.process(arguments))
    }

    pub fn process(&self, arguments: &[&str]) -> std::process::Command {
        self.process_with_models(arguments, &self.path().join("absent-models"))
    }

    pub fn process_with_models(&self, arguments: &[&str], models: &Path) -> std::process::Command {
        let mut command = super::mash_process();
        command
            .env_remove("MASH_USAGE")
            .env_remove("MASH_TRACE")
            .env("HOME", self.path())
            .env("USERPROFILE", self.path())
            .env("XDG_CONFIG_HOME", self.path().join("config"))
            .env("XDG_DATA_HOME", self.path().join("data"))
            .arg("--config")
            .arg(self.path().join("node.toml"))
            .arg("--models-dir")
            .arg(models)
            .args(arguments);
        command
    }

    pub fn json(&self, arguments: &[&str]) -> Value {
        let output = self.command(arguments).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// One MCP tool call's result, from a server started in `directory`.
    pub fn tool(&self, directory: &Path, name: &str, arguments: &Value) -> Value {
        use std::io::{BufRead, Write};
        let mut server = self
            .process(&["mcp"])
            .current_dir(directory)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = server.stdin.take().unwrap();
        let answers = std::io::BufReader::new(server.stdout.take().unwrap()).lines();
        for message in [
            serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-03-26", "capabilities": {},
                "clientInfo": {"name": "cli-contract-test", "version": "1"}}}),
            serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": name, "arguments": arguments}}),
        ] {
            writeln!(stdin, "{message}").unwrap();
        }
        stdin.flush().unwrap();
        let mut answer = answers
            .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap())
            .find(|answer| answer["id"] == 2)
            .expect("the tool call is answered");
        drop(stdin);
        server.wait().unwrap();
        answer["result"].take()
    }

    pub async fn cleanup(&self) {
        self.service.cleanup().await;
    }
}
