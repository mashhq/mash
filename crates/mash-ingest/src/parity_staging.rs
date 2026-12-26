//! Tier A staging for the Python-connector parity harness.
//!
//! Materialises the DB-shaped Tier A stores into `$PARITY_STAGE_DIR` using
//! the same `test_support` builders the crate's own tests use, so the Rust
//! readers and the Python connectors parse byte-identical stores. File-shaped
//! fixtures (Claude / Codex rollout JSONL, Copilot `events.jsonl` copies) are
//! staged by the harness itself (`connector-sdk/parity/stage.py`); this test
//! covers everything that needs a builder: Copilot CLI, Copilot Chat, Cursor
//! Agent + IDE (the GROK family's Cursor-era layouts), OpenCode, the Codex
//! paginated store, and Antigravity — including the two mandatory defect
//! fixtures (TG-006 source=17, TG-007 empty-session routing). The GROK Build
//! `session.sqlite` layout (TG-008) is staged here too; its Rust baseline is
//! the TG-008-fixed reader, which the harness locates at staging time (see
//! `connector-sdk/parity/stage.py`) until that fix lands in this tree.
//!
//! The test is a no-op unless `PARITY_STAGE_DIR` is set, so a plain
//! `cargo test` never writes outside its tempdirs. Run it with:
//!
//! ```sh
//! PARITY_STAGE_DIR=/path/to/stage cargo test -p mash-ingest \
//!     parity_staging::stage_tier_a -- --nocapture
//! ```

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::antigravity::fixture as antigravity_fixture;
use crate::test_support::{codex_store, copilot, copilot_chat, cursor, cursor_ide, opencode};

fn entry(connector: &str, name: &str, root: &str, rust_provider: &str) -> Value {
    json!({
        "connector": connector,
        "name": name,
        "root": root,
        "rust_provider": rust_provider,
        "staged_by": "rust-test",
    })
}

/// Fold any WAL back into the main file and leave the store in DELETE
/// journal mode, so the staged bytes are self-contained and identical for
/// both readers (no live `-wal`/`-shm` sidecars in the stage directory).
fn settle_sqlite(path: &Path) {
    let connection = Connection::open(path).unwrap();
    connection
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;")
        .unwrap();
}

fn settle_tree(root: &Path) {
    for entry in walkdir_files(root) {
        let name = entry.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with(".db") || name.ends_with(".sqlite") || name.ends_with(".vscdb") {
            settle_sqlite(&entry);
        }
    }
}

fn walkdir_files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        for item in std::fs::read_dir(&directory).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

fn stage_copilot_cli(stage: &Path, entries: &mut Vec<Value>) {
    let root = stage.join("copilot-cli/session-state/copilot-session");
    std::fs::create_dir_all(&root).unwrap();
    copilot::write(&root.join("events.jsonl"), &copilot::fixture());
    entries.push(entry(
        "copilot-cli",
        "fixture",
        "copilot-cli/session-state",
        "copilot",
    ));

    // Unreadable-guard case: a non-JSON line after valid records. The Rust
    // reader stops interpretation at that line and reports the source with
    // diagnostics and no chat.
    let root = stage.join("copilot-cli-malformed/session-state/garbled-session");
    std::fs::create_dir_all(&root).unwrap();
    let records = copilot::fixture();
    let mut text = String::new();
    for record in &records[..3] {
        text.push_str(&record.to_string());
        text.push('\n');
    }
    text.push_str("this is not json {\n");
    for record in &records[3..5] {
        text.push_str(&record.to_string());
        text.push('\n');
    }
    std::fs::write(root.join("events.jsonl"), text).unwrap();
    entries.push(entry(
        "copilot-cli",
        "malformed",
        "copilot-cli-malformed/session-state",
        "copilot",
    ));
}

fn stage_opencode(stage: &Path, entries: &mut Vec<Value>) {
    let root = stage.join("opencode");
    std::fs::create_dir_all(&root).unwrap();
    let connection = opencode::fixture(&root.join("opencode.db"));
    drop(connection);
    entries.push(entry("opencode", "fixture", "opencode", "opencode"));

    // TG-007 defect fixture: a current-layout-only database (no legacy
    // `message`/`part` tables) holding one empty session and one normal
    // session. The audited Rust reader routes the empty session to the
    // legacy path and fails the whole source; the fixed routing (layout is
    // a database property) reads both.
    let root = stage.join("opencode-defect");
    std::fs::create_dir_all(&root).unwrap();
    let connection = Connection::open(root.join("opencode.db")).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE project(id TEXT PRIMARY KEY,worktree TEXT,vcs TEXT);
             CREATE TABLE session(id TEXT PRIMARY KEY,project_id TEXT,title TEXT,directory TEXT,time_created INTEGER,time_updated INTEGER);
             CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT,type TEXT,seq INTEGER,time_created INTEGER,data TEXT);
             INSERT INTO project VALUES('project','/work/repository','git');
             INSERT INTO session VALUES('empty','project','Empty session','/work/cbioportal',1790726400000,1790726401000);
             INSERT INTO session VALUES('normal','project','Normal session','/work/cbioportal',1790726400000,1790726401000);
             INSERT INTO session_message VALUES('u1','normal','user',1,1790726400000,'{\"text\":\"Fix the cBioPortal importer\"}');
             INSERT INTO session_message VALUES('a1','normal','assistant',2,1790726401000,'{\"content\":[{\"type\":\"text\",\"text\":\"Repair mutation parsing\"}]}');",
        )
        .unwrap();
    drop(connection);
    entries.push(entry(
        "opencode",
        "defect-tg007",
        "opencode-defect",
        "opencode",
    ));
}

