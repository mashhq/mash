//! Provider mutations through the public client and real PostgreSQL service.
use crate::core::{IndexRequest, Operation, Paths, Request, Response};
use crate::provider::Provider;
use mash_server::test_support::Service;
use mash_silver::ingestion::Stamp;
use std::{collections::BTreeMap, path::Path};

mod antigravity;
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
                models_dir: None,
            },
        }
    }

    async fn index(&self) -> Result<mash_sync::delivery::scan::Summary, crate::AppError> {
        self.index_with(IndexRequest::default()).await
    }

    async fn index_with(
        &self,
        request: IndexRequest,
    ) -> Result<mash_sync::delivery::scan::Summary, crate::AppError> {
        let Response::Index(response) = crate::core::execute(Request {
            paths: self.paths.clone(),
            operation: Operation::Index(request),
        })
        .await?
        else {
            panic!("index response")
        };
        Ok(response.summary)
    }

    async fn rows(&self) -> Vec<crate::shared::protocol::MessageRecord> {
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
        #[derive(serde::Deserialize)]
        struct State {
            checkpoints: BTreeMap<String, Stamp>,
        }
        let file = self
            .paths
            .config
            .as_ref()
            .unwrap()
            .parent()
            .unwrap()
            .join("ingestion/state.json");
        serde_json::from_slice::<State>(&std::fs::read(file).unwrap())
            .unwrap()
            .checkpoints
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
        let status = mash_sync::delivery::inspect(&directory).unwrap().unwrap();
        assert_eq!(status.pending_commands, 0);
        assert_eq!(status.pending_sources, 0);
        self.service.cleanup().await;
    }
}
