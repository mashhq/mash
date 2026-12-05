//! The Antigravity 2.31 app format: `user_version` 1, the agent manager's
//! trajectory source and workspace URIs, in WAL databases closed without a
//! `-wal` file. Synthetic rows mirror the structure of real app snapshots.
use crate::{
    Chat,
    antigravity::{discover, fixture::write, parse, proto},
};
use prost::Message;
use rusqlite::Connection;
use std::path::Path;

fn chat(path: &Path) -> Chat {
    parse(&discover(path).unwrap().remove(0).identity)
        .unwrap()
        .chat
        .unwrap()
}

const WORKSPACE: &str = "file:///work/synthetic-app";

/// Rewrites a native IDE snapshot as the app writes it.
fn to_app(path: &Path) {
    let connection = Connection::open(path).unwrap();
    let bytes: Vec<u8> = connection
        .query_row("SELECT data FROM trajectory_metadata_blob", [], |row| {
            row.get(0)
        })
        .unwrap();
    let mut metadata = proto::Metadata::decode(bytes.as_slice()).unwrap();
    metadata.workspaces.clear();
    metadata.workspace_uris = vec![WORKSPACE.into()];
    connection
        .execute(
            "UPDATE trajectory_metadata_blob SET data=?1",
            [metadata.encode_to_vec()],
        )
        .unwrap();
    connection
        .execute_batch(
            "UPDATE trajectory_meta SET source=21; PRAGMA user_version=1; PRAGMA journal_mode=WAL;",
        )
        .unwrap();
    drop(connection);
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    assert!(
        !Path::new(&wal).exists(),
        "a closed WAL database has no -wal"
    );
}

#[test]
fn app_snapshots_read_like_ide_snapshots_with_their_workspace() {
    let ide = tempfile::tempdir().unwrap();
    let app = tempfile::tempdir().unwrap();
    let expected = chat(&write(ide.path()));
    let path = write(app.path());
    to_app(&path);
    #[cfg(unix)]
    {
        // A read-only connection cannot create the WAL index here.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(app.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    }
    let parsed = chat(&path);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(app.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let shape = |chat: &Chat| {
        chat.messages
            .inline()
            .iter()
            .map(|m| {
                (
                    m.id.clone(),
                    m.ordinal,
                    m.role.clone(),
                    m.content.clone(),
                    m.dialogue_text.clone(),
                    m.created_at,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(parsed.messages.len(), 12);
    assert_eq!(shape(&parsed), shape(&expected));
    assert!(
        parsed
            .messages
            .inline()
            .iter()
            .filter(|m| !m.content.starts_with("[Thinking] "))
            .all(|m| !m.dialogue_text.as_deref().unwrap().is_empty()),
        "agent manager conversations are searchable dialogue"
    );
    assert_eq!(parsed.id, expected.id);
    assert_eq!(parsed.title, expected.title);
    assert!(parsed.title.is_some());
    assert_eq!(
        (parsed.created_at, parsed.updated_at),
        (expected.created_at, expected.updated_at)
    );
    assert!(parsed.created_at.is_some());
    assert_eq!(parsed.project, crate::platform::file_uri_path(WORKSPACE));
}
