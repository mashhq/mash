use super::*;
use mash_storage::records::citation::{Problem, Refusal};
use mash_storage::records::{
    self, Body, Change, Citation, Details, DuplicatePolicy, EvidenceUse, Expected, Get, Mutation,
    NoteState, Review, Scope,
};

fn evidence_mut(mutation: &mut Mutation) -> &mut Vec<Citation> {
    let Change::Create { evidence, .. } = &mut mutation.change else {
        unreachable!()
    };
    evidence
}

/// A quote the service cannot verify is a usage error naming its evidence
/// item, in the one form a client recognizes.
async fn refused_quote(service: &Service, mutation: &Mutation, problem: Problem) {
    let response = service.post("records/mutate", FIRST, mutation).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error: mash_model::AppError = response.json().await.unwrap();
    assert_eq!(Refusal::read(&error), Some(Refusal::new(0, problem)));
}

pub(super) fn creation() -> Mutation {
    Mutation {
        operation_id: "create-note".into(),
        change: Change::Create {
            scope: Scope::Personal,
            body: Body {
                statement: "Preserve the complete history".into(),
                rationale: String::new(),
                review: Review::Established,
                details: Details::Note {
                    state: NoteState::Active,
                },
                effective_at: None,
                recorded_by: "http-contract".into(),
                icon: Some(records::TopicIcon::Archive),
            },
            evidence: vec![Citation {
                message_id: String::new(),
                session_id: Some("native-session".into()),
                quote: "Please preserve the complete history.".into(),
                purpose: EvidenceUse::Endorsement,
                expected_fingerprint: None,
            }],
            on_duplicate: DuplicatePolicy::Report,
        },
    }
}

/// A ranked list finds the query's words in any field and says where; the
/// record is also found by the chat it cites, as recall finds it by a word.
async fn ranked_list(service: &Service) {
    let ranked = records::List {
        query: Some("complete histor".into()),
        ranked: true,
        chats: vec!["absent".into(), "conversation".into()],
        ..Default::default()
    };
    let page: records::Page = service.json("records", FIRST, &ranked).await;
    assert_eq!(page.records.len(), 1);
    assert_eq!(
        page.records[0].matched,
        [records::Field::Statement, records::Field::Quote]
    );
    let recall = records::recall::Request {
        scope: Scope::Personal,
        query: Some("preserve".into()),
        file: None,
        include_personal: false,
        include_review: false,
        limit: None,
        byte_budget: None,
        machines: records::recall::Machines::Group,
        format: records::recall::Format::Records,
    };
    let recalled: records::recall::Response = service.json("records/recall", FIRST, &recall).await;
    assert_eq!(recalled.records[0].matched, page.records[0].matched);
    let elsewhere = records::List {
        chats: vec!["absent".into()],
        ..ranked
    };
    let page: records::Page = service.json("records", FIRST, &elsewhere).await;
    assert!(page.records.is_empty());
}

/// The topic icon a record's saver chose comes back with the body, except to
/// a client one protocol back, which would refuse a body field it does not
/// know; a name outside the list is refused.
async fn topic_icon(service: &Service, record: &records::Record, get: &Get) {
    assert_eq!(
        record.revisions[0].body.icon,
        Some(records::TopicIcon::Archive)
    );
    for (path, request) in [
        ("record", serde_json::to_value(get).unwrap()),
        ("records", serde_json::json!({})),
    ] {
        let older = reqwest::Client::new()
            .post(format!("{}/v1/{path}", service.url()))
            .bearer_auth(FIRST)
            .header(
                mash_model::service_protocol::PROTOCOL_HEADER,
                mash_model::service_protocol::OLDEST_CLIENT,
            )
            .json(&request)
            .send()
            .await
            .unwrap();
        assert_eq!(older.status(), StatusCode::OK);
        let answer = older.text().await.unwrap();
        assert!(answer.contains("Preserve the complete history"), "{answer}");
        // Icons entered protocol 2; the oldest served client may already read them.
        assert_eq!(
            answer.contains("\"icon\""),
            mash_model::service_protocol::OLDEST_CLIENT >= 2,
            "{answer}"
        );
    }
    let unlisted = service
        .post(
            "records/mutate",
            FIRST,
            &serde_json::json!({"operation_id": "create-unlisted", "change": {
                "action": "create", "scope": {"kind": "personal"}, "evidence": [],
                "body": {"statement": "Another note", "review": "established",
                    "details": {"kind": "note", "state": "active"}, "effective_at": null,
                    "recorded_by": "http-contract", "icon": "sparkle"}}}),
        )
        .await;
    assert!(unlisted.status().is_client_error());
    assert!(
        unlisted
            .text()
            .await
            .unwrap()
            .contains("icon must be one of the topic icons")
    );
}

