use super::*;

#[test]
fn copilot_ide_metadata_catalog_parser_keeps_model_and_terminal_measurements() {
    let fixture = Fixture::new(false);
    let mut snapshot = session();
    let request = &mut snapshot["requests"][0];
    request["modelId"] = json!("selected-model");
    request["result"] = json!({"metadata":{"resolvedModel":"actual-model"}});
    request["response"][2]["toolId"] = json!("terminal");
    request["response"][2]["toolCallId"] = json!("call");
    request["response"][2]["toolSpecificData"] =
        json!({"kind":"terminal", "terminalCommandState":{"duration":25,"exitCode":0}});
    fixture.write("json", &snapshot.to_string());
    let chat = fixture.parse().unwrap();
    let rows = chat.messages.inline();
    assert_eq!(
        rows[1].tools.model.as_ref().unwrap().observed.as_deref(),
        Some("actual-model")
    );
    assert_eq!(
        rows[1].tools.model.as_ref().unwrap().requested.as_deref(),
        Some("selected-model")
    );
    let call = rows
        .iter()
        .flat_map(|row| &row.tools.tool_calls)
        .next()
        .unwrap();
    assert_eq!(call.execution.as_ref().unwrap().duration_ms, Some(25));
    assert!(rows.iter().all(|row| row.tools.validate().is_ok()));
}
