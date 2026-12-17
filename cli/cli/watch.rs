//! `mash index --watch`: hold the watcher lease, index on every debounced
//! change until interrupted, and say whether a replacement build should
//! take over.
use super::{AppError, Cli, Response, Write, core};

#[derive(serde::Serialize)]
struct WatchRole {
    event: WatchRoleEvent,
    role: crate::watch::Role,
}

#[derive(serde::Serialize)]
enum WatchRoleEvent {
    #[serde(rename = "watch-role")]
    Role,
}

/// Run `index --watch` for `cli`, whose watch flag the caller has cleared so
/// each pass is an ordinary index request.
pub(super) async fn run(cli: Cli, debounce: u64) -> Result<Response, AppError> {
    let mut shutdown_signal = mash_model::platform::shutdown::ShutdownSignal::new()
        .map_err(|_| AppError::internal("register watcher shutdown signals"))?;
    let request = cli.into_request()?;
    let paths = request.paths.clone();
    let lease = std::sync::Arc::new(
        crate::blocking(move || {
            crate::runtime::Lease::register(&paths, crate::runtime::Kind::IndexWatch)
        })
        .await?,
    );
    let (stop, shutdown) = tokio::sync::watch::channel(false);
    let monitor = lease.clone();
    let signal = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            tokio::select! {
                _ = shutdown_signal.receive() => break,
                _ = interval.tick() => {
                    let lease = monitor.clone();
                    if crate::blocking(move || lease.ensure_current()).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = stop.send(true);
    });
    // Checking in runs beside indexing, so a long pass never makes the
    // machine look gone.
    let heartbeat = tokio::spawn(crate::watch::check_in(
        request.paths.config.clone(),
        shutdown.clone(),
    ));
    let role = |role| {
        let _ = crate::write_json(
            &mut std::io::stderr(),
            &WatchRole {
                event: WatchRoleEvent::Role,
                role,
            },
        );
    };
    let admission = lease.clone();
    let watch_request = request.clone();
    let result = crate::watch::run(watch_request.clone(), debounce, shutdown, role, move || {
        let request = watch_request.clone();
        let lease = admission.clone();
        async move {
            crate::blocking(move || lease.ensure_current()).await?;
            let response = core::execute(request).await?;
            let retry = response.needs_retry();
            let mut stdout = std::io::stdout();
            crate::write_json(&mut stdout, &response)?;
            stdout
                .flush()
                .map_err(|_| AppError::internal("flush watch output"))?;
            Ok(retry)
        }
    })
    .await;
    signal.abort();
    heartbeat.abort();
    // The monitor holds the lease; it must be gone before a restart.
    let _ = signal.await;
    let _ = heartbeat.await;
    result?;
    let executable = lease.executable().to_path_buf();
    if let Err(reason) = crate::blocking(move || lease.ensure_current()).await {
        return Ok(Response::WatchReplaced { reason, executable });
    }
    Ok(Response::WatchStopped { watching: false })
}
