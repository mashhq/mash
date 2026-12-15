use crate::copilot::chat::{discovery, parse};
use crate::discovery::discover_history_files;
use crate::{AppError, Chat, HistorySource, IndexOptions, provider::Provider};
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf};

pub struct Fixture {
    pub dir: tempfile::TempDir,
    pub db: PathBuf,
    pub chats: PathBuf,
    pub upstream: rusqlite::Connection,
}

impl Fixture {
    pub fn new(global: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(if global {
            "globalStorage"
        } else {
            "workspaceStorage/workspace-hash"
        });
        std::fs::create_dir_all(&root).unwrap();
        let db = root.join("state.vscdb");
        let upstream = rusqlite::Connection::open(&db).unwrap();
        upstream.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE ItemTable(key TEXT PRIMARY KEY, value TEXT);").unwrap();
        let chats = discovery::directory(&db).unwrap();
        std::fs::create_dir(&chats).unwrap();
        std::fs::write(
            root.join("workspace.json"),
            r#"{"folder":"file:///work/cbioportal"}"#,
        )
        .unwrap();
        let result = Self {
            dir,
            db,
            chats,
            upstream,
        };
        result.catalog(&json!({"chat-session":{"sessionId":"chat-session","title":"cBioPortal chat","lastMessageDate":1000}}));
        result
    }
    pub fn catalog(&self, entries: &Value) {
        self.upstream
            .execute(
                "INSERT OR REPLACE INTO ItemTable VALUES ('chat.ChatSessionStore.index',?1)",
                [json!({"version":1,"entries":entries}).to_string()],
            )
            .unwrap();
    }
    pub fn write(&self, extension: &str, value: &str) {
        std::fs::write(self.chats.join(format!("chat-session.{extension}")), value).unwrap();
    }
    pub fn sources(&self) -> Result<Vec<HistorySource>, AppError> {
        discover_history_files(Provider::Copilot, std::slice::from_ref(&self.db), true)
            .map(|d| d.sources)
    }
    pub fn parse(&self) -> Result<Chat, AppError> {
        parse(&self.sources()?.remove(0)).map(|p| p.chat.unwrap())
    }
    pub fn options(&self) -> IndexOptions {
        IndexOptions {
            providers: [(Provider::Copilot, vec![self.db.clone()])].into(),
            roots_are_authoritative: true,
            since_days: None,
            reach: crate::discovery::Reach::Everything,
        }
    }
}

pub fn request(id: &str, text: &str) -> Value {
    json!({"requestId":id,"message":{"text":text,"parts":[]},"timestamp":100,
        "responseId":format!("response-{id}"),"responseTimestamp":200,"variableData":{"variables":[]},
        "response":[{"value":"Validate mutation metadata before importing."},
            {"kind":"thinking","value":["privatefirstthought","privatesecondthought"]},
            {"kind":"toolInvocationSerialized","invocationMessage":"privatetoolmarker","pastTenseMessage":{"value":"privatecompletedtoolmarker"},"toolSpecificData":{"output":"privateoutputmarker"},"resultDetails":{"input":"privateinputmarker","output":"privateresultmarker"}},
            {"kind":"futurePart","value":"privatefuturemarker"}]})
}

pub fn session() -> Value {
    json!({"version":3,"sessionId":"chat-session","creationDate":50,"customTitle":"Native Chat",
        "repoData":{"remoteUrl":"https://github.com/cBioPortal/cbioportal"},
        "requests":[request("request-1","Fix the cBioPortal importer")]})
}

pub fn log(entries: &[Value]) -> String {
    use std::fmt::Write as _;
    entries.iter().fold(String::new(), |mut output, value| {
        writeln!(output, "{value}").unwrap();
        output
    })
}

pub fn empty_session() -> Value {
    json!({"version":3,"sessionId":"chat-session","creationDate":1000,"initialLocation":"panel",
        "responderUsername":"","hasPendingEdits":false,"requests":[],"pendingRequests":[],
        "inputState":{"inputText":"","selections":[],"attachments":[],"mode":{"id":"agent"}}})
}

pub fn turn(id: &str, text: &str, at: i64) -> Value {
    json!({"requestId":id,"timestamp":at,
        "message":{"text":text,"parts":[{"kind":"text","text":text,"range":{"start":0,"endExclusive":1},"editorRange":{}}]},
        "agent":{"extensionId":{"value":"GitHub.copilot-chat","_lower":"github.copilot-chat"},
            "extensionDisplayName":"GitHub Copilot Chat","extensionPublisherId":"GitHub",
            "extensionVersion":"0.40.0","description":"","disambiguation":[]},
        "modelId":"copilot/auto","responseId":format!("response-{id}"),"modelState":{"value":0},
        "contentReferences":[],"codeCitations":[],"timeSpentWaiting":0,"modeInfo":{"kind":"agent"},
        "variableData":{"variables":[]},"response":[]})
}

