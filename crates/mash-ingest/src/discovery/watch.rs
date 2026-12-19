use notify::{
    Event, EventKind,
    event::{CreateKind, ModifyKind, RemoveKind},
};
use std::path::{Path, PathBuf};

/// Files that can change the next scan of a configured history root.
pub fn history_changed(roots: &[PathBuf], event: &Event) -> bool {
    changed(roots, event, history_entry)
}

/// Inbox exporters may publish JSON snapshots as well as append logs.
pub fn inbox_changed(roots: &[PathBuf], event: &Event) -> bool {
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
