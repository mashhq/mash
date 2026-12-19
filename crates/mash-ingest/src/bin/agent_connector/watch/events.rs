use notify::{
    Event, EventKind,
    event::{CreateKind, ModifyKind, RemoveKind},
};
use std::path::{Path, PathBuf};

/// Files that can change the next scan of a configured history root.
pub(super) fn history_changed(roots: &[PathBuf], event: &Event) -> bool {
    changed(roots, event, history_entry)
}

/// Inbox exporters may publish JSON snapshots as well as append logs.
pub(super) fn inbox_changed(roots: &[PathBuf], event: &Event) -> bool {
    changed(roots, event, |path, kind| {
        path.extension().is_some_and(|ext| ext == "json") || history_entry(path, kind)
    })
}

fn changed(
    roots: &[PathBuf],
    event: &Event,
    is_history: impl Fn(&Path, EventKind) -> bool,
) -> bool {
    !matches!(event.kind, EventKind::Access(_))
        && (event.need_rescan()
            || event.paths.iter().any(|path| {
                roots.iter().any(|root| {
                    root.starts_with(path)
                        || is_wal(root, path)
                        || (path.starts_with(root) && is_history(path, event.kind))
                })
            }))
}

fn is_wal(root: &Path, path: &Path) -> bool {
    matches!(
        root.extension().and_then(std::ffi::OsStr::to_str),
        Some("db" | "vscdb" | "sqlite")
    ) && root.parent() == path.parent()
        && path.file_name().is_some_and(|name| {
            let mut wal = root.file_name().unwrap_or_default().to_os_string();
            wal.push("-wal");
            name == wal
        })
}

fn history_entry(path: &Path, kind: EventKind) -> bool {
    matches!(
        path.extension().and_then(std::ffi::OsStr::to_str),
        Some("jsonl" | "db" | "sqlite")
    ) || path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|name| {
            name.ends_with(".db-wal")
                || name.ends_with(".sqlite-wal")
                || matches!(name, "state.vscdb" | "state.vscdb-wal")
        })
        || matches!(
            kind,
            EventKind::Create(CreateKind::Folder)
                | EventKind::Remove(RemoveKind::Folder)
                | EventKind::Modify(ModifyKind::Name(_))
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, DataChange};

    #[test]
    fn native_history_and_wal_events_trigger_connector_refresh() {
        let root = PathBuf::from("/histories");
        let change = |name: &str| {
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)))
                .add_path(root.join(name))
        };
        for name in [
            "state.db-wal",
            "store.db",
            "store.db-wal",
            "state.vscdb",
            "state.vscdb-wal",
            "conversations/session.db",
            "conversations/session.db-wal",
            "opencode.db-wal",
            "thread_history_1.sqlite",
            "thread_history_1.sqlite-wal",
            "state_5.sqlite",
            "state_5.sqlite-wal",
        ] {
            assert!(history_changed(std::slice::from_ref(&root), &change(name)));
        }
        for name in [
            "state.db",
            "state.vscdb",
            "thread_history_1.sqlite",
            "state_5.sqlite",
        ] {
            assert!(history_changed(
                &[root.join(name)],
                &change(&format!("{name}-wal"))
            ));
        }
        assert!(!history_changed(
            &[root.join("custom.db")],
            &change("other.db-wal")
        ));
        assert!(!history_changed(
            std::slice::from_ref(&root),
            &change("README.md")
        ));
        assert!(!history_changed(
            std::slice::from_ref(&root),
            &Event::new(EventKind::Access(AccessKind::Read)).add_path(root.join("state.db-wal"))
        ));
        let snapshot = change("exporter/chat.json");
        assert!(!history_changed(std::slice::from_ref(&root), &snapshot));
        assert!(inbox_changed(&[root], &snapshot));
    }
}
