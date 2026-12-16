use serde_json::{Value, json};
use std::{fs::File, io::Write, path::Path};

pub fn record(id: &str, kind: &str, data: Value) -> Value {
    let mut result =
        json!({"id":id,"parentId":"previous-event","timestamp":"2026-09-30T10:00:01Z","type":kind});
    result["data"] = data;
    result
}

pub fn header(session: &str) -> Value {
    let mut value = record(
        "start",
        "session.start",
        json!({
            "sessionId":session,"version":1,"producer":"copilot-agent","copilotVersion":"1.0.89",
            "startTime":"2026-09-30T10:00:00Z",
            "context":{"cwd":"/work/cbioportal","gitRoot":"/work/cbioportal","repository":"team/cbioportal"}
        }),
    );
    value["parentId"] = Value::Null;
    value
}

pub fn fixture() -> Vec<Value> {
    vec![
        header("copilot-session"),
        record(
            "request",
            "user.message",
            json!({"content":"Fix the cBioPortal importer","source":"user","attachments":[],"transformedContent":"privatetransformedmarker"}),
        ),
        record(
            "delta",
            "assistant.message_delta",
            json!({"messageId":"answer","deltaContent":"deltaduplicatemarker"}),
        ),
        record(
            "answer",
            "assistant.message",
            json!({"messageId":"answer","content":"Validate mutation metadata before importing.","reasoningText":"privatereasoningmarker","toolRequests":[{"toolCallId":"call","name":"read_file","arguments":{"path":"privatetoolmarker"}}]}),
        ),
        record(
            "execution",
            "tool.execution_start",
            json!({"toolCallId":"call","toolName":"read_file","arguments":{"path":"privatetoolmarker"}}),
        ),
        record(
            "result",
            "tool.execution_complete",
            json!({"success":true,"toolCallId":"call","result":{"content":"shortresultmarker","detailedContent":"privateoutputmarker"}}),
        ),
        record(
            "injected",
            "user.message",
            json!({"content":"privateskillmarker","source":"skill-pdf"}),
        ),
        record(
            "automatic",
            "user.message",
            json!({"content":"privateautopilotmarker","source":"user","isAutopilotContinuation":true}),
        ),
        {
            let mut value = record(
                "subrequest",
                "user.message",
                json!({"content":"privatesubagentrequest","source":"user"}),
            );
            value["agentId"] = "subagent-1".into();
            value
        },
        {
            let mut value = record(
                "subanswer",
                "assistant.message",
                json!({"messageId":"subanswer","content":"privatesubagentanswer"}),
            );
            value["agentId"] = "subagent-1".into();
            value
        },
        record(
            "legacy-sub",
            "assistant.message",
            json!({"messageId":"legacy-sub","content":"privatelegacysubagent","parentToolCallId":"task-1"}),
        ),
        record(
            "compact",
            "session.compaction_complete",
            json!({"success":true,"summaryContent":"privatecompactionmarker"}),
        ),
        record(
            "followup",
            "user.message",
            json!({"content":"Also check structural variants","source":"user"}),
        ),
    ]
}

pub fn write(path: &Path, records: &[Value]) {
    let mut file = File::create(path).unwrap();
    for record in records {
        writeln!(file, "{record}").unwrap();
    }
}

pub fn write_many(path: &Path, duplicate: bool) {
    let mut output = File::create(path).unwrap();
    for event in &fixture()[..4] {
        writeln!(output, "{event}").unwrap();
    }
    for index in 0..25_000 {
        let mut event = record(
            &format!("operational-{index:05}"),
            "assistant.message_delta",
            json!({"messageId":"answer","deltaContent":"ignored delta"}),
        );
        event["ephemeral"] = json!(true);
        writeln!(output, "{event}").unwrap();
    }
    if duplicate {
        // Header identities must still be tracked after migration to disk,
        // and ephemeral events must not bypass exact duplicate validation.
        let mut event = record(
            "start",
            "assistant.message_delta",
            json!({"deltaContent":"ignored"}),
        );
        event["ephemeral"] = json!(true);
        writeln!(output, "{event}").unwrap();
    }
}
