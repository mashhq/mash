use mash_ingest::ingestion::{Receipt, Upload};
use mash_protocol::shared::protocol::HistoryWindow;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    io::BufRead,
    process::{Child, Stdio},
    time::{Duration, Instant},
};

pub(super) const FIRST: &str = "fixture-first-machine-token-32-characters";
pub(super) const SECOND: &str = "fixture-second-machine-token-32-characters";
pub(super) const OTHER: &str = "fixture-other-group-token-32-characters";

#[derive(Clone)]
pub(super) struct Endpoints {
    pub postgres: String,
    pub reader: String,
    pub qdrant: String,
    pub grpc: String,
    pub _database: Option<std::sync::Arc<mash_history::history::testing::Database>>,
}

impl Endpoints {
    fn environment() -> Self {
        let database = mash_history::history::testing::Database::blocking_from_env();
        let reader =
            std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").expect("disposable reader URL");
        Self {
            postgres: database.url().to_owned(),
            reader: database.login_url(&reader),
            qdrant: std::env::var("MASH_TEST_QDRANT_URL").expect("disposable Qdrant URL"),
            grpc: std::env::var("MASH_TEST_QDRANT_GRPC_URL").expect("disposable Qdrant gRPC URL"),
            _database: Some(database),
        }
    }
}

pub(super) struct Service {
    child: Child,
    root: tempfile::TempDir,
    url: String,
    group: String,
    client: reqwest::Client,
    trace: bool,
    endpoints: Endpoints,
    logs: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

#[derive(serde::Deserialize)]
struct Listening {
    listening: std::net::SocketAddr,
}

impl Service {
    pub(super) fn configuration_path(&self) -> std::path::PathBuf {
        self.root.path().join("server.toml")
    }

    pub(super) fn group(&self) -> &str {
        &self.group
    }

    pub(super) fn start() -> Self {
        Self::configured(false, Endpoints::environment())
    }

    pub(super) fn traced() -> Self {
        Self::configured(true, Endpoints::environment())
    }

    pub(super) fn isolated(endpoints: Endpoints) -> Self {
        Self::configured(false, endpoints)
    }

    /// A service whose configuration ends with `table`, such as an
    /// `[annotation]` table naming its own group (`GROUP` in it is replaced
    /// by the group's name).
    pub(super) fn with_table(table: &str) -> Self {
        Self::configured_with(false, Endpoints::environment(), table)
    }

    fn configured(trace: bool, endpoints: Endpoints) -> Self {
        Self::configured_with(trace, endpoints, "")
    }

    fn configured_with(trace: bool, endpoints: Endpoints, table: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let group = format!(
            "http-contract-{}",
            root.path().file_name().unwrap().to_string_lossy()
        );
        let config = format!(
            "version=1\nlisten='127.0.0.1:0'\n\
             database_url_env='MASH_TEST_POSTGRES_URL'\n\
             analytics_database_url_env='MASH_TEST_ANALYTICS_POSTGRES_URL'\n\
             qdrant_url_env='MASH_TEST_QDRANT_URL'\n\
             qdrant_grpc_url_env='MASH_TEST_QDRANT_GRPC_URL'\n\
             data_dir={data:?}\n\
             [views.build]\nrepresentations='lexical-only'\n\
             [[nodes]]\ngroup_id={group:?}\nnode_id='first'\ntoken_env='MASH_HTTP_FIRST'\n\
             [[nodes]]\ngroup_id={group:?}\nnode_id='second'\ntoken_env='MASH_HTTP_SECOND'\n\
             [[nodes]]\ngroup_id={other:?}\nnode_id='first'\ntoken_env='MASH_HTTP_OTHER'\n",
            data = root.path().join("service").to_str().unwrap(),
            other = format!("{group}-other")
        );
        let config = format!("{config}{}", table.replace("GROUP", &group));
        std::fs::write(root.path().join("server.toml"), config).unwrap();
        let child = Self::spawn(root.path(), trace, &endpoints, false);
        let mut service = Self {
            child,
            root,
            url: String::new(),
            group,
            client: reqwest::Client::builder()
                .default_headers(client_headers())
                .timeout(Duration::from_secs(120))
                .build()
                .unwrap(),
            trace,
            endpoints,
            logs: std::sync::Arc::default(),
        };
        service.await_ready();
        service
    }

