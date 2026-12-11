//! After a chat or a memory record is forgotten, the Insights runtime that
//! keeps a group's reflections deletes every copy that may hold it: each
//! writeup whose period held the chat or was written with the record, and
//! every kept copy of a period's facts. The server asks its own runtime after
//! the forget commits; a machine with a local runtime asks that one too,
//! because its copies are kept beside its configuration.
use super::{runtime, types::ProcessRequest};
use crate::{AppError, config::ResolvedConfig};

/// Long enough for a runtime to start a worker and remove a thousand files.
pub const TIMEOUT_MS: u32 = 15_000;

#[derive(serde::Deserialize)]
struct Forgotten {
    removed: u64,
}

/// What was forgotten, by its ID alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forgot<'a> {
    Chat(&'a str),
    Record(&'a str),
}

fn request(forgot: Forgot<'_>) -> ProcessRequest {
    let (chat_ids, record_ids) = match forgot {
        Forgot::Chat(id) => (vec![id.to_owned()], Vec::new()),
        Forgot::Record(id) => (Vec::new(), vec![id.to_owned()]),
    };
    ProcessRequest::ReflectionForget {
        chat_ids,
        record_ids,
    }
}

/// The encoded request, for a runtime reached without this crate's bridge.
pub fn encoded(forgot: Forgot<'_>) -> Result<Vec<u8>, AppError> {
    serde_json::to_vec(&request(forgot))
        .map_err(|_| AppError::internal("the reflection forget request could not be encoded"))
}

/// How many copies the runtime's encoded answer says it removed.
pub fn removed(answer: &[u8]) -> Result<u64, AppError> {
    runtime::decode::<Forgotten>(answer).map(|forgotten| forgotten.removed)
}

/// Remove the local runtime's copies; none to remove without one. The
/// server's runtime is the server's to ask, so this never reaches it.
pub async fn local(configuration: &ResolvedConfig, forgot: Forgot<'_>) -> Result<u64, AppError> {
    if configuration.analytics.executable.is_none() {
        return Ok(0);
    }
    runtime::invoke::<Forgotten>(configuration, request(forgot), TIMEOUT_MS)
        .await
        .map(|forgotten| forgotten.removed)
}

#[cfg(test)]
mod tests {
    use super::Forgot;

    #[test]
    fn insights_forget_request_names_the_chat_and_reads_the_count() {
        let encoded = super::encoded(Forgot::Chat("chat-1")).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&encoded).unwrap(),
            serde_json::json!({"operation": "reflection_forget", "chat_ids": ["chat-1"]})
        );
        let encoded = super::encoded(Forgot::Record("record-1")).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&encoded).unwrap(),
            serde_json::json!({"operation": "reflection_forget", "record_ids": ["record-1"]})
        );
        let answer = br#"{"ok":true,"result":{"kind":"reflection_forget_result","removed":2}}"#;
        assert_eq!(super::removed(answer).unwrap(), 2);
        let refused = br#"{"ok":false,"error":{"code":"invalid_request","message":"no"}}"#;
        assert!(super::removed(refused).is_err());
    }

    #[tokio::test]
    async fn insights_forget_without_a_local_runtime_has_nothing_to_remove() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("node.toml");
        std::fs::write(&path, "version=1\nproviders={}\n").unwrap();
        let configuration = crate::config::load(Some(&path)).unwrap();
        assert_eq!(
            super::local(&configuration, Forgot::Chat("chat-1"))
                .await
                .unwrap(),
            0
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn insights_forget_asks_the_local_runtime_with_its_reports() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("engine");
        let seen = directory.path().join("seen");
        std::fs::write(
            &executable,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" >'{}.args'\ncat >'{}'\nprintf '%s' '{{\"ok\":true,\"result\":{{\"kind\":\"reflection_forget_result\",\"removed\":3}}}}'\n",
                seen.display(),
                seen.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let configuration = super::super::tests::local_runtime(directory.path(), &executable);
        assert_eq!(
            super::local(&configuration, Forgot::Chat("chat-1"))
                .await
                .unwrap(),
            3
        );
        assert_eq!(
            std::fs::read(&seen).unwrap(),
            super::encoded(Forgot::Chat("chat-1")).unwrap()
        );
        let arguments = std::fs::read_to_string(format!("{}.args", seen.display())).unwrap();
        let reports = super::super::reports::directory(&configuration);
        assert_eq!(arguments, format!("--reports-dir\n{}\n", reports.display()));
    }
}
