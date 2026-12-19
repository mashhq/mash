//! Disposable real-router fixtures for client transport and canonical-history tests.
use super::{App, Identity, admission, configuration, presence, roster, router, shared, store};
use mash_ingest::ingestion::{Command, Receipt, Stamp, Upload};
use std::{path::Path, sync::Arc};

/// An HTTP client that names this build's protocol and release on every
/// request, as Mash's own client does. Tests that call the service directly
/// use it, or the service refuses them as a Mash from before protocol
/// versions.
pub fn client() -> reqwest::Client {
    let mut headers = reqwest::header::HeaderMap::new();
    shared::client::window::insert(&mut headers);
    reqwest::Client::builder()
        .default_headers(headers)
        .build()
        .expect("test HTTP client")
}

pub struct Service {
    pub url: String,
    pub identity: Identity,
    pub store: store::Store,
    pub mutations: Arc<tokio::sync::Semaphore>,
    pub waiters: Arc<tokio::sync::Semaphore>,
    task: tokio::task::JoinHandle<()>,
    sequence: tokio::sync::Mutex<u64>,
}

impl Service {
    /// Requires disposable PostgreSQL and Qdrant endpoints in `MASH_TEST_*` variables.
    pub async fn start(directory: &Path) -> Self {
        Self::configured(directory, None, mash_model::redaction::Policy::ON).await
    }

    /// Run dense ingestion against models installed explicitly by the test operator.
    pub async fn start_with_models(directory: &Path, models: &Path) -> Self {
        Self::configured(directory, Some(models), mash_model::redaction::Policy::ON).await
    }

    pub async fn start_with_response_redaction(
        directory: &Path,
        policy: mash_model::redaction::Policy,
    ) -> Self {
        Self::configured(directory, None, policy).await
    }

    /// A service that annotates for its group with the OpenAI-compatible
    /// service at `base_url` (made up by the test) and a made-up key.
    pub async fn start_annotating(directory: &Path, base_url: &str) -> Self {
        let annotation: configuration::Annotation = toml::from_str(&format!(
            "base_url={base_url:?}\ntoken_env='MASH_TEST_ANNOTATION_KEY'\nmodel='fixture/model'\n\
             [groups.\"mcp-{}\"]\nconcurrency=2\n",
            directory.file_name().unwrap().to_string_lossy()
        ))
        .unwrap();
        Self::built(
            directory,
            None,
            mash_model::redaction::Policy::ON,
            crate::annotations::Annotations::with_token(annotation, "fixture-key"),
            crate::assistant::Gateway::default(),
        )
        .await
    }

    #[cfg(test)]
    pub(crate) async fn start_with_assistant(directory: &Path, base_url: &str) -> Self {
        let group = format!("mcp-{}", directory.file_name().unwrap().to_string_lossy());
        Self::built(
            directory,
            None,
            mash_model::redaction::Policy::ON,
            crate::annotations::Annotations::default(),
            Self::test_assistant(&group, base_url),
        )
        .await
    }

    #[cfg(test)]
    pub(crate) async fn start_analytics_with_assistant(directory: &Path, base_url: &str) -> Self {
        let identity = Identity {
            group_id: format!("mcp-{}", directory.file_name().unwrap().to_string_lossy()),
            node_id: "machine".into(),
            generation: String::new(),
            dimensions: 384,
        };
        let history = mash_history::history::HistoryStore::for_test_with_analytics()
            .await
            .unwrap();
        history.admit(&identity).await.unwrap();
        let store = store::Store::new(
            history,
            mash_search::views::qdrant::Store::unavailable(),
            64 * 1024 * 1024,
            std::slice::from_ref(&identity),
        );
        let token = std::env::var("MASH_TEST_API_TOKEN").unwrap();
        let identities =
            std::collections::HashMap::from([(blake3::hash(token.as_bytes()), identity.clone())]);
        let assistant = Self::test_assistant(&identity.group_id, base_url);
        Self::serve(
            store,
            identities,
            identity,
            crate::annotations::Annotations::default(),
            assistant,
        )
        .await
    }