fn stage_antigravity(stage: &Path, entries: &mut Vec<Value>) {
    let root = stage.join("antigravity");
    std::fs::create_dir_all(&root).unwrap();
    antigravity_fixture::write(&root);
    entries.push(entry(
        "antigravity",
        "fixture",
        "antigravity",
        "antigravity",
    ));

    let root = stage.join("antigravity-fork");
    std::fs::create_dir_all(&root).unwrap();
    antigravity_fixture::write_case(&root, &antigravity_fixture::fixture().fork);
    entries.push(entry(
        "antigravity",
        "fork",
        "antigravity-fork",
        "antigravity",
    ));

    // TG-006 defect fixture: the same recorded conversation with the
    // trajectory source rewritten to the Antigravity CLI's own value (17),
    // which the audited Rust TrajectorySource does not know, so the CLI
    // trajectory ingests as context-only there. The Python connector (and
    // the staged Rust fix) treat 17 as dialogue-bearing.
    let root = stage.join("antigravity-cli17");
    std::fs::create_dir_all(&root).unwrap();
    let path = antigravity_fixture::write(&root);
    let connection = Connection::open(&path).unwrap();
    connection
        .execute("UPDATE trajectory_meta SET source=17", [])
        .unwrap();
    drop(connection);
    entries.push(entry(
        "antigravity",
        "defect-tg006",
        "antigravity-cli17",
        "antigravity",
    ));
}

fn stage_copilot_chat_layout(stage: &Path, name: &str, transcript: (&str, String)) {
    let root = stage.join(name).join("workspaceStorage/workspace-hash");
    std::fs::create_dir_all(&root).unwrap();
    let db = root.join("state.vscdb");
    let upstream = Connection::open(&db).unwrap();
    upstream
        .execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE ItemTable(key TEXT PRIMARY KEY, value TEXT);",
        )
        .unwrap();
    upstream
        .execute(
            "INSERT OR REPLACE INTO ItemTable VALUES ('chat.ChatSessionStore.index',?1)",
            [json!({"version":1,"entries":{"chat-session":{"sessionId":"chat-session","title":"cBioPortal chat","lastMessageDate":1000}}}).to_string()],
        )
        .unwrap();
    drop(upstream);
    let chats = crate::copilot::chat::discovery::directory(&db).unwrap();
    std::fs::create_dir_all(&chats).unwrap();
    std::fs::write(
        root.join("workspace.json"),
        r#"{"folder":"file:///work/cbioportal"}"#,
    )
    .unwrap();
    std::fs::write(
        chats.join(format!("chat-session.{}", transcript.0)),
        transcript.1,
    )
    .unwrap();
}

fn stage_copilot_chat(stage: &Path, entries: &mut Vec<Value>) {
    stage_copilot_chat_layout(
        stage,
        "copilot-chat-json",
        ("json", copilot_chat::session().to_string()),
    );
    entries.push(entry(
        "copilot-chat",
        "json",
        "copilot-chat-json/workspaceStorage",
        "copilot",
    ));

    // The append-only mutation-log form: a kind-0 snapshot with no requests,
    // then one streamed exchange (kind 2 request insert, kind 2 response
    // patches, kind 1 bookkeeping), as VS Code appends it.
    let mut snapshot = copilot_chat::empty_session();
    snapshot["creationDate"] = json!(50);
    let mut lines = vec![json!({"kind":0,"v":snapshot}).to_string()];
    for value in copilot_chat::exchange(
        0,
        "request-1",
        "Fix the cBioPortal importer",
        "Validate mutation metadata before importing.",
        100,
    ) {
        lines.push(value.to_string());
    }
    stage_copilot_chat_layout(
        stage,
        "copilot-chat-jsonl",
        ("jsonl", lines.join("\n") + "\n"),
    );
    entries.push(entry(
        "copilot-chat",
        "jsonl",
        "copilot-chat-jsonl/workspaceStorage",
        "copilot",
    ));
}

fn stage_grok(stage: &Path, entries: &mut Vec<Value>) {
    let root = stage.join("grok-agent");
    let connection = cursor::fixture(&cursor::path(&root));
    drop(connection);
    entries.push(entry("grok", "cursor-agent", "grok-agent", "cursor"));

    let root = stage.join("grok-ide");
    let connection = cursor_ide::fixture(&cursor_ide::path(&root));
    drop(connection);
    entries.push(entry("grok", "cursor-ide", "grok-ide", "cursor"));
}