/// One request as VS Code appends it while the response streams.
pub fn exchange(index: usize, id: &str, question: &str, answer: &str, at: i64) -> Vec<Value> {
    vec![
        json!({"kind":1,"k":["inputState","inputText"],"v":"privateunsentdraft"}),
        json!({"kind":2,"k":["requests"],"v":[turn(id, question, at)]}),
        json!({"kind":1,"k":["inputState","inputText"],"v":""}),
        json!({"kind":2,"k":["requests",index,"response"],"v":[{"kind":"thinking","value":"privatereasoning"}]}),
        json!({"kind":2,"k":["requests",index,"response"],"i":1,"v":[{"kind":"toolInvocationSerialized",
            "invocationMessage":{"value":"Reading lock.go","isTrusted":false,"supportThemeIcons":false,"supportHtml":false,"supportAlertSyntax":false},
            "toolId":"copilot_readFile","toolCallId":"call-1","isComplete":true}]}),
        json!({"kind":2,"k":["requests",index,"response"],"i":2,"v":[{"value":answer,"supportThemeIcons":false,"supportHtml":false}]}),
        json!({"kind":1,"k":["requests",index,"result"],"v":{"timings":{"totalElapsed":10},"details":"Auto","metadata":{}}}),
        json!({"kind":1,"k":["requests",index,"modelState"],"v":{"value":1,"completedAt":at + 500}}),
        json!({"kind":1,"k":["requests",index,"completionTokens"],"v":12}),
        json!({"kind":1,"k":["requests",index,"followups"],"v":[]}),
        json!({"kind":1,"k":["responderUsername"],"v":"GitHub Copilot"}),
    ]
}

impl Fixture {
    pub fn remote(folder: &str) -> Self {
        let f = Self::new(false);
        std::fs::write(
            f.db.parent().unwrap().join("workspace.json"),
            json!({ "folder": folder }).to_string(),
        )
        .unwrap();
        f.catalog(
            &json!({"chat-session":{"sessionId":"chat-session","title":"New Chat",
            "lastMessageDate":2000,"timing":{"created":1000},"initialLocation":"panel",
            "hasPendingEdits":false,"isEmpty":false,"isExternal":false,"lastResponseState":1,
            "permissionLevel":"default"}}),
        );
        f
    }

    pub fn append(&self, text: &str) {
        std::fs::OpenOptions::new()
            .append(true)
            .open(self.chats.join("chat-session.jsonl"))
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
}

pub fn uri(path: &str) -> Value {
    json!({"$mid":1,"fsPath":path,"external":format!("file://{path}"),"path":path,"scheme":"file"})
}

pub fn message_id(parts: &[&str]) -> String {
    let mut identity = vec!["copilot-chat", "chat-session"];
    identity.extend(parts);
    crate::parsers::stable_id("message", &identity)
}

pub fn agentic() -> Value {
    let mut request = request("request-1", "Validate the importer");
    request["variableData"] = json!({"variables":[
        {"kind":"file","id":"file-1","name":"importer.py","modelDescription":"attached",
            "value":{"uri":uri("/work/src/importer.py"),"range":{"startLineNumber":1,"startColumn":1,"endLineNumber":9,"endColumn":1}}},
        {"kind":"promptFile","id":"prompt-1","name":"prompt:AGENTS.md","value":uri("/work/AGENTS.md"),
            "isRoot":true,"automaticallyAdded":true},
        {"kind":"file","id":"file-1-again","name":"importer.py","value":uri("/work/src/importer.py")},
        {"kind":"paste","id":"paste-1","name":"Pasted text","value":"privatepastedtext"}
    ]});
    request["response"] = json!([
        {"kind":"mcpServersStarting","didStartServerIds":[]},
        {"kind":"thinking","value":"plan the validation","id":"thought-1"},
        {"kind":"thinking","value":"","id":"thought-1","metadata":{"vscodeReasoningDone":true}},
        {"value":"I will check ","supportThemeIcons":false},
        {"kind":"inlineReference","inlineReference":uri("/work/src/importer.py")},
        {"value":" and the ","supportThemeIcons":false},
        {"kind":"inlineReference","inlineReference":{"name":"parse_row","kind":12,
            "location":{"uri":uri("/work/src/rows.py"),"range":{"startLineNumber":3,"startColumn":1,"endLineNumber":3,"endColumn":9}}}},
        {"value":" helper first.","supportThemeIcons":false},
        {"kind":"progressTaskSerialized","content":{"value":"Searching the workspace"},"progress":[]},
        {"kind":"toolInvocationSerialized","invocationMessage":{"value":"Reading importer.py"},
            "pastTenseMessage":{"value":"Read importer.py"},"isConfirmed":{"type":1},"isComplete":true,
            "source":{"type":"internal","label":"Built-In"},"toolCallId":"call-read","toolId":"copilot_readFile"},
        {"kind":"toolInvocationSerialized","invocationMessage":"Running the linter","isComplete":true,
            "toolCallId":"call-lint","toolId":"mcp_lint","toolSpecificData":{"kind":"input","rawInput":{"path":"src"}},
            "resultDetails":{"input":"{}","output":[{"type":"embed","value":"lint failed"}],"isError":true}},
        {"value":"\n```python\n"},
        {"kind":"undoStop","id":"stop-1"},
        {"kind":"codeblockUri","uri":uri("/work/src/importer.py"),"isEdit":true},
        {"kind":"textEditGroup","uri":uri("/work/src/importer.py"),"edits":[[{"text":"privateedittext","range":{}}]],"done":true},
        {"value":"\n```\n"},
        {"value":"The importer now validates rows; see "},
        {"kind":"inlineReference","inlineReference":{"$mid":1,"path":"/docs/import","scheme":"https","authority":"example.org","external":"https://example.org/docs/import"}},
        {"value":"."}
    ]);
    json!({"version":3,"sessionId":"chat-session","creationDate":50,"requests":[request]})
}
