//! Provider mutations through the public client and real PostgreSQL service.
use mash_app::core::{IndexRequest, Operation, Paths, Request, Response};
use mash_app::provider::Provider;
use mash_ingest::ingestion::Stamp;
use mash_server::test_support::Service;
use std::{collections::BTreeMap, path::Path};

mod antigravity;
mod backfill_measure;
mod claude;
mod claude_replay;
mod codex;
mod copilot;
mod cursor;
mod custom;
mod custom_window;
mod opencode;
mod session_save;

struct Fixture {
    service: Service,
    paths: Paths,
}

impl Fixture {
    async fn new(directory: &Path, provider: Provider, root: &Path) -> Self {
        let service = Service::start(directory).await;
        Self::configured(directory, provider, root, service, None)
    }

    fn configured(
        directory: &Path,
        provider: Provider,
        root: &Path,
        service: Service,
        models: Option<&Path>,
    ) -> Self {
        let config = directory.join("config.toml");
        let content = service.configuration().replace(
            "providers={}",
            &format!("providers={{ {provider}={{roots=[{root:?}]}} }}\n[index]\nall_history=true"),
        );
        std::fs::write(&config, content).unwrap();
        Self {
            service,
            paths: Paths {
                config: Some(config),
                models_dir: models.map(Path::to_path_buf),
            },
        }
    }

    async fn index(&self) -> Result<mash_protocol::delivery::scan::Summary, mash_model::AppError> {
        self.index_with(IndexRequest::default()).await
    }

    async fn index_with(
        &self,
        request: IndexRequest,
    ) -> Result<mash_protocol::delivery::scan::Summary, mash_model::AppError> {
        let Response::Index(response) = mash_app::core::execute(Request {
            paths: self.paths.clone(),
            operation: Operation::Index(request),
        })
        .await?
        else {
            panic!("index response")
        };
        Ok(response.into_summary())
    }

    async fn rows(&self) -> Vec<mash_app::shared::protocol::MessageRecord> {
        let history = self.service.store.history();
        let mut rows = Vec::new();
        for chat in history.chats(&self.service.identity).await.unwrap() {
            rows.extend(
                history
                    .chat_messages(&self.service.identity, &chat.id)
                    .await
                    .unwrap(),
            );
        }
        rows
    }

    async fn snapshot(&self) -> String {
        serde_json::to_string(&self.rows().await).unwrap()
    }

    fn checkpoints(&self) -> BTreeMap<String, Stamp> {
        let file = self
            .paths
            .config
            .as_ref()
            .unwrap()
            .parent()
            .unwrap()
            .join("ingestion/queue.sqlite3");
        let queue =
            rusqlite::Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let mut statement = queue
            .prepare("SELECT source, stamp FROM checkpoints")
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .map(|row| {
                let (source, stamp) = row.unwrap();
                (source, serde_json::from_str(&stamp).unwrap())
            })
            .collect()
    }

    async fn assert_retained(&self, snapshot: &str, checkpoints: &BTreeMap<String, Stamp>) {
        assert_eq!(self.snapshot().await, snapshot);
        assert_eq!(&self.checkpoints(), checkpoints);
    }

    async fn cleanup(self) {
        let directory = self
            .paths
            .config
            .as_ref()
            .unwrap()
            .parent()
            .unwrap()
            .join("ingestion");
        let status = mash_protocol::delivery::inspect(&directory)
            .unwrap()
            .unwrap();
        assert_eq!(status.pending_commands, 0);
        assert_eq!(status.pending_sources, 0);
        self.service.cleanup().await;
    }
}
