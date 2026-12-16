use super::*;

#[test]
fn structural_amplification_and_metadata_overflow_fail_before_retention() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    let source = discover(&path).unwrap().remove(0);
    let data = format!(
        "{{\"content\":[{}{{\"type\":\"other\"}}]}}",
        "{\"type\":\"other\"},".repeat(65_536)
    );
    assert!(data.len() < 8 * 1024 * 1024);
    upstream
        .execute(
            "UPDATE session_message SET data=?1 WHERE id='assistant'",
            [&data],
        )
        .unwrap();
    assert!(
        parse(&source.identity)
            .err()
            .unwrap()
            .error
            .message
            .contains("structural")
    );
    upstream
        .execute(
            "UPDATE session SET title=?1 WHERE id='alpha'",
            ["x".repeat(8 * 1024 * 1024 + 1)],
        )
        .unwrap();
    assert!(
        parse(&source.identity)
            .err()
            .unwrap()
            .error
            .message
            .contains("memory limit")
    );
}

#[test]
fn large_tool_heavy_session_preserves_every_message() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    let output = "x".repeat(1024 * 1024);
    for i in 0..40 {
        let data = serde_json::json!({"content": [
            {"type": "text", "text": format!("answer {i}")},
            {"type": "tool", "name": "read", "state": {"output": output}}
        ]});
        upstream
            .execute(
                "INSERT INTO session_message VALUES(?1,'alpha','assistant',?2,1790726401000,?3)",
                rusqlite::params![format!("large-{i}"), i + 10, data.to_string()],
            )
            .unwrap();
    }
    let source = discover(&path).unwrap().remove(0);
    let chat = parse(&source.identity).unwrap().chat.unwrap();
    // The fixture's five messages, then a reply, a call and its result each.
    assert_eq!(chat.messages.len(), 125);
    let rows: Vec<_> = chat
        .messages
        .rows()
        .unwrap()
        .skip(5)
        .collect::<Result<_, _>>()
        .unwrap();
    for (i, step) in rows.chunks(3).enumerate() {
        assert_eq!(
            step[0].dialogue_text.as_deref(),
            Some(format!("answer {i}").as_str())
        );
        assert_eq!(step[1].content, "Tool: read");
        assert_eq!(step[2].content, output);
        assert_eq!(step[2].dialogue_text.as_deref(), Some(""));
    }
    drop(rows);
    drop(chat);
}

#[test]
fn oversized_current_and_fragmented_legacy_sessions_reject_before_retention() {
    for current in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("opencode.db");
        let upstream = fixture(&path);
        let source = discover(&path).unwrap().remove(usize::from(!current));
        // Each native record is small enough to pass the 8 MiB boundary, but
        // canonical text plus searchable copies must share one retention cap.
        let text = "bounded history ".repeat(70_000);
        let data = if current {
            serde_json::to_string(&serde_json::json!({"text": text})).unwrap()
        } else {
            serde_json::to_string(&serde_json::json!({"type":"text", "text": text})).unwrap()
        };
        assert!(data.len() < 8 * 1024 * 1024);
        for i in 0..31 {
            if current {
                upstream
                    .execute(
                        "INSERT INTO session_message VALUES(?1,'alpha','user',?2,1790726401000,?3)",
                        rusqlite::params![format!("large-{i}"), i + 10, data],
                    )
                    .unwrap();
            } else {
                upstream
                    .execute(
                        "INSERT INTO part VALUES(?1,'legacy','beta',?2)",
                        rusqlite::params![format!("large-{i}"), data],
                    )
                    .unwrap();
            }
        }
        let error = parse(&source.identity).err().unwrap();
        assert!(error.error.message.contains("memory limit"));
    }
}
