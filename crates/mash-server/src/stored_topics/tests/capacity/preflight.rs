//! Verify the complete fixture interpretation before seeding the larger shape.
use super::{Service, corpus, plans, publish};

pub(super) async fn verify() {
    let turns = 320;
    let chats = 8;
    let directory = tempfile::tempdir().unwrap();
    let fixture = Service::start(directory.path()).await;
    assert!(fixture.store.embedding().0.is_none());
    for index in 0..chats {
        fixture.seed(&corpus::chat(index, chats, turns)).await;
    }
    // This is the real HTTP ingestion and canonical SQL snapshot, including
    // interpretation, ancestry persistence, masking and newline preparation.
    let snapshot = publish::snapshot(&fixture, turns).await;
    for input in snapshot.inputs {
        let global = input.message_ids[0][1..17].parse::<usize>().unwrap();
        assert_eq!(input.message_ids.len(), corpus::fanout(global, turns));
        assert!(
            input
                .message_ids
                .iter()
                .all(|id| id[1..17].parse::<usize>().unwrap() == global)
        );
    }
    let root = std::path::PathBuf::from(std::env::var_os("MASH_TOPIC_SQL_ARTIFACT").unwrap());
    let artifact = root.join("preflight");
    std::fs::create_dir(&artifact).unwrap();
    publish::publish(&fixture, turns).await;
    plans(&fixture, &artifact).await;
    if std::env::var_os("MASH_TOPIC_CAPACITY_ANALYZE_DIAGNOSTIC").is_some() {
        let statistics = fixture
            .store
            .history()
            .analyze_dialogue_selection_fixture()
            .await
            .unwrap();
        std::fs::write(
            root.join("statistics.json"),
            serde_json::to_vec_pretty(&statistics).unwrap(),
        )
        .unwrap();
        let after = root.join("preflight-after-analyze");
        std::fs::create_dir(&after).unwrap();
        plans(&fixture, &after).await;
        assert_identity_plan(&after);
        fixture.cleanup().await;
        return;
    }
    assert_identity_plan(&artifact);
    fixture.cleanup().await;
    println!("capacity real_canonical_preflight_passed turns={turns} chats={chats} model_calls=0");
}

pub(super) fn assert_identity_plan(artifact: &std::path::Path) {
    let plan: serde_json::Value =
        serde_json::from_slice(&std::fs::read(artifact.join("analyzed.json")).unwrap()).unwrap();
    assert!(
        identity_index_probe(&plan),
        "message identity must bind the index probe"
    );
    assert!(
        member_index_probe(&plan),
        "complete turn identity must bind the restricted membership probe"
    );
}

fn member_index_probe(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(fields) => {
            fields.get("Index Name").and_then(serde_json::Value::as_str)
                == Some("topic_dialogue_pkey")
                && fields
                    .get("Index Cond")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|condition| {
                        ["group_id", "node_id", "chat_id", "turn_id", "selected."]
                            .iter()
                            .all(|key| condition.contains(key))
                    })
                && fields
                    .get("Actual Loops")
                    .and_then(serde_json::Value::as_u64)
                    .is_some_and(|loops| loops > 0)
                || fields.values().any(member_index_probe)
        }
        serde_json::Value::Array(values) => values.iter().any(member_index_probe),
        _ => false,
    }
}

fn identity_index_probe(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(fields) => {
            fields
                .get("Index Cond")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|condition| condition.contains("contributing.message_id"))
                && fields
                    .get("Actual Loops")
                    .and_then(serde_json::Value::as_u64)
                    .is_some_and(|loops| loops > 0)
                || fields.values().any(identity_index_probe)
        }
        serde_json::Value::Array(values) => values.iter().any(identity_index_probe),
        _ => false,
    }
}
