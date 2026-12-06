//! Starting the shared index's HTTP service and running it until it is told
//! to stop.
use super::{
    App, AppError, Listening, admission, configuration, insights, join, presence, roster, router,
    shared, store,
};
use futures_util::{FutureExt, future::BoxFuture};
use std::path::Path;
use std::sync::Arc;

/// Explicit operator changes applied before serving.
pub struct Activation {
    pub views: bool,
    pub query: bool,
    pub memory: bool,
}

/// Serves the shared index until the process is told to stop. `models` is
/// used to replay views from silver before serving.
///
/// The future is boxed here so that it is compiled in this crate, once. An
/// `async fn` is compiled where it is first polled, which for this one is the
/// executables' package: that package is rebuilt for every commit and would
/// compile the whole server again each time.
pub fn run<'a>(
    path: &'a Path,
    activation: Activation,
    models: &'a Path,
    replay: bool,
) -> BoxFuture<'a, Result<(), AppError>> {
    serve(path, activation, models, replay).boxed()
}

async fn serve(
    path: &Path,
    activation: Activation,
    models: &Path,
    replay: bool,
) -> Result<(), AppError> {
    let config = configuration::load(path).await?;
    let identities = configuration::identities(&config)?;
    let members = configuration::members(&config);
    let store = store::initialize(
        &config,
        &members,
        activation.views,
        activation.query,
        activation.memory,
    )
    .await?
    .with_response_redaction(crate::redaction::Policy::new(config.redaction.responses))
    .with_models(models.to_path_buf());
    if replay {
        for identity in &members {
            let replayed = store.replay(identity, models).await?;
            crate::write_json(&mut std::io::stderr(), &replayed)?;
        }
    }
    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .map_err(|_| AppError::configuration("could not bind HTTP listener"))?;
    let address = listener
        .local_addr()
        .map_err(|_| AppError::internal("get HTTP listener address"))?;
    crate::write_json(&mut std::io::stderr(), &Listening { listening: address })?;
    let live = roster::Live::new(path.to_path_buf(), address.to_string());
    let app = App {
        activity: shared::activity::Registry::default(),
        mutation_capacity: config.max_concurrent_uploads,
        store,
        nodes: roster::Nodes::fixed(identities),
        live: Some(live.clone()),
        joins: Arc::new(tokio::sync::Semaphore::new(join::CONCURRENT)),
        uploads: Arc::new(tokio::sync::Semaphore::new(config.max_concurrent_uploads)),
        waiters: Arc::new(tokio::sync::Semaphore::new(admission::MAX_WAITERS)),
        presence: presence::Presence::default(),
        insights: config
            .insights_url()?
            .map(insights::Runtime::new)
            .transpose()?
            .map(Arc::new),
    };
    // The first status says the server runs; a file that does not apply
    // keeps the tokens it started with.
    if let Err(error) = roster::refresh(&app, &live, true).await {
        tracing::warn!(message = %error.error.message, "could not apply the added-machines file");
    }
    let watch = roster::spawn_watch(app.clone(), live);
    let stopping = app.store.clone();
    let served = axum::serve(listener, router(app))
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                () = test_parent_exit() => {}
            }
            // Open event streams would otherwise hold the server open.
            stopping.events().stop();
        })
        .await
        .map_err(|_| AppError::internal("HTTP server failed"));
    watch.abort();
    served
}

/// Test servers exit once the test that spawned them does: the test holds the
/// write end of stdin, which the kernel closes however the test ends.
#[cfg(debug_assertions)]
async fn test_parent_exit() {
    if std::env::var_os("MASH_TEST_EXIT_WITH_STDIN").is_none() {
        return std::future::pending().await;
    }
    let mut stdin = tokio::io::stdin();
    let mut buffer = [0; 64];
    while tokio::io::AsyncReadExt::read(&mut stdin, &mut buffer)
        .await
        .is_ok_and(|read| read > 0)
    {}
}

#[cfg(not(debug_assertions))]
async fn test_parent_exit() {
    std::future::pending::<()>().await;
}
