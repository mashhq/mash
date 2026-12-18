//! Canonical forgets clean private copies under the same bounded admission.
use super::{Work, sections, store};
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
        // A successful scan must follow every already-admitted native writer.
        // Tokio's fair queue also holds later requests until both stores finish.
        let slots = u32::try_from(crate::insights::CONCURRENT).ok()?;
        let permit = capacity.acquire_many_owned(slots).await.ok()?;
        dispatch::task(
            permit,
            deadline.saturating_duration_since(Instant::now()),
            move || {
                let (chats, records) = if chat {
                    (BTreeSet::from([id.as_str()]), BTreeSet::new())
                } else {
                    (BTreeSet::new(), BTreeSet::from([id.as_str()]))
                };
                let work = Work {
                    deadline,
                    cancelled: &signal,
                    max_bytes: budget::DECODED_BYTES,
                };
                let reflections = store::forget(&directory, &chats, &records, &work).ok()?;
                let sections =
                    sections::storage::forget(&directory, &chats, &records, &work).ok()?;
                reflections.checked_add(sections)
            },
        )
        .await
        .ok()?
        .and_then(|(result, _permit)| result)
    })
    .await
    .ok()
    .flatten();
    if result.is_none() {
        tracing::warn!(
            "Insights could not remove private reflection and section copies after a forget"
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(root: &Path, group: &str) -> std::path::PathBuf {
        use mash_protocol::insights::document_sections::{RecordRef, Saved};
        let corpus: serde_json::Value =
            serde_json::from_str(include_str!("sections/storage/codec-goldens.json")).unwrap();
        let mut saved: Saved =
            serde_json::from_str(corpus["cases"][0]["raw"].as_str().unwrap()).unwrap();
        saved.records.push(RecordRef {
            source_id: "s-desk".into(),
            record_id: "record".into(),
        });
        let directory = root
            .join(blake3::hash(group.as_bytes()).to_hex().as_str())
            .join("sections");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("synthetic.section.json");
        std::fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        path
    }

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
        let first_section = section(root.path(), "first");
        let second_section = section(root.path(), "second");
        let capacity = crate::insights::capacity();
        assert_eq!(
            run(root.path(), "first", capacity.clone(), Forgot::Chat("web")).await,
            Some(2)
        );
        assert!(!first.exists());
        assert!(second.exists());
        assert!(!first_section.exists());
        assert!(second_section.exists());
        assert_eq!(
            run(
                root.path(),
                "second",
                capacity.clone(),
                Forgot::Record("record")
            )
            .await,
            Some(2)
        );
        assert!(!second.exists());
        assert!(!second_section.exists());
        assert_eq!(capacity.available_permits(), crate::insights::CONCURRENT);
    }

    #[tokio::test]
    async fn successful_cleanup_waits_for_an_already_admitted_native_writer() {
        let root = tempfile::tempdir().unwrap();
        let capacity = crate::insights::capacity();
        let writer = capacity.clone().acquire_owned().await.unwrap();
        let cleanup_root = root.path().to_owned();
        let cleanup_capacity = capacity.clone();
        let mut cleanup = tokio::spawn(async move {
            run(
                &cleanup_root,
                "group",
                cleanup_capacity,
                Forgot::Chat("chat"),
            )
            .await
        });
        let early = tokio::time::timeout(Duration::from_secs(1), &mut cleanup).await;
        // This is the write of an operation admitted before canonical forget.
        // It must finish before cleanup can report a successful private scan.
        let file = facts(root.path(), "group");
        drop(writer);
        let (waited, result) = match early {
            Ok(result) => (false, result.unwrap()),
            Err(_) => (true, cleanup.await.unwrap()),
        };
        assert!(
            waited,
            "cleanup returned {result:?} before the admitted writer finished"
        );
        assert_eq!(result, Some(1));
        assert!(!file.exists());
        assert_eq!(capacity.available_permits(), crate::insights::CONCURRENT);
    }

    #[tokio::test]
    async fn successful_cleanup_waits_for_both_native_slots() {
        let root = tempfile::tempdir().unwrap();
        let capacity = crate::insights::capacity();
        let first = capacity.clone().acquire_owned().await.unwrap();
        let second = capacity.clone().acquire_owned().await.unwrap();
        let cleanup_root = root.path().to_owned();
        let cleanup_capacity = capacity.clone();
        let mut cleanup = tokio::spawn(async move {
            run(
                &cleanup_root,
                "group",
                cleanup_capacity,
                Forgot::Chat("chat"),
            )
            .await
        });
        let first_file = facts(root.path(), "group");
        drop(first);
        assert!(
            tokio::time::timeout(Duration::from_millis(100), &mut cleanup)
                .await
                .is_err()
        );
        let second_file = first_file.with_file_name("second.facts.json");
        std::fs::write(&second_file, b"second admitted private copy").unwrap();
        drop(second);
        assert_eq!(cleanup.await.unwrap(), Some(2));
        assert!(!first_file.exists());
        assert!(!second_file.exists());
        assert_eq!(capacity.available_permits(), crate::insights::CONCURRENT);
    }

    #[tokio::test]
    async fn reflection_forget_deadline_includes_waiting_for_admission() {
        let root = tempfile::tempdir().unwrap();
        let file = facts(root.path(), "group");
        let capacity = crate::insights::capacity();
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
        assert_eq!(capacity.available_permits(), crate::insights::CONCURRENT);
    }
}
