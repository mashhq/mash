use super::*;
use mash_app::records::{
    self, Body, Change, Citation, Details, DuplicatePolicy, EvidenceUse, Expected, Get, Mutation,
    NoteState, Review, Scope,
};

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
    assert!(
        service
            .post("record", OTHER, &get)
            .await
            .status()
            .is_client_error()
    );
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
    let Change::Create { evidence, .. } = &mut invalid.change else {
        unreachable!()
    };
    evidence[0].quote = "a quote absent from this session".into();
    assert!(
        service
            .post("records/mutate", FIRST, &invalid)
            .await
            .status()
            .is_client_error()
    );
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
