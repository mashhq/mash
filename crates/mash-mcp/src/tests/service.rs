//! Loopback typed service responses for the MCP transport/presentation boundary.
use super::*;

pub(super) struct Fixture {
    pub(super) mash: Mash,
    task: tokio::task::JoinHandle<()>,
}

impl Fixture {
    pub(super) async fn client(&self) -> rmcp::service::RunningService<rmcp::RoleClient, ()> {
        let server = self.mash.clone();
        let (server_io, client_io) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move { server.serve(server_io).await.unwrap().waiting().await });
        ().serve(client_io).await.unwrap()
    }

    pub(super) async fn start(
        directory: &std::path::Path,
        router: axum::Router,
        options: &str,
    ) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let config = directory.join("config.toml");
        std::fs::write(&config, format!(
            "version=1\nproviders={{}}\n{options}\n[server]\napi_url='http://{address}'\ngroup_id='group'\nnode_id='machine'\ntoken_env='PATH'\n"
        )).unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            mash: Mash {
                runtime: None,
                paths: Arc::new(Paths {
                    config: Some(config),
                    db: None,
                    models_dir: Some(directory.join("missing-models")),
                }),
                gate: Arc::default(),
                model_work: Arc::new(tokio::sync::Semaphore::new(0)),
            },
            task,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
