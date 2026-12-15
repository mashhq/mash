//! Progress notifications for a tool call that asked for them.
//!
//! The application core reports progress as events to the sink in scope;
//! here they become MCP progress notifications on the request's token, in
//! order, until the work ends. Intermediate events may drop when the client
//! reads slowly, and a client that stops taking them stops being sent any,
//! but the work goes on either way.
use futures_util::FutureExt;
use mash_model::progress;
use rmcp::{RoleServer, model::ProgressToken, service::RequestContext};
use std::future::Future;

/// Run `work`, sending its progress events to the client as notifications
/// on `token`.
pub(crate) async fn with_progress<T>(
    context: &RequestContext<RoleServer>,
    token: ProgressToken,
    work: impl Future<Output = T> + Send,
) -> T {
    let (sender, mut events) = tokio::sync::mpsc::channel(64);
    let (finished, done) = tokio::sync::oneshot::channel();
    let work = async {
        let result = progress::scope(sender, work).boxed().await;
        let _ = finished.send(());
        result
    };
    let notifications = async {
        tokio::pin!(done);
        let mut sequence = 0.0;
        let mut complete = false;
        loop {
            let event = tokio::select! {
                _ = &mut done, if !complete => {
                    complete = true;
                    events.close();
                    continue;
                }
                event = events.recv() => match event { Some(event) => event, None => break },
            };
            sequence += 1.0;
            let mut notification =
                rmcp::model::ProgressNotificationParam::new(token.clone(), sequence)
                    .with_message(progress::display(&event));
            let mut meta = rmcp::model::NotificationMetaObject::new();
            if let Ok(event) = serde_json::to_value(&event) {
                meta.insert("io.getmash/index-progress".to_owned(), event);
            }
            notification.meta = Some(meta);
            if !matches!(
                tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    context.peer.notify_progress(notification)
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
