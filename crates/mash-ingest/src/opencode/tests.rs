use super::*;
use crate::{source_stamp_for, test_support::opencode::*};

mod enrichment;
mod memory;
mod parts;
mod stored;

#[test]
fn current_sessions_are_discovered_from_session_v2() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let connection = Connection::open(&path).unwrap();
    // Modern layout only: no legacy `session` rows at all.
    connection.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE project(id TEXT PRIMARY KEY,worktree TEXT,vcs TEXT);
         CREATE TABLE session(id TEXT PRIMARY KEY,project_id TEXT,title TEXT,directory TEXT,time_created INTEGER,time_updated INTEGER);
         CREATE TABLE session_v2(id TEXT PRIMARY KEY,project_id TEXT,title TEXT,directory TEXT,time_created INTEGER,time_updated INTEGER);
         CREATE TABLE message(id TEXT PRIMARY KEY,session_id TEXT,time_created INTEGER,data TEXT);
         CREATE TABLE part(id TEXT PRIMARY KEY,message_id TEXT,session_id TEXT,data TEXT);
         CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT,type TEXT,seq INTEGER,time_created INTEGER,data TEXT);
         INSERT INTO project VALUES('project','/work/current','git');
         INSERT INTO session_v2 VALUES('gamma','project','Current session','/work/current',1790726400000,1790726500000);
         INSERT INTO session_message VALUES('u','gamma','user',1,1790726400000,'{\"text\":\"modern marker\"}');
         INSERT INTO session_message VALUES('a','gamma','assistant',2,1790726401000,'{\"content\":[{\"type\":\"text\",\"text\":\"current answer\"}]}');
         INSERT INTO session_message VALUES('c','gamma','compaction',3,1790726402000,'{\"status\":\"completed\",\"summary\":\"compaction summary\",\"model\":{\"id\":\"m\",\"providerID\":\"p\"}}');
         INSERT INTO session_message VALUES('u2','gamma','user',4,1790726403000,'{\"text\":\"inline screenshot\",\"files\":[{\"type\":\"inline\",\"mime\":\"image/png\",\"data\":\"AAAA\",\"name\":\"image.png\"}]}');",
    )
    .unwrap();
    drop(connection);

    let sources = discover(&path).unwrap();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].identity.session.as_deref(), Some("gamma"));
    let parsed = parse(&sources[0].identity).unwrap().chat.unwrap();
    assert_eq!(parsed.title.as_deref(), Some("Current session"));
    assert_eq!(parsed.project.as_deref(), Some("/work/current"));
    assert_eq!(parsed.repository.as_deref(), Some("/work/current"));
    assert_eq!(parsed.messages.len(), 4);
    assert!(
        parsed
            .messages
            .inline()
            .iter()
            .any(|message| message.content.contains("inline screenshot"))
    );
    assert!(
        parsed
            .messages
            .inline()
            .iter()
            .any(|message| message.content.contains("compaction summary"))
    );
}

#[test]
fn empty_sessions_in_a_current_only_database_parse_as_empty_chats() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let connection = Connection::open(&path).unwrap();
    // Current layout only: no legacy `message` / `part` tables exist at all,
    // and one session holds no messages.
    connection.execute_batch(
        "CREATE TABLE project(id TEXT PRIMARY KEY,worktree TEXT,vcs TEXT);
         CREATE TABLE session_v2(id TEXT PRIMARY KEY,project_id TEXT,title TEXT,directory TEXT,time_created INTEGER,time_updated INTEGER);
         CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT,type TEXT,seq INTEGER,time_created INTEGER,data TEXT);
         INSERT INTO project VALUES('project','/work/current','git');
         INSERT INTO session_v2 VALUES('empty','project','Empty session','/work/current',1790726400000,1790726400000);
         INSERT INTO session_v2 VALUES('full','project','Full session','/work/current',1790726400000,1790726500000);
         INSERT INTO session_message VALUES('u','full','user',1,1790726400000,'{\"text\":\"modern marker\"}');
         INSERT INTO session_message VALUES('a','full','assistant',2,1790726401000,'{\"content\":[{\"type\":\"text\",\"text\":\"current answer\"}]}');",
    )
    .unwrap();
    drop(connection);

    let sources = discover(&path).unwrap();
    assert_eq!(sources.len(), 2);
    let empty = sources
        .iter()
        .find(|s| s.identity.session.as_deref() == Some("empty"))
        .unwrap();
    assert_eq!(empty.estimated_bytes, Some(0));
    let chat = parse(&empty.identity).unwrap().chat.unwrap();
    assert_eq!(chat.title.as_deref(), Some("Empty session"));
    assert_eq!(chat.messages.len(), 0);
    let full = sources
        .iter()
        .find(|s| s.identity.session.as_deref() == Some("full"))
        .unwrap();
    let chat = parse(&full.identity).unwrap().chat.unwrap();
    assert_eq!(chat.messages.len(), 2);
}

