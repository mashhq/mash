//! Starting the shared index's HTTP service and running it until it is told
//! to stop.
use super::{
    App, AppError, Listening, admission, configuration, insights, join, presence, roster, router,
    shared, store, usage,
};
use futures_util::{FutureExt, future::BoxFuture};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How long a starting server waits for a Qdrant that is still starting.
const QDRANT_STARTING: Duration = Duration::from_secs(60);
const PAUSE: Duration = Duration::from_millis(500);

/// Run `start`, again while it reports that Qdrant cannot be reached and
/// `limit` has not passed. The service's containers start together, so the
/// server can be up before Qdrant listens; a server that exited then would
/// be reported as a failed start. PostgreSQL is waited for where the history
/// store opens.
async fn once_qdrant_answers<Started, Starting>(
    limit: Duration,
    mut start: impl FnMut() -> Starting,
) -> Result<Started, AppError>
where
    Starting: Future<Output = Result<Started, AppError>>,
{
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        match start().await {
            Err(error)
                if error.error.kind == crate::ErrorKind::QdrantUnavailable
                    && tokio::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(PAUSE).await;
            }
            done => return done,
        }
    }
}

/// Explicit operator changes applied before serving.
pub struct Activation {
    pub deployment_gate: Option<std::path::PathBuf>,
    pub views: bool,
    pub query: bool,
    pub memory: bool,
}

/// Serves the shared index until the process is told to stop. `models` is
/// used to replay views from canonical history before serving.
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
    let deployment = crate::deployment::Gate::open(
        activation.deployment_gate.as_deref(),
        mash_model::build::revision(),
    )
    .await?;
    if replay && !deployment.active().await {
        return Err(AppError::configuration(
            "search replay requires an activated deployment",
        ));
    }
    let config = configuration::load(path).await?;
    let identities = configuration::identities(&config)?;
    let members = configuration::members(&config);
    let store = once_qdrant_answers(QDRANT_STARTING, || {
        store::initialize(
            &config,
            &members,
            activation.views,
            activation.query,
            activation.memory,
        )
    })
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
    let usage = usage::Recorder::start(store.history().clone(), config.usage, deployment.clone());
    let app = App {
        deployment,
        activity: shared::activity::Registry::default(),
        mutation_capacity: config.max_concurrent_uploads,
        store,
        nodes: roster::Nodes::fixed(identities),
        topic_changes: Arc::default(),
        live: Some(live.clone()),
        joins: Arc::new(tokio::sync::Semaphore::new(join::CONCURRENT)),
        uploads: Arc::new(tokio::sync::Semaphore::new(config.max_concurrent_uploads)),
        waiters: Arc::new(tokio::sync::Semaphore::new(admission::MAX_WAITERS)),
        presence: presence::Presence::default(),
        insights: match config.insights_url()? {
            Some(url) => Some(Arc::new(insights::Runtime::new(
                url,
                config.insights_token()?,
            )?)),
            None => None,
        },
        insights_capacity: insights::capacity(),
        insights_reports: config
            .insights_reports_dir()?
            .map(|path| Arc::new(path.to_path_buf())),
        #[cfg(test)]
        prepare_pause: None,
        usage,
        annotations: crate::annotations::Annotations::configured(config.annotation.clone()),
        assistant: crate::assistant::Gateway::configured(config.assistant.clone()),
    };
    // The first status says the server runs; a file that does not apply
    // keeps the tokens it started with.
    if app.deployment.active().await
        && let Err(error) = roster::refresh(&app, &live, true).await
    {
        tracing::warn!(message = %error.error.message, "could not apply the added-machines file");
    }
    let watch = roster::spawn_watch(app.clone(), live);
    // Background annotation, for the groups whose configuration opted in.
    let background = crate::annotations::background::spawn(app.clone());
    let topic_maintenance = crate::topics::maintenance::spawn(app.clone());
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
    topic_maintenance.abort();
    if let Some(background) = background {
        background.abort();
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn unreachable_qdrant() -> AppError {
        AppError::new(7, crate::ErrorKind::QdrantUnavailable, "made up", true)
    }

    #[tokio::test]
    async fn a_server_waits_for_qdrant_to_listen() {
        let attempts = AtomicU32::new(0);
        let started = once_qdrant_answers(Duration::from_secs(30), || async {
            if attempts.fetch_add(1, Ordering::SeqCst) < 2 {
                Err(unreachable_qdrant())
            } else {
                Ok("started")
            }
        })
        .await;
        assert_eq!(started.unwrap(), "started");
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_server_gives_up_on_qdrant_after_the_limit_and_on_other_failures_at_once() {
        let began = std::time::Instant::now();
        let never: Result<(), _> = once_qdrant_answers(Duration::from_millis(600), || async {
            Err(unreachable_qdrant())
        })
        .await;
        assert_eq!(
            never.unwrap_err().error.kind,
            crate::ErrorKind::QdrantUnavailable
        );
        assert!(began.elapsed() >= Duration::from_millis(600));

        let attempts = AtomicU32::new(0);
        let other: Result<(), _> = once_qdrant_answers(Duration::from_secs(30), || async {
            attempts.fetch_add(1, Ordering::SeqCst);
            Err(AppError::configuration("made up"))
        })
        .await;
        assert!(other.is_err());
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }
}
