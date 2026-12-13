//! Asking the running watcher for a pass now.
//!
//! A process that needs history to catch up, such as a memory save citing
//! the agent's own session, may not index itself while `mash index --watch`
//! owns the upload queue: that would make a second writer. It writes an
//! empty request file beside the queue instead, which the watcher notices
//! through the watch it already holds on the configuration's directory.
//!
//! The watcher deletes the file just before each pass starts reading
//! histories, so a request written before the deletion is served by that
//! pass, and one written after it stays on disk for the next. Requests made
//! during a pass, or several at once, come to one more pass, which starts
//! `Intervals::asked` after the last one ended, or, when a request started
//! that one too, no sooner than its length: a flood of requests keeps the
//! watcher indexing at most half the time. The request names nothing and carries no data;
//! a lost one only costs the asker its wait, never a write.
use std::path::{Path, PathBuf};

/// The request file's name, beside the configuration and the upload queue.
pub(crate) const NAME: &str = "ingestion.pass-request";

/// Where a request for a pass is written for `configuration`.
pub(crate) fn path(configuration: &Path) -> PathBuf {
    configuration.with_file_name(NAME)
}

/// Ask the watcher for `configuration` for a pass now. Writes nothing and
/// answers false when no watcher leads there, so a request is never left
/// for a process that does not read it.
pub(crate) fn ask(configuration: &Path) -> std::io::Result<bool> {
    match super::active(&configuration.with_file_name("ingestion")) {
        Ok(true) => {}
        Ok(false) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    std::fs::write(path(configuration), b"")?;
    Ok(true)
}

/// Whether a request is waiting.
pub(super) fn pending(request: &Path) -> bool {
    request.is_file()
}

/// Take the waiting request, if any, before a pass starts reading. A file
/// that cannot be removed (on Windows, while the asker still has it open)
/// stays and asks again after this pass.
pub(super) fn take(request: &Path) {
    match std::fs::remove_file(request) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => tracing::debug!(%error, "the pass request stays for the next pass"),
    }
}

/// Whether a filesystem event concerns the request file. Matched by name in
/// the configuration's directory, which the watcher watches without
/// recursion, because some platforms report that directory's real path.
pub(super) fn named(event: &notify::Event) -> bool {
    !matches!(event.kind, notify::EventKind::Access(_))
        && event
            .paths
            .iter()
            .any(|path| path.file_name().is_some_and(|name| name == NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_written_only_while_a_watcher_leads() {
        let directory = tempfile::tempdir().unwrap();
        let configuration = directory.path().join("config.toml");
        assert!(!ask(&configuration).unwrap(), "no queue yet");
        std::fs::create_dir(directory.path().join("ingestion")).unwrap();
        assert!(!ask(&configuration).unwrap(), "no watcher leads");
        assert!(!pending(&path(&configuration)));
        let leader = super::super::try_lead(&directory.path().join("ingestion.watch-lock"))
            .unwrap()
            .unwrap();
        assert!(ask(&configuration).unwrap());
        assert!(ask(&configuration).unwrap(), "asking twice is one request");
        assert!(pending(&path(&configuration)));
        take(&path(&configuration));
        assert!(!pending(&path(&configuration)));
        take(&path(&configuration));
        drop(leader);
    }

    #[test]
    fn only_events_on_the_request_file_ask_for_a_pass() {
        use notify::{Event, EventKind, event};
        let request = PathBuf::from("/home/me/.mash").join(NAME);
        let on = |kind, path: &Path| Event::new(kind).add_path(path.to_path_buf());
        assert!(named(&on(
            EventKind::Create(event::CreateKind::File),
            &request
        )));
        assert!(named(&on(
            EventKind::Modify(event::ModifyKind::Any),
            Path::new("/private/home/me/.mash/ingestion.pass-request")
        )));
        assert!(!named(&on(
            EventKind::Access(event::AccessKind::Any),
            &request
        )));
        assert!(!named(&on(
            EventKind::Modify(event::ModifyKind::Any),
            Path::new("/home/me/.mash/config.toml")
        )));
    }
}
