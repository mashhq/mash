use super::*;
use crate::role::Role;
use serde_json::json;

#[test]
fn cursor_ide_metadata_native_reader_keeps_turn_models_and_resets_unknown_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("User/globalStorage/state.vscdb");
    let connection = crate::test_support::cursor_ide::fixture(&path);
    let key = "bubbleId:fixture-ide-session:request-1";
    let value: String = connection
        .query_row(
            "SELECT value FROM cursorDiskKV WHERE key=?1",
            [key],
            |row| row.get(0),
        )
        .unwrap();
    let mut bubble: serde_json::Value = serde_json::from_str(&value).unwrap();
    bubble["modelInfo"] = json!({"modelName":"requested-model"});
    connection
        .execute(
            "UPDATE cursorDiskKV SET value=?1 WHERE key=?2",
            params![bubble.to_string(), key],
        )
        .unwrap();
    let chat = parsed(&path);
    let rows = chat.messages.inline();
    let first = rows.iter().position(|row| row.role == Role::User).unwrap();
    let second = rows
        .iter()
        .enumerate()
        .skip(first + 1)
        .find(|(_, row)| row.role == Role::User)
        .map(|(index, _)| index)
        .unwrap();
    let responses: Vec<_> = rows[first + 1..second]
        .iter()
        .filter(|row| row.role == Role::Assistant)
        .collect();
    assert_ne!(responses.len(), 0);
    assert!(responses.iter().all(|row| {
        row.tools.model.as_ref().unwrap().requested.as_deref() == Some("requested-model")
    }));
    assert!(rows[second..].iter().all(|row| row.tools.model.is_none()));
}

#[test]
fn cursor_agent_metadata_native_reader_matches_tool_steps_to_canonical_envelopes() {
    let dir = tempfile::tempdir().unwrap();
    let path = path(dir.path());
    let connection = fixture(&path);
    let mut root = root(&connection);
    root.archives.clear();
    let messages = [
        json!({"role":"assistant","content":[{"type":"tool-call","toolCallId":"call","toolName":"shell","args":{}}]}),
        json!({"role":"tool","content":[{"type":"tool-result","toolCallId":"call","toolName":"shell","result":"done"}]}),
    ];
    root.messages = messages
        .iter()
        .map(|message| put(&connection, message.to_string().as_bytes()))
        .collect();
    let user = put(
        &connection,
        &proto::User {
            text: "Run".into(),
            ..Default::default()
        }
        .encode_to_vec(),
    );
    let step = put(
        &connection,
        &proto::Step {
            kind: Some(proto::StepKind::Tool(proto::ToolExecution {
                call_id: "call".into(),
                started_at: Some(1000),
                completed_at: Some(1025),
            })),
        }
        .encode_to_vec(),
    );
    root.turns = vec![put(
        &connection,
        &proto::Turn {
            kind: Some(proto::TurnKind::Agent(proto::AgentTurn {
                user,
                steps: vec![step],
            })),
        }
        .encode_to_vec(),
    )];
    checkpoint(&connection, &root);
    let chat = parsed(&path);
    let rows = chat.messages.inline();
    assert_eq!(
        rows[0].tools.tool_calls[0]
            .execution
            .as_ref()
            .unwrap()
            .duration_ms,
        Some(25)
    );
    assert_eq!(
        rows[1].tools.tool_results[0]
            .execution
            .as_ref()
            .unwrap()
            .duration_ms,
        Some(25)
    );
}
