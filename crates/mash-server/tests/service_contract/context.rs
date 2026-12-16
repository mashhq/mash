//! Branch ancestry and bounded canonical/projection reads use the same service.
use super::*;
use mash_ingest::NormalizedMessage;
use mash_model::{message_context::MessageContext, provider::Provider, role::Role};
use mash_storage::storage::MessageContent;

fn row(
    ordinal: i64,
    ancestry: MessageContext,
    content: &str,
    projection: &str,
) -> NormalizedMessage {
    NormalizedMessage {
        source: None,
        id: format!("message-{ordinal}"),
        ordinal,
        role: if projection.is_empty() {
            Role::Tool
        } else {
            Role::User
        },
        context: ancestry,
        content: content.into(),
        dialogue_text: Some(projection.into()),
        created_at: None,
        attachments: Vec::new(),
        tools: mash_model::tools::Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    }
}

async fn view(
    service: &Service,
    ordinal: i64,
    radius: u32,
    content: MessageContent,
) -> protocol::HistoryWindow {
    service
        .json(
            "view",
            SECOND,
            &protocol::View {
                node_id: "first".into(),
                id: format!("message-{ordinal}"),
                context: radius,
                content,
            },
        )
        .await
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_branch_context_keeps_ancestry_and_projection_boundaries() {
    let service = Service::start();
    let parent = |id| MessageContext::Parent {
        id: format!("message-{id}"),
    };
    let mut messages = vec![
        row(0, MessageContext::Root, "root request", "root request"),
        row(1, parent(0), "left reply", "left reply"),
        row(2, parent(1), "left detail", "left detail"),
        row(
            3,
            MessageContext::Root,
            "independent root",
            "independent root",
        ),
        row(
            5,
            parent(0),
            "right request\nprivate tool marker",
            "right request",
        ),
        row(6, parent(5), "right reply", "right reply"),
        row(8, parent(6), "private output", ""),
    ];
    messages
        .extend((100..1400).map(|id| row(id, MessageContext::Root, "other root", "other root")));
    super::native::seed_messages(&service, Provider::Cursor, "branch", messages, &mut 0).await;
    for content in [MessageContent::Canonical, MessageContent::SearchProjection] {
        for (anchor, radius, expected) in [
            (5, 1, vec![0, 5, 6]),
            (0, 2, vec![0, 1, 2]),
            (3, 3, vec![3]),
            (5, 2, vec![0, 5, 6, 8]),
        ] {
            let window = view(&service, anchor, radius, content).await;
            let ids: Vec<_> = window
                .messages
                .iter()
                .map(|message| message.id.as_str())
                .collect();
            let expected: Vec<_> = expected
                .into_iter()
                .map(|id| format!("message-{id}"))
                .collect();
            assert_eq!(ids, expected);
        }
        let small = view(&service, 5, 2, content).await;
        let large = view(&service, 5, 100, content).await;
        assert_eq!(
            serde_json::to_value(small.messages).unwrap(),
            serde_json::to_value(large.messages).unwrap()
        );
    }
    assert!(
        view(&service, 5, 0, MessageContent::Canonical)
            .await
            .messages[0]
            .content
            .contains("private tool marker")
    );
    assert_eq!(
        view(&service, 5, 0, MessageContent::SearchProjection)
            .await
            .messages[0]
            .content,
        "right request"
    );
    assert_batch_contexts(&service).await;
    service.cleanup().await;
}

async fn assert_batch_contexts(service: &Service) {
    let anchors = || {
        vec![
            protocol::View {
                node_id: "first".into(),
                id: "message-5".into(),
                context: 2,
                content: MessageContent::SearchProjection,
            },
            protocol::View {
                node_id: "first".into(),
                id: "missing".into(),
                context: 2,
                content: MessageContent::SearchProjection,
            },
        ]
    };
    for token in [SECOND, OTHER] {
        let body = service
            .post(
                "contexts",
                token,
                &protocol::Contexts { anchors: anchors() },
            )
            .await
            .error_for_status()
            .unwrap()
            .text()
            .await
            .unwrap();
        let mut results = std::collections::BTreeMap::new();
        for line in body.lines() {
            let protocol::ContextResult::Complete { index, messages } =
                serde_json::from_str(line).unwrap()
            else {
                panic!("failed context batch")
            };
            assert!(results.insert(index, messages).is_none());
        }
        assert_eq!(results.len(), 2);
        assert!(results[&1].is_empty());
        if token == SECOND {
            assert_eq!(results[&0].len(), 4);
        } else {
            assert!(results[&0].is_empty());
        }
    }
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_context_batches_authenticate_and_validate_before_reading() {
    let service = Service::start();
    let anchor = serde_json::json!({"node_id":"first","id":"message","context":2,"content":"search-projection"});
    assert_eq!(
        service
            .post(
                "contexts",
                "wrong-token",
                &serde_json::json!({"anchors":[anchor.clone()]})
            )
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    for input in [
        serde_json::json!({"anchors":[]}),
        serde_json::json!({"anchors":vec![anchor.clone(); 65]}),
        serde_json::json!({"anchors":[anchor.clone(),anchor.clone()]}),
        serde_json::json!({"anchors":[{"node_id":"first","id":"message","context":3,"content":"search-projection"}]}),
        serde_json::json!({"anchors":[{"node_id":"first","id":"message","context":2}]}),
        serde_json::json!({"anchors":[{"node_id":"first","id":"","context":2,"content":"search-projection"}]}),
    ] {
        assert_eq!(
            service.post("contexts", FIRST, &input).await.status(),
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        service
            .post("contexts", FIRST, &serde_json::json!({"anchors":[anchor]}))
            .await
            .status(),
        StatusCode::OK
    );
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_context_reads_multiple_topology_pages_and_selected_body_batches() {
    let service = Service::start();
    let messages = (0..1256)
        .map(|ordinal| {
            row(
                ordinal,
                MessageContext::Linear,
                &format!("canonical {ordinal}: {}", "payload ".repeat(128)),
                &format!("projection {ordinal}"),
            )
        })
        .collect();
    super::native::seed_messages(&service, Provider::Cursor, "linear", messages, &mut 0).await;
    for content in [MessageContent::Canonical, MessageContent::SearchProjection] {
        let window = view(&service, 125, 100, content).await;
        assert_eq!(window.messages.len(), 201);
        for (index, message) in window.messages.iter().enumerate() {
            let ordinal = index + 25;
            assert_eq!(message.id, format!("message-{ordinal}"));
            assert_eq!(message.ordinal, i64::try_from(ordinal).unwrap());
            let expected = match content {
                MessageContent::Canonical => {
                    format!("canonical {ordinal}: {}", "payload ".repeat(128))
                }
                MessageContent::SearchProjection => format!("projection {ordinal}"),
            };
            assert_eq!(message.content, expected);
        }
    }
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_invalid_source_ancestry_preserves_committed_history_and_revision() {
    let service = Service::start();
    ingestion::seed(&service).await;
    let before: serde_json::Value = service.get("freshness", FIRST).await.json().await.unwrap();
    let original = service.chat(FIRST, 0, 100).await;
    let mut sequence = 4;
    for parent in ["missing", "follow-up"] {
        sequence += 1;
        service
            .upload(FIRST, &ingestion::upload(sequence, ingestion::begin()))
            .await;
        let Command::AppendMessages {
            attempt,
            offset,
            mut messages,
        } = ingestion::append()
        else {
            panic!("message fixture")
        };
        messages[1].context = MessageContext::Parent { id: parent.into() };
        messages[2].context = MessageContext::Parent {
            id: "answer".into(),
        };
        sequence += 1;
        service
            .upload(
                FIRST,
                &ingestion::upload(
                    sequence,
                    Command::AppendMessages {
                        attempt,
                        offset,
                        messages,
                    },
                ),
            )
            .await;
        sequence += 1;
        let command = ingestion::upload(sequence, ingestion::commit());
        let rejected = service.upload(FIRST, &command).await;
        assert!(matches!(
            rejected.outcome,
            mash_ingest::ingestion::Outcome::Rejected { .. }
        ));
        assert_eq!(service.upload(FIRST, &command).await, rejected);
        let current: serde_json::Value =
            service.get("freshness", FIRST).await.json().await.unwrap();
        assert_eq!(
            current["nodes"][0]["history_state"],
            before["nodes"][0]["history_state"]
        );
        assert_eq!(
            current["nodes"][0]["source_coverage"]["rejected_sources"],
            1
        );
        let retained = service.chat(FIRST, 0, 100).await;
        assert_eq!(
            serde_json::to_value(&retained).unwrap(),
            serde_json::to_value(&original).unwrap()
        );
    }
    service.cleanup().await;
}
