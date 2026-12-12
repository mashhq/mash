use super::fan_out;
use crate::AppError;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Every future must run to the rendezvous point before any may proceed.
/// Serialized execution would never reach the third arrival and time out.
#[tokio::test]
async fn fan_out_starts_every_node_before_any_finishes() {
    let started = Arc::new(AtomicUsize::new(0));
    let (release, _) = tokio::sync::broadcast::channel::<()>(4);
    let release = Arc::new(release);
    let work = {
        let started = Arc::clone(&started);
        let release = Arc::clone(&release);
        move |node: u64| {
            let started = Arc::clone(&started);
            let sender = Arc::clone(&release);
            let mut receiver = sender.subscribe();
            async move {
                if started.fetch_add(1, Ordering::SeqCst) == 2 {
                    sender.send(()).expect("broadcast receiver");
                }
                receiver.recv().await.expect("fan-out rendezvous");
                Ok::<_, AppError>(node * 10)
            }
        }
    };
    let output = tokio::time::timeout(Duration::from_secs(5), fan_out([1_u64, 2, 3], work))
        .await
        .expect("a slow node must not serialize the others")
        .expect("fan-out succeeds");
    assert_eq!(output, vec![10, 20, 30], "input order is preserved");
}

#[tokio::test]
async fn fan_out_fails_on_an_unavailable_node_without_losing_others() {
    let output: Result<Vec<u64>, AppError> = fan_out([1_u64, 2, 3], |node| async move {
        if node == 2 {
            return Err(AppError::shared("node two is unavailable"));
        }
        Ok(node)
    })
    .await;
    let error = output.expect_err("an unavailable node must fail the group");
    assert!(error.error.message.contains("node two"));
}
