use crate::{
    IndexOptions,
    enrichment::{Evidence, Origin, SourceField},
    provider::Provider,
    role::Role,
    tools::{Activity, Execution},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;

// Required columns from upstream core/session/sql.ts and core/project/sql.ts.
const SCHEMA: &str = "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
CREATE TABLE project(id TEXT PRIMARY KEY,worktree TEXT,vcs TEXT);
CREATE TABLE session(id TEXT PRIMARY KEY,project_id TEXT,title TEXT,directory TEXT,time_created INTEGER,time_updated INTEGER);
CREATE TABLE message(id TEXT PRIMARY KEY,session_id TEXT,time_created INTEGER,data TEXT);
CREATE TABLE part(id TEXT PRIMARY KEY,message_id TEXT,session_id TEXT,data TEXT);
CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT,type TEXT,seq INTEGER,time_created INTEGER,data TEXT);
INSERT INTO project VALUES('project','/work/repository','git');
INSERT INTO session VALUES('alpha','project','Mutation import','/work/cbioportal',1790726400000,1790726401000);
INSERT INTO session VALUES('beta','project','Earlier run','/work/cbioportal',1790726400000,1790726401000);
INSERT INTO session_message VALUES('user','alpha','user',1,1790726400000,'{\"text\":\"Fix the cBioPortal importer\"}');
INSERT INTO session_message VALUES('assistant','alpha','assistant',2,1790726401000,'{\"content\":[{\"type\":\"text\",\"text\":\"Repair mutation parsing\"},{\"type\":\"reasoning\",\"text\":\"reasoningmarker\"},{\"type\":\"tool\",\"name\":\"read\",\"state\":{\"output\":\"toolmarker\"}}]}');
INSERT INTO message VALUES('legacy','beta',1790726400000,'{\"role\":\"user\"}');
INSERT INTO part VALUES('part1','legacy','beta','{\"type\":\"text\",\"text\":\"independent native history\"}');";

pub fn fixture(path: &Path) -> Connection {
    let connection = Connection::open(path).unwrap();
    connection.execute_batch(SCHEMA).unwrap();
    connection
}
pub fn options(path: &Path) -> IndexOptions {
    IndexOptions {
        providers: [(Provider::Opencode, vec![path.into()])].into(),
        roots_are_authoritative: true,
        since_days: None,
        reach: crate::discovery::Reach::Everything,
    }
}

pub type Shape = (Role, String, Option<String>, Activity);

/// Role, content, searchable text and tool activity of each stored message.
pub fn shape(chat: &crate::Chat) -> Vec<Shape> {
    chat.messages
        .inline()
        .iter()
        .map(|m| {
            (
                m.role.clone(),
                m.content.clone(),
                m.dialogue_text.clone(),
                m.tools.clone(),
            )
        })
        .collect()
}

pub fn aside(role: Role, text: &str) -> Shape {
    (
        role,
        text.to_owned(),
        Some(String::new()),
        Activity::default(),
    )
}

pub fn reply(text: &str) -> Shape {
    (
        Role::Assistant,
        text.to_owned(),
        Some(text.to_owned()),
        Activity::default(),
    )
}

pub fn call(name: &str, id: &str, input: &Value, execution: Option<Execution>) -> Shape {
    let mut activity = Activity::call(Some(name), Some(id), Some(input));
    activity.tool_calls[0].execution = execution;
    (
        Role::Assistant,
        format!("Tool: {name}\n{input}"),
        Some(String::new()),
        activity,
    )
}

pub fn result(id: &str, text: &str, failed: bool) -> Shape {
    (
        Role::Tool,
        text.to_owned(),
        Some(String::new()),
        Activity::result(Some(id), Some(failed)),
    )
}

pub fn message_id(source: &crate::SourceIdentity, parts: &[&str]) -> String {
    let key = source.key();
    let mut identity = vec![Provider::Opencode.as_str(), key.as_str()];
    identity.extend(parts);
    crate::parsers::stable_id("message", &identity)
}

pub fn assert_ordered_and_distinct(chat: &crate::Chat) {
    let rows = chat.messages.inline();
    assert!(
        rows.iter()
            .enumerate()
            .all(|(index, row)| row.ordinal == i64::try_from(index).unwrap())
    );
    let ids: std::collections::BTreeSet<_> = rows.iter().map(|row| &row.id).collect();
    assert_eq!(ids.len(), rows.len());
}

/// An assistant message in the current layout, with every tool state.
pub fn current_step() -> Value {
    json!({"content":[
        {"type":"reasoning","text":"weighing the parser","time":{"created":1}},
        {"type":"text","text":"I will read the importer."},
        {"type":"tool","id":"call_read","name":"read","time":{"created":2},
            "state":{"status":"completed","input":{"filePath":"/work/importer.py"},"metadata":{"truncated":false},
                "content":[{"type":"text","text":"def parse(): ..."},
                    {"type":"file","uri":"file:///work/plot.png","mime":"image/png","name":"plot.png"}]}},
        {"type":"tool","id":"call_bash","name":"bash","time":{"created":3},
            "state":{"status":"error","input":{"command":"false"},
                "error":{"type":"tool","message":"exit status 1"}}},
        {"type":"tool","id":"call_slow","name":"grep","time":{"created":4},
            "state":{"status":"running","input":{"pattern":"mutation"},"metadata":{}}},
        {"type":"tool","id":"call_partial","name":"write","time":{"created":5},
            "state":{"status":"streaming","input":"{\"filePath\":"}},
        {"type":"reasoning","text":"  "},
        {"type":"futurePart","text":"futurepartmarker"},
        {"type":"text","text":"The parser now validates input."}
    ]})
}

pub fn expected() -> Evidence {
    Evidence {
        version: crate::enrichment::VERSION,
        timestamps: Some(crate::enrichment::Timestamps {
            created_at: Some(crate::enrichment::TimestampOrigin::SourceMetadata {
                field: crate::enrichment::TimestampField::SessionTimeCreated,
                rule_version: crate::enrichment::VERSION,
            }),
            updated_at: Some(crate::enrichment::TimestampOrigin::SourceMetadata {
                field: crate::enrichment::TimestampField::SessionTimeUpdated,
                rule_version: crate::enrichment::VERSION,
            }),
        }),
        title: Some(Origin::SourceMetadata {
            field: SourceField::SessionTitle,
        }),
        project: Some(Origin::SourceMetadata {
            field: SourceField::SessionDirectory,
        }),
        repository: Some(Origin::SourceMetadata {
            field: SourceField::ProjectWorktree,
        }),
    }
}