/// Another machine of the group reviews the first machine's record; a
/// machine of another group cannot, and a repeated request replays.
async fn reviewed_from_another_machine(service: &Service, saved: &records::Receipt) {
    let review = records::review::Request {
        operation_id: "still-holds".into(),
        record: records::review::Target {
            node_id: Some("first".into()),
            id: saved.record_id.clone(),
            revision: saved.revision,
        },
        action: records::review::Action::StillHolds,
        related: None,
        via: records::review::Via::Dashboard,
        evidence: Vec::new(),
    };
    let refused = service.post("records/review", OTHER, &review).await;
    assert!(refused.status().is_client_error());
    let receipt: records::Receipt = service.json("records/review", SECOND, &review).await;
    assert_eq!(receipt.revision, saved.revision);
    let replayed: records::Receipt = service.json("records/review", SECOND, &review).await;
    assert_eq!(replayed.record_id, receipt.record_id);
    let get = Get {
        id: saved.record_id.clone(),
        node_id: Some("first".into()),
        ..Default::default()
    };
    let record: records::Record = service.json("record", SECOND, &get).await;
    assert_eq!(record.reviews.len(), 1);
    assert_eq!(record.reviews[0].reviewer_node, "second");
    let stale = records::review::Request {
        operation_id: "stale".into(),
        record: records::review::Target {
            revision: saved.revision + 1,
            ..review.record.clone()
        },
        ..review
    };
    let refused = service.post("records/review", SECOND, &stale).await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_memory_mutation_receipts_citations_and_forget() {
    let mut service = Service::start();
    ingestion::seed(&service).await;
    let create = creation();
    assert_eq!(
        service
            .post("records/mutate", "invalid-token", &create)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let saved: records::Receipt = service.json("records/mutate", FIRST, &create).await;
    assert_eq!(saved.revision, 1);
    service.restart();
    let retried: records::Receipt = service.json("records/mutate", FIRST, &create).await;
    assert_eq!(retried.record_id, saved.record_id);
    assert_eq!(retried.revision, saved.revision);
    let get = Get {
        id: saved.record_id.clone(),
        history: true,
        ..Default::default()
    };
    let record: records::Record = service.json("record", FIRST, &get).await;
    assert_eq!(record.current_revision, 1);
    assert_eq!(record.revisions[0].evidence[0].message_id, "question");
    topic_icon(&service, &record, &get).await;
    assert!(
        service
            .post("record", OTHER, &get)
            .await
            .status()
            .is_client_error()
    );
    ranked_list(&service).await;
    reviewed_from_another_machine(&service, &saved).await;
    let mut conflicting = create.clone();
    conflicting.change = Change::Forget {
        expected: Expected {
            id: saved.record_id.clone(),
            revision: 1,
        },
    };
    assert!(
        service
            .post("records/mutate", FIRST, &conflicting)
            .await
            .status()
            .is_client_error()
    );
    let mut invalid = create.clone();
    invalid.operation_id = "invalid-citation".into();
    let evidence = evidence_mut(&mut invalid);
    evidence[0].quote = "a quote absent from this session".into();
    refused_quote(&service, &invalid, Problem::QuoteNotInSession).await;
    evidence_mut(&mut invalid)[0] = Citation {
        message_id: "question".into(),
        session_id: None,
        quote: "Please preserve teh complete history.".into(),
        purpose: EvidenceUse::Endorsement,
        expected_fingerprint: None,
    };
    refused_quote(&service, &invalid, Problem::QuoteNotInMessage).await;
    let forget = protocol::Forget {
        id: "conversation".into(),
        node_id: None,
    };
    let result: protocol::ForgetResult = service.json("forget", FIRST, &forget).await;
    assert!(result.forgotten);
    assert!(
        service
            .post("record", FIRST, &get)
            .await
            .status()
            .is_client_error()
    );
    service.cleanup().await;
}