/// The TG-008 Grok Build store, laid out as the agent host writes one:
/// `agent-host/sessions/<session>/session.sqlite` with a `meta.json`
/// sidecar, an ItemTable/cursorDiskKV chassis keyed by
/// `agentHost:sessionManifest` and `agentKv:blob:<sha256>` — the same
/// synthetic session the TG-008 fix's own tests build.
fn stage_grok_build(stage: &Path, entries: &mut Vec<Value>) {
    use prost::Message as _;
    use sha2::{Digest as _, Sha256};

    const SESSION: &str = "0193c1de-7a55-7c3e-9a4f-2f6d1b0c8e11";
    const MESSAGES: [&str; 6] = [
        r#"{"role":"system","content":"You are Grok Build."}"#,
        r#"{"role":"user","content":"<user_info>\nOS Version: linux\nCurrent working directory: /work/fallback\n</user_info>\nWhy does the importer drop rows?"}"#,
        r#"{"role":"assistant","id":"1","content":[{"type":"reasoning","text":"check the symbol filter"},{"type":"text","text":"Reading the importer."},{"type":"tool-call","toolCallId":"call-1","toolName":"read_file","args":{"path":"importer.rs"}}]}"#,
        r#"{"role":"tool","id":"2","content":[{"type":"tool-result","toolCallId":"call-1","toolName":"read_file","result":"fn import() {}"}]}"#,
        r#"{"role":"assistant","id":"3","content":"Rows without a gene symbol are skipped."}"#,
        r#"{"role":"user","content":"Earlier conversation summary.","providerOptions":{"cursor":{"isSummary":true}}}"#,
    ];

    fn put(connection: &Connection, bytes: &[u8]) -> Vec<u8> {
        let id = Sha256::digest(bytes).to_vec();
        connection
            .execute(
                "INSERT OR REPLACE INTO cursorDiskKV VALUES(?1,?2)",
                rusqlite::params![format!("agentKv:blob:{}", hex::encode(&id)), bytes],
            )
            .unwrap();
        id
    }

    let root = stage.join("grok-build");
    let directory = root.join("agent-host/sessions").join(SESSION);
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("session.sqlite");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "PRAGMA journal_mode=WAL; \
             CREATE TABLE ItemTable(key TEXT UNIQUE ON CONFLICT REPLACE,value BLOB); \
             CREATE TABLE cursorDiskKV(key TEXT UNIQUE ON CONFLICT REPLACE,value BLOB);",
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO ItemTable VALUES('agentHost:turnModel',?1)",
            [r#"{"modelId":"grok-4.7"}"#],
        )
        .unwrap();
    let proto_root = crate::cursor::proto::Root {
        messages: MESSAGES
            .iter()
            .map(|message| put(&connection, message.as_bytes()))
            .collect(),
        turns: vec![Sha256::digest(b"not a stored blob").to_vec()],
        workspaces: vec!["file:///work/importer".into()],
        ..Default::default()
    };
    let mut root_bytes = proto_root.encode_to_vec();
    // Field 5 as a varint and field 22 as a two-byte record, as real
    // roots carry fields this reader does not interpret.
    root_bytes.extend([0x28, 0x01, 0xb2, 0x01, 0x02, 0x08, 0x01]);
    let root_id = put(&connection, &root_bytes);
    connection
        .execute(
            "INSERT OR REPLACE INTO ItemTable VALUES('agentHost:sessionManifest',?1)",
            [serde_json::to_vec(&json!({
                "sessionId": SESSION,
                "createdAtMs": 1_790_762_400_000_i64,
                "latestRootBlobIdHex": hex::encode(root_id),
            }))
            .unwrap()],
        )
        .unwrap();
    drop(connection);
    std::fs::write(
        directory.join("meta.json"),
        serde_json::to_vec(&json!({
            "sessionId": SESSION,
            "title": "Importer row loss",
            "updatedAtMs": 1_790_762_460_000_i64,
            "workspacePaths": ["/work/sidecar"],
        }))
        .unwrap(),
    )
    .unwrap();
    entries.push(entry("grok-build", "fixture", "grok-build", "grok"));
}

fn stage_codex_store(stage: &Path, entries: &mut Vec<Value>) {
    let root = stage.join("codex-store");
    std::fs::create_dir_all(&root).unwrap();
    let (path, history, state) = codex_store::fixture(&root);
    drop(history);
    drop(state);
    let _ = path;
    entries.push(entry("codex-store", "fixture", "codex-store", "codex"));
}

#[test]
fn stage_tier_a() {
    let Some(stage) = std::env::var_os("PARITY_STAGE_DIR") else {
        return;
    };
    let stage = PathBuf::from(stage);
    std::fs::create_dir_all(&stage).unwrap();
    let mut entries = Vec::new();
    stage_copilot_cli(&stage, &mut entries);
    stage_opencode(&stage, &mut entries);
    stage_antigravity(&stage, &mut entries);
    stage_copilot_chat(&stage, &mut entries);
    stage_grok(&stage, &mut entries);
    stage_grok_build(&stage, &mut entries);
    stage_codex_store(&stage, &mut entries);
    settle_tree(&stage);
    std::fs::write(
        stage.join("rust-manifest.json"),
        serde_json::to_string_pretty(&entries).unwrap(),
    )
    .unwrap();
}