#[test]
fn native_layouts_preserve_prose_metadata_and_context_without_duplicate_mirrors() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    upstream.execute_batch("INSERT INTO message VALUES('mirror','alpha',1790726400000,'{\"role\":\"user\"}');
        INSERT INTO part VALUES('mirrorpart','mirror','alpha','{\"type\":\"text\",\"text\":\"duplicate mirror\"}');
        INSERT INTO part VALUES('part2','legacy','beta','{\"type\":\"text\",\"text\":\"syntheticmarker\",\"synthetic\":true}');
        INSERT INTO part VALUES('part3','legacy','beta','{\"type\":\"text\",\"text\":\"ignoredmarker\",\"ignored\":true}');
        INSERT INTO session_message VALUES('shell','alpha','shell',3,1790726401000,'{\"command\":\"echo test\",\"output\":\"shellmarker\"}');
        INSERT INTO session_message VALUES('synthetic','alpha','synthetic',4,1790726401000,'{\"text\":\"injectionmarker\"}');").unwrap();
    let sources = discover(&path).unwrap();
    assert_eq!(sources.len(), 2);
    assert!(sources.iter().all(|s| s.estimated_bytes.unwrap() > 0));
    let before = source_stamp_for(&sources[0].identity).unwrap();
    let parsed = parse(&sources[0].identity).unwrap().chat.unwrap();
    // Prompt, reply, thinking, tool call, tool result, shell, synthetic.
    assert_eq!(parsed.messages.len(), 7);
    assert_eq!(parsed.project.as_deref(), Some("/work/cbioportal"));
    assert_eq!(parsed.repository.as_deref(), Some("/work/repository"));
    assert_eq!(
        parsed.messages.inline()[1].content,
        "Repair mutation parsing"
    );
    assert_eq!(
        parsed.messages.inline()[1].dialogue_text.as_deref(),
        Some("Repair mutation parsing")
    );
    assert_eq!(
        parsed.messages.inline()[2].content,
        "[Thinking] reasoningmarker"
    );
    assert_eq!(parsed.messages.inline()[4].content, "toolmarker");
    assert!(
        parsed.messages.inline()[2..]
            .iter()
            .all(|message| message.dialogue_text.as_deref() == Some(""))
    );
    let legacy = parse(&sources[1].identity).unwrap().chat.unwrap();
    assert!(
        legacy.messages.inline()[1]
            .content
            .contains("syntheticmarker")
    );
    assert_eq!(
        legacy.messages.inline()[0].dialogue_text.as_deref(),
        Some("independent native history")
    );
    assert_eq!(source_stamp_for(&sources[0].identity).unwrap(), before);
    assert!(
        sqlite_source::open(&path)
            .unwrap()
            .execute("DELETE FROM session", [])
            .is_err()
    );
}

#[test]
fn old_native_databases_and_oversized_parts_are_handled_explicitly() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    upstream
        .execute_batch("DROP TABLE session_message; DELETE FROM session WHERE id='alpha';")
        .unwrap();
    let sources = discover(&path).unwrap();
    assert_eq!(
        parse(&sources[0].identity)
            .unwrap()
            .chat
            .unwrap()
            .messages
            .len(),
        1
    );
    upstream
        .execute(
            "UPDATE part SET data=?1 WHERE id='part1'",
            ["x".repeat(8 * 1024 * 1024 + 1)],
        )
        .unwrap();
    let error = parse(&sources[0].identity).err().unwrap();
    assert!(error.error.message.contains("8 MiB"));
}

#[test]
fn attachments_do_not_promote_operational_text() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    upstream
        .execute("UPDATE session SET time_updated=?1 WHERE id='alpha'", [now])
        .unwrap();
    upstream
        .execute("UPDATE session SET time_updated=1000 WHERE id='beta'", [])
        .unwrap();
    upstream.execute("UPDATE session_message SET data=?1 WHERE id='user'",[r#"{"text":"Fix the cBioPortal importer","files":[{"uri":"file:///private.txt","name":"attachmentmarker","description":"contextmarker"}]}"#]).unwrap();
    let sources = discover(&path).unwrap();
    let message = parse(&sources[0].identity)
        .unwrap()
        .chat
        .unwrap()
        .messages
        .inline_mut()
        .remove(0);
    assert!(message.content.contains("attachmentmarker"));
    assert_eq!(
        message.dialogue_text.as_deref(),
        Some("Fix the cBioPortal importer")
    );
}
