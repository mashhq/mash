//! The Mash server's own account of why it would not start: a history
//! database it does not migrate (one from before Mash 0.5, or one a newer
//! Mash wrote). The server prints that error as its last line and exits with
//! the schema error's code, leaving the database untouched.
use super::state::Child;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The exit code of a schema refusal (`AppError::schema`).
const SCHEMA_EXIT: i32 = 7;
/// How much of the end of the log is read for the server's last words.
const TAIL_BYTES: u64 = 64 * 1024;

/// What the server said when `child` is the server, it exited with the schema
/// error's code, and the end of its log holds that error.
pub(super) fn schema(child: Child, code: Option<i32>, log: &Path) -> Option<String> {
    if child != Child::Server || code != Some(SCHEMA_EXIT) {
        return None;
    }
    let mut file = std::fs::File::open(log).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut tail = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut tail).ok()?;
    String::from_utf8_lossy(&tail)
        .lines()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .find_map(|line| {
            let error: crate::AppError = serde_json::from_str(line).ok()?;
            (error.error.kind == crate::ErrorKind::SchemaIncompatible)
                .then_some(error.error.message)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_servers_schema_refusal_is_read_from_its_log() {
        let directory = tempfile::tempdir().unwrap();
        let log = directory.path().join("server.log");
        let refusal = serde_json::to_string(&crate::AppError::schema(
            "The history database was created by Mash 0.4 or earlier (schema 22) and was left unchanged.",
        ))
        .unwrap();
        std::fs::write(
            &log,
            format!("mash service: started server\nan earlier line\n{refusal}\n\n"),
        )
        .unwrap();
        let said = schema(Child::Server, Some(SCHEMA_EXIT), &log).unwrap();
        assert!(said.starts_with("The history database was created by Mash 0.4"));
        // Another program, another exit, or no log: nothing to say.
        assert_eq!(schema(Child::Qdrant, Some(SCHEMA_EXIT), &log), None);
        assert_eq!(schema(Child::Server, Some(1), &log), None);
        assert_eq!(schema(Child::Server, None, &log), None);
        let missing = directory.path().join("missing.log");
        assert_eq!(schema(Child::Server, Some(SCHEMA_EXIT), &missing), None);
        // Another error as the last words is not a refusal.
        let other = serde_json::to_string(&crate::AppError::shared("busy")).unwrap();
        std::fs::write(&log, format!("{other}\n")).unwrap();
        assert_eq!(schema(Child::Server, Some(SCHEMA_EXIT), &log), None);
    }
}
