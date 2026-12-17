use super::*;
use mash_app::core::questions::progress::Phase;
use std::sync::atomic::{AtomicBool, Ordering};

#[tokio::test]
async fn report_question_stream_delivers_progress_before_completion_and_ends_on_error() {
    let (sender, receiver) = tokio::sync::watch::channel(Snapshot::default());
    let release = tokio::sync::Notify::new();
    let work = async {
        sender.send_modify(|snapshot| snapshot.phase = Phase::Running);
        release.notified().await;
        Err(AppError::configuration("fixture failure"))
    };
    let stream = updates(work, receiver);
    tokio::pin!(stream);
    assert!(
        matches!(stream.next().await, Some(Update::Progress { snapshot }) if snapshot.phase == Phase::Planning)
    );
    assert!(
        matches!(stream.next().await, Some(Update::Progress { snapshot }) if snapshot.phase == Phase::Running)
    );
    release.notify_one();
    assert!(
        matches!(stream.next().await, Some(Update::Failed { message }) if message == "fixture failure")
    );
    assert!(stream.next().await.is_none());
}

struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn closing_a_report_question_stream_drops_its_in_flight_work() {
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = Dropped(Arc::clone(&dropped));
    let (sender, receiver) = tokio::sync::watch::channel(Snapshot::default());
    let work = async move {
        let _guard = guard;
        sender.send_modify(|snapshot| snapshot.phase = Phase::Running);
        std::future::pending::<Result<Answered, AppError>>().await
    };
    let mut stream = Box::pin(updates(work, receiver));
    stream.next().await.unwrap();
    stream.next().await.unwrap();
    assert!(!dropped.load(Ordering::SeqCst));
    drop(stream);
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn report_question_stream_requires_the_same_origin_as_other_posts() {
    assert!(crate::access::takes_post(PATH));
}
