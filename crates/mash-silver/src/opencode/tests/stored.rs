//! `OpenCode` 2.4's layout: an untitled session, and an assistant message
//! whose parts are rows of `session_part`. The rows are as `OpenCode` 2.4.1
//! wrote them for a session that read one file, with the file's text cut.
use super::*;
use crate::role::Role;

#[test]
fn parts_kept_in_their_own_table_are_read_and_a_session_may_have_no_title() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(
        r#"PRAGMA journal_mode=WAL;
         CREATE TABLE project(id TEXT PRIMARY KEY,worktree TEXT,vcs TEXT);
         CREATE TABLE session_v2(id TEXT PRIMARY KEY,project_id TEXT,title TEXT,directory TEXT,time_created INTEGER,time_updated INTEGER);
         CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT,type TEXT,seq INTEGER,time_created INTEGER,data TEXT);
         CREATE TABLE session_part(message_id TEXT,session_id TEXT,ordinal INTEGER,type TEXT,call_id TEXT,time_created INTEGER,time_updated INTEGER,data TEXT,PRIMARY KEY(message_id,ordinal));
         INSERT INTO project VALUES('global','/',NULL);
         INSERT INTO session_v2 VALUES('ses_1','global',NULL,'/work/ferry',1795957382248,1795957383256);
         INSERT INTO session_message VALUES('msg_1','ses_1','user',4,1795957382971,'{"time":{"created":1795957382971},"text":"What did we decide about the weather clause?","files":[]}');
         INSERT INTO session_message VALUES('msg_2','ses_1','assistant',6,1795957382989,'{"time":{"created":1795957382989},"agent":"build","model":{"id":"m","providerID":"fake"},"content":[],"finish":"tool-calls"}');
         INSERT INTO session_message VALUES('msg_3','ses_1','assistant',14,1795957383235,'{"agent":"build","content":[],"finish":"stop"}');
         INSERT INTO session_message VALUES('msg_4','ses_1','idle',20,1795957383258,'{"time":{"created":1795957383258},"outcome":"succeeded"}');
         INSERT INTO session_part VALUES('msg_3','ses_1',1,'text',NULL,1795957383248,1795957383249,'{"type":"text","text":"We kept it for every route."}');
         INSERT INTO session_part VALUES('msg_3','ses_1',0,'reasoning',NULL,1795957383246,1795957383247,'{"type":"reasoning","text":"thinkingmarker"}');
         INSERT INTO session_part VALUES('msg_2','ses_1',0,'tool','call_1',1795957383050,1795957383215,'{"type":"tool","id":"call_1","name":"read","executed":false,"state":{"status":"completed","input":{"path":"/work/ferry/design.md"},"content":[{"type":"text","text":"Read file /work/ferry/design.md, lines 1-2\n1: # Design notes"},{"type":"text","text":"toolnote"}],"metadata":{"truncated":false}},"time":{"created":1795957383050}}');"#,
    )
    .unwrap();
    drop(connection);

    let sources = discover(&path).unwrap();
    assert_eq!(sources.len(), 1);
    let parsed = parse(&sources[0].identity).unwrap().chat.unwrap();
    assert_eq!(parsed.title, None);
    assert_eq!(parsed.project.as_deref(), Some("/work/ferry"));
    assert_eq!(parsed.repository, None);
    let messages = parsed.messages.inline();
    let said: Vec<_> = messages
        .iter()
        .filter(|message| matches!(message.role, Role::User | Role::Assistant))
        .map(|message| (message.role.clone(), message.content.as_str()))
        .collect();
    assert!(
        said.contains(&(Role::User, "What did we decide about the weather clause?")),
        "{said:?}"
    );
    // The answer is found, in the order of the parts and not of their rows.
    assert!(
        said.contains(&(Role::Assistant, "We kept it for every route.")),
        "{said:?}"
    );
    // The tool call is kept for viewing, with what it read.
    let tool = messages
        .iter()
        .find(|message| message.role == Role::Tool)
        .expect("the read is kept");
    assert!(tool.content.contains("design.md"), "{}", tool.content);
    assert!(tool.content.contains("toolnote"), "{}", tool.content);
}