    fn spawn(root: &std::path::Path, trace: bool, endpoints: &Endpoints, replay: bool) -> Child {
        let mut command = std::process::Command::new(
            std::env::var_os("MASH_TEST_SERVER_BINARY")
                .expect("set MASH_TEST_SERVER_BINARY to the current mash-server binary"),
        );
        if replay {
            command.arg("--replay-views");
        }
        // Topics embed with the service's models, when the test has them.
        if let Some(models) = std::env::var_os("MASH_TEST_MODELS_DIR") {
            command.arg("--models-dir").arg(models);
        }
        command
            .arg("--server-config")
            .arg(root.join("server.toml"))
            .env("MASH_HTTP_FIRST", FIRST)
            .env("MASH_HTTP_SECOND", SECOND)
            .env("MASH_HTTP_OTHER", OTHER)
            .env("MASH_TEST_ANNOTATION_KEY", "fixture-annotation-key")
            .env("MASH_TEST_POSTGRES_URL", &endpoints.postgres)
            .env("MASH_TEST_ANALYTICS_POSTGRES_URL", &endpoints.reader)
            .env("MASH_TEST_QDRANT_URL", &endpoints.qdrant)
            .env("MASH_TEST_QDRANT_GRPC_URL", &endpoints.grpc)
            .env("MASH_TEST_EXIT_WITH_STDIN", "1")
            .env("MASH_TEST_BACKGROUND_TICK_MS", "200")
            .env("MASH_TRACE", if trace { "1" } else { "0" })
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn await_ready(&mut self) {
        let stderr = self.child.stderr.take().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let logs = self.logs.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr).lines() {
                let line = line.unwrap();
                logs.lock().unwrap().push(line.clone());
                let _ = sender.send(line);
            }
        });
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut startup = Vec::new();
        loop {
            let line = receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| panic!("service startup {error}: {startup:?}"));
            if let Ok(listening) = serde_json::from_str::<Listening>(&line) {
                self.url = format!("http://{}", listening.listening);
                return;
            }
            startup.push(line);
        }
    }

    pub(super) fn restart(&mut self) {
        self.stop();
        self.resume(self.endpoints.clone(), false);
    }

    pub(super) fn stop(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    pub(super) fn resume(&mut self, endpoints: Endpoints, replay: bool) {
        self.endpoints = endpoints;
        self.child = Self::spawn(self.root.path(), self.trace, &self.endpoints, replay);
        self.await_ready();
    }

    pub(super) fn logs(&self) -> String {
        self.logs.lock().unwrap().join("\n")
    }

    pub(super) fn url(&self) -> &str {
        &self.url
    }

    pub(super) async fn post<T: Serialize>(
        &self,
        route: &str,
        token: &str,
        body: &T,
    ) -> reqwest::Response {
        self.request(reqwest::Method::POST, route, token)
            .json(body)
            .send()
            .await
            .unwrap()
    }

    pub(super) async fn get(&self, route: &str, token: &str) -> reqwest::Response {
        self.request(reqwest::Method::GET, route, token)
            .send()
            .await
            .unwrap()
    }

    pub(super) fn request(
        &self,
        method: reqwest::Method,
        route: &str,
        token: &str,
    ) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("{}/v1/{route}", self.url))
            .bearer_auth(token)
    }

    pub(super) async fn json<T: Serialize, R: DeserializeOwned>(
        &self,
        route: &str,
        token: &str,
        body: &T,
    ) -> R {
        let response = self.post(route, token, body).await;
        let status = response.status();
        let text = response.text().await.unwrap();
        assert!(status.is_success(), "{route} {status}: {text}");
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{route}: {error}: {text}"))
    }

    pub(super) async fn upload(&self, token: &str, upload: &Upload) -> Receipt {
        let receipt = self.json("ingestion", token, upload).await;
        upload.verify_receipt(&receipt).unwrap();
        receipt
    }

    pub(super) async fn chat(&self, token: &str, offset: u32, limit: u32) -> HistoryWindow {
        self.json(
            "chat",
            token,
            &mash_protocol::shared::protocol::ChatPage {
                node_id: "first".into(),
                chat_id: "conversation".into(),
                offset,
                limit,
            },
        )
        .await
    }

    pub(super) async fn cleanup(&self) {
        let url = &self.endpoints.qdrant;
        for group in [&self.group, &format!("{}-other", self.group)] {
            for suffix in ["state", "messages"] {
                let response = self
                    .client
                    .delete(format!(
                        "{url}/collections/mash_views_{}_{suffix}",
                        blake3::hash(group.as_bytes()).to_hex()
                    ))
                    .send()
                    .await
                    .unwrap();
                assert!(
                    response.status().is_success()
                        || response.status() == reqwest::StatusCode::NOT_FOUND
                );
            }
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The headers Mash's own client names itself with: this build's protocol
/// and release. Without them the service refuses a request as a Mash from
/// before protocol versions.
pub(super) fn client_headers() -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    mash_protocol::shared::client::window::insert(&mut headers);
    headers
}
