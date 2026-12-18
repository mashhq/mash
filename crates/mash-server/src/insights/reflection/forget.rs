//! Canonical forgets clean private copies under the same bounded admission.
use super::{Work, store};
use crate::insights::{analysis, budget, dispatch};
use mash_protocol::insights::forget::{Forgot, TIMEOUT_MS};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

/// Only a committed canonical mutation supplies these identities. The group
/// directory comes from authentication, never from a browser or runtime body.
pub(in crate::insights) async fn run(
    root: &Path,
    group: &str,
    capacity: Arc<Semaphore>,
    forgot: Forgot<'_>,
) -> Option<u64> {
    remove(
        root,
        group,
        capacity,
        forgot,
        Duration::from_millis(u64::from(TIMEOUT_MS)),
    )
    .await
}

async fn remove(
    root: &Path,
    group: &str,
    capacity: Arc<Semaphore>,
    forgot: Forgot<'_>,
    limit: Duration,
) -> Option<u64> {
    let deadline = Instant::now() + limit;
    let directory = root.join(blake3::hash(group.as_bytes()).to_hex().as_str());
    let (id, chat) = match forgot {
        Forgot::Chat(id) => (id.to_owned(), true),
        Forgot::Record(id) => (id.to_owned(), false),
    };
    let cancelled = analysis::Cancellation(Arc::new(AtomicBool::new(false)));
    let signal = cancelled.0.clone();
    let result = tokio::time::timeout(limit, async move {
        let permit = capacity.acquire_owned().await.ok()?;
        dispatch::task(
            permit,
            deadline.saturating_duration_since(Instant::now()),
            move || {
                let (chats, records) = if chat {
                    (BTreeSet::from([id.as_str()]), BTreeSet::new())
                } else {
                    (BTreeSet::new(), BTreeSet::from([id.as_str()]))
                };
                store::forget(
                    &directory,
                    &chats,
                    &records,
                    &Work {
                        deadline,
                        cancelled: &signal,
                        max_bytes: budget::DECODED_BYTES,
                    },
                )
            },
        )
        .await
        .ok()?
        .and_then(|(result, _permit)| result.ok())
    })
    .await
    .ok()
    .flatten();
    if result.is_none() {
        tracing::warn!("Insights could not remove private reflection copies after a forget");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(root: &Path, group: &str) -> std::path::PathBuf {
        let directory = root
            .join(blake3::hash(group.as_bytes()).to_hex().as_str())
            .join("reflections");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("synthetic.facts.json");
        std::fs::write(&path, b"private derived facts").unwrap();
        path
    }

    #[tokio::test]
    async fn reflection_forget_without_python_cleans_only_authenticated_group() {
        let root = tempfile::tempdir().unwrap();
        let first = facts(root.path(), "first");
        let second = facts(root.path(), "second");
        let capacity = Arc::new(Semaphore::new(1));
        assert_eq!(
            run(
                root.path(),
                "first",
                capacity.clone(),
                Forgot::Chat("same-chat")
            )
            .await,
            Some(1)
        );
        assert!(!first.exists());
        assert!(second.exists());
        assert_eq!(
            run(
                root.path(),
                "second",
                capacity.clone(),
                Forgot::Record("record")
            )
            .await,
            Some(1)
        );
        assert!(!second.exists());
        assert_eq!(capacity.available_permits(), 1);
    }

    #[tokio::test]
    async fn reflection_forget_deadline_includes_waiting_for_admission() {
        let root = tempfile::tempdir().unwrap();
        let file = facts(root.path(), "group");
        let capacity = Arc::new(Semaphore::new(1));
        let held = capacity.clone().acquire_owned().await.unwrap();
        assert_eq!(
            remove(
                root.path(),
                "group",
                capacity.clone(),
                Forgot::Chat("chat"),
                Duration::from_millis(10)
            )
            .await,
            None
        );
        drop(held);
        assert!(file.exists());
        assert_eq!(capacity.available_permits(), 1);
    }
}
