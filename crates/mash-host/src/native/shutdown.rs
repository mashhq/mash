//! Shutdown budgets include every child because the owner stops them in order.
use std::time::Duration;

// A fast PostgreSQL shutdown checkpoints before exiting. On a busy disk
// this can take minutes. Expiry ends the caller's observation, never the
// database process: the owner keeps waiting for its checkpoint to finish.
pub(super) const POSTGRES: Duration = Duration::from_mins(10);
pub(super) const QDRANT: Duration = Duration::from_secs(30);
pub(super) const SERVER: Duration = Duration::from_secs(30);
pub(super) const INSIGHTS: Duration = Duration::from_secs(20);
pub(super) const OWNER: Duration = Duration::from_secs(
    POSTGRES.as_secs() + QDRANT.as_secs() + SERVER.as_secs() + INSIGHTS.as_secs() + 20,
);
// The manager must get time to reap the owner and finish its own command.
pub(super) const COMMAND: Duration = Duration::from_secs(OWNER.as_secs() + 20);

/// Keep a slow stop visible on stderr; stdout remains the command's JSON.
pub(super) async fn waiting<T>(operation: impl Future<Output = T>, name: &str) -> T {
    progress(operation, |elapsed| {
        eprintln!(
            "mash service: waiting for {name} to stop ({} s)",
            elapsed.as_secs()
        );
    })
    .await
}

async fn progress<T>(operation: impl Future<Output = T>, mut report: impl FnMut(Duration)) -> T {
    let started = tokio::time::Instant::now();
    let interval = Duration::from_secs(10);
    let mut ticks = tokio::time::interval_at(started + interval, interval);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tokio::pin!(operation);
    loop {
        tokio::select! {
            biased;
            result = &mut operation => return result,
            _ = ticks.tick() => report(started.elapsed()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_slow_shutdown_reports_progress_and_preserves_its_result() {
        let mut reported = Vec::new();
        let result = progress(
            async {
                tokio::time::sleep(Duration::from_secs(25)).await;
                42
            },
            |elapsed| reported.push(elapsed.as_secs()),
        )
        .await;
        assert_eq!(result, 42);
        assert_eq!(reported, [10, 20]);
    }
}