    #[cfg(test)]
    fn test_assistant(group: &str, base_url: &str) -> crate::assistant::Gateway {
        let configuration: configuration::Assistant = toml::from_str(&format!(
            "base_url={base_url:?}\ntoken_env='MASH_TEST_ASSISTANT_KEY'\nmodel='fixture/model'\n[groups.{group:?}]\n"
        )).unwrap();
        crate::assistant::Gateway::with_token(configuration, "fixture-assistant-key")
    }

    async fn configured(
        directory: &Path,
        models: Option<&Path>,
        policy: mash_model::redaction::Policy,
    ) -> Self {
        Self::built(
            directory,
            models,
            policy,
            crate::annotations::Annotations::default(),
            crate::assistant::Gateway::default(),
        )
        .await
    }

    async fn built(
        directory: &Path,
        models: Option<&Path>,
        policy: mash_model::redaction::Policy,
        annotations: crate::annotations::Annotations,
        assistant: crate::assistant::Gateway,
    ) -> Self {
        let group = format!("mcp-{}", directory.file_name().unwrap().to_string_lossy());
        let representations = if models.is_some() {
            "lexical-and-dense"
        } else {
            "lexical-only"
        };
        let configuration: configuration::Configuration = toml::from_str(&format!(
            "version=1\ndatabase_url_env='MASH_TEST_POSTGRES_URL'\n\
             analytics_database_url_env='MASH_TEST_ANALYTICS_POSTGRES_URL'\n\
             qdrant_url_env='MASH_TEST_QDRANT_URL'\n\
             qdrant_grpc_url_env='MASH_TEST_QDRANT_GRPC_URL'\n\
             data_dir={data:?}\n[redaction]\nresponses={responses}\n\
             [views.build]\nrepresentations={representations:?}\n\
             [[nodes]]\ngroup_id={group:?}\nnode_id='machine'\ntoken_env='MASH_TEST_API_TOKEN'\n",
            data = directory.join("service").to_str().unwrap(),
            responses = policy.enabled(),
        ))
        .unwrap();
        let members = configuration::members(&configuration);
        let mut store = store::initialize_for_test(&configuration, &members)
            .await
            .unwrap()
            .with_response_redaction(policy);
        if let Some(models) = models {
            store = store.with_models(models.to_owned());
        }
        if std::env::var_os("MASH_TEST_OVERLAP_SEARCH").as_deref()
            == Some(std::ffi::OsStr::new("1"))
        {
            store = store.with_overlapping_ingestion_for_test();
        }
        Self::serve(
            store,
            configuration::identities(&configuration).unwrap(),
            members[0].clone(),
            annotations,
            assistant,
        )
        .await
    }

    pub async fn with_store(
        store: store::Store,
        identities: std::collections::HashMap<blake3::Hash, Identity>,
        identity: Identity,
    ) -> Self {
        Self::serve(
            store,
            identities,
            identity,
            crate::annotations::Annotations::default(),
            crate::assistant::Gateway::default(),
        )
        .await
    }

