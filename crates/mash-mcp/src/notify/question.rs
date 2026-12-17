//! Question snapshots have their own metadata contract, not index phases.
//! Notifications are optional and bounded; the admitted call keeps running
//! if a client disconnects or stops accepting progress.
use mash_app::core::questions::progress::{self, Phase, Progress, Snapshot, State};
use rmcp::{RoleServer, model::ProgressToken, service::RequestContext};
use std::future::Future;

pub(crate) async fn with_progress<T>(
    context: &RequestContext<RoleServer>,
    token: ProgressToken,
    work: impl Future<Output = T> + Send,
) -> T {
    let (progress, mut snapshots) = Progress::channel();
    snapshots.mark_changed();
    let work = progress::scope(progress, work);
    let notifications = async {
        let mut sequence = 0.0;
        // changed() returns the final unseen snapshot even after the last
        // sender is dropped. It then ends, with no detached notification task.
        while snapshots.changed().await.is_ok() {
            let snapshot = snapshots.borrow_and_update().clone();
            sequence += 1.0;
            let mut notification =
                rmcp::model::ProgressNotificationParam::new(token.clone(), sequence)
                    .with_message(message(&snapshot));
            let mut meta = rmcp::model::NotificationMetaObject::new();
            if let Ok(value) = serde_json::to_value(&snapshot) {
                meta.insert("io.getmash/question-progress".into(), value);
            }
            notification.meta = Some(meta);
            if !matches!(
                tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    context.peer.notify_progress(notification),
                )
                .await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    };
    let (result, ()) = tokio::join!(work, notifications);
    result
}

fn message(snapshot: &Snapshot) -> String {
    match snapshot.phase {
        Phase::Planning => "Preparing the question's plan".into(),
        Phase::Running => {
            let done = snapshot
                .steps
                .iter()
                .filter(|step| matches!(step.state, State::Finished { .. }))
                .count();
            format!(
                "Question: {done} of {} steps finished",
                snapshot.steps.len()
            )
        }
        Phase::Writing => format!("Writing the answer: {} checked parts", snapshot.parts.len()),
        Phase::Finished => "Question finished".into(),
        Phase::Failed => "Question failed".into(),
    }
}
