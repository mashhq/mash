//! Mashy's lookup boundary, including the question ladder's checked progress.
//! The outer conversation still receives the normal lookup result and writes
//! its final reply. A snapshot is always a replacement, including a reset.
use super::{Dash, Event, Function, Reader, lookups, say};
use mash_app::core::questions::progress::{self, Progress};
use tokio::sync::mpsc;

pub(super) async fn lookup(
    state: &Dash,
    reader: &mut Reader,
    call: &Function,
    events: &mpsc::Sender<Event>,
) -> String {
    let started = std::time::Instant::now();
    let name = lookups::NAMES
        .iter()
        .find(|name| **name == call.name)
        .copied()
        .unwrap_or("unknown");
    let result = if name == "ask" {
        question(events, Box::pin(lookups::run(state, reader, call))).await
    } else {
        lookups::run(state, reader, call).await
    };
    tracing::info!(
        name,
        result_chars = result.chars().count(),
        elapsed_ms = crate::progress::milliseconds(started),
        "assistant_lookup"
    );
    result
}

async fn question<T>(
    events: &mpsc::Sender<Event>,
    work: impl std::future::Future<Output = T>,
) -> T {
    let (progress, mut snapshots) = Progress::channel();
    snapshots.mark_changed();
    let work = progress::scope(progress, work);
    let publish = async {
        while snapshots.changed().await.is_ok() {
            let snapshot = snapshots.borrow_and_update().clone();
            say(
                events,
                Event::QuestionProgress {
                    snapshot: Box::new(snapshot),
                },
            )
            .await;
        }
    };
    let (result, ()) = tokio::join!(work, publish);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use mash_app::core::questions;

    #[tokio::test]
    async fn mashy_question_progress_carries_the_core_failure_and_finishes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("node.toml");
        std::fs::write(&path, "version=1\nproviders={}\n").unwrap();
        let configuration = mash_app::config::load(Some(&path)).unwrap();
        let (events, mut receiver) = mpsc::channel(32);
        let request = questions::Request {
            question: String::new(),
            nodes: None,
            scope: mash_app::analytics::QueryScope::default(),
            time_zone: None,
            plan: None,
            approved: None,
        };
        let work = questions::answer(
            &configuration,
            request,
            &questions::Reader::Caller,
            questions::Asked {
                surface: mash_app::shared::protocol::questions::Surface::Mashy,
                kept_at: None,
            },
        );
        assert!(
            tokio::time::timeout(
                std::time::Duration::from_secs(5),
                question(&events, Box::pin(work))
            )
            .await
            .unwrap()
            .is_err()
        );
        drop(events);
        let mut last = None;
        while let Some(event) = receiver.recv().await {
            let Event::QuestionProgress { snapshot } = event else {
                panic!("question progress only")
            };
            last = Some(snapshot);
        }
        let last = last.unwrap();
        assert_eq!(last.phase, progress::Phase::Failed);
        assert_eq!(last.parts, Vec::<questions::answer::Part>::new());
    }
}