    async fn serve(
        store: store::Store,
        identities: std::collections::HashMap<blake3::Hash, Identity>,
        identity: Identity,
        annotations: crate::annotations::Annotations,
        assistant: crate::assistant::Gateway,
    ) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mutations = Arc::new(tokio::sync::Semaphore::new(4));
        let waiters = Arc::new(tokio::sync::Semaphore::new(admission::MAX_WAITERS));
        let app = App {
            #[cfg(test)]
            prepare_pause: None,
            deployment: crate::deployment::Gate::default(),
            activity: shared::activity::Registry::default(),
            mutation_capacity: 4,
            store: store.clone(),
            nodes: roster::Nodes::fixed(identities),
            topic_changes: Arc::default(),
            live: None,
            joins: Arc::new(tokio::sync::Semaphore::new(4)),
            uploads: mutations.clone(),
            waiters: waiters.clone(),
            presence: presence::Presence::default(),
            insights_reports: None,
            insights_capacity: crate::insights::capacity(),
            usage: crate::usage::Recorder::start(
                store.history().clone(),
                configuration::Usage::default(),
                crate::deployment::Gate::default(),
            ),
            annotations,
            assistant,
        };
        let task = tokio::spawn(async move { axum::serve(listener, router(app)).await.unwrap() });
        Self {
            url,
            identity,
            store,
            mutations,
            waiters,
            task,
            sequence: tokio::sync::Mutex::new(0),
        }
    }

    pub fn configuration(&self) -> String {
        format!(
            "version=1\nproviders={{}}\n[server]\napi_url={:?}\ngroup_id={:?}\nnode_id={:?}\ntoken_env='MASH_TEST_API_TOKEN'\n",
            self.url, self.identity.group_id, self.identity.node_id,
        )
    }

    /// Seed through the current ingestion wire contract, with normal view publication.
    pub async fn seed(&self, chat: &mash_ingest::Chat) {
        self.seed_chat(chat, false).await;
    }

    /// Use the canonical ingestion commands without building search views.
    #[cfg(test)]
    pub(crate) async fn seed_history(&self, chat: &mash_ingest::Chat) {
        self.seed_chat(chat, true).await;
    }

    async fn seed_chat(&self, chat: &mash_ingest::Chat, history_only: bool) {
        let mut sequence = self.sequence.lock().await;
        let scan = format!("scan-{sequence}");
        let attempt = format!("attempt-{sequence}");
        let version = mash_ingest::certificate::interpretation_version(chat.provider);
        let source = mash_ingest::ingestion::Source::from_native(chat.provider, &chat.source);
        let mut commands = vec![
            Command::StartScan {
                scan: scan.clone(),
                provider: chat.provider,
                interpretation_version: version,
                authoritative: false,
                cutoff_modified_ns: None,
                selection: mash_ingest::ingestion::Selection::Everything,
            },
            Command::BeginSource {
                base: None,
                scan: scan.clone(),
                attempt: attempt.clone(),
                source,
                stamp: Stamp {
                    size_bytes: 1,
                    modified_ns: 1,
                    fingerprint: "fixture".into(),
                    interpretation_version: version,
                },
                chat: Box::new(mash_ingest::ingestion::Chat::from_parsed(chat).unwrap()),
            },
        ];
        if let Some(lineage) = &chat.claude_lineage {
            commands.push(Command::AppendLineage {
                attempt: attempt.clone(),
                parents: lineage.clone(),
            });
        }
        let messages: Vec<_> = chat
            .messages
            .rows()
            .unwrap()
            .map(|message| message.unwrap().into_owned())
            .collect();
        for (index, chunk) in messages.chunks(1024).enumerate() {
            commands.push(Command::AppendMessages {
                attempt: attempt.clone(),
                offset: (index * 1024) as u64,
                messages: chunk.to_vec(),
            });
        }
        commands.push(Command::CommitSource {
            attempt,
            messages: messages.len() as u64,
        });
        commands.push(Command::FinishScan {
            scan,
            complete: true,
        });
        for command in commands {
            *sequence += 1;
            let upload = Upload::new("fixture-client".into(), *sequence, command).unwrap();
            let receipt: Receipt = if history_only {
                self.store
                    .history()
                    .ingest(&self.identity, &upload)
                    .await
                    .unwrap()
            } else {
                let response = client()
                    .post(format!("{}/v1/ingestion", self.url))
                    .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
                    .json(&upload)
                    .send()
                    .await
                    .unwrap();
                let status = response.status();
                let body = response.text().await.unwrap();
                assert!(status.is_success(), "{status}: {body}");
                serde_json::from_str(&body).unwrap()
            };
            assert_eq!(receipt.sequence, upload.sequence);
            assert_eq!(receipt.digest, upload.digest);
        }
    }

    pub async fn cleanup(&self) {
        self.store.retire(&self.identity).await.unwrap();
        let remaining = self.store.history().counts(&self.identity).await.unwrap();
        assert_eq!(remaining.chats, 0);
        assert_eq!(remaining.messages, 0);
        let url = std::env::var("MASH_TEST_QDRANT_URL").unwrap();
        for metadata in [true, false] {
            let collection =
                mash_search::views::qdrant::collection(&self.identity.group_id, metadata);
            let response = reqwest::Client::new()
                .delete(format!("{url}/collections/{collection}"))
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

impl Drop for Service {
    fn drop(&mut self) {
        self.store.events().stop();
        self.task.abort();
    }
}
