use super::*;
use crate::{
    history::tests::{chat, message},
    role::Role,
};

const QUOTE: &str = "Please preserve café\0東京 exactly.";
const REPOSITORY: &str = "repository\0東京";

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_memory_queries_and_duplicates_use_the_migrated_unicode_case_mapping() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "case".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let message = message("prompt", 0, Role::User);
    let mut citation = citation();
    citation.quote.clone_from(&message.content);
    citation.expected_fingerprint = None;
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat(), &[message])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let mut body = body();
    body.statement = "İSTANBUL".into();
    let mut mutation = records::Mutation {
        operation_id: "unicode-case".into(),
        change: records::Change::Create {
            scope: records::Scope::Personal,
            body,
            evidence: vec![citation],
            on_duplicate: records::DuplicatePolicy::Reuse,
        },
    };
    let original = store.mutate_record(&identity, &mutation).await.unwrap();
    // Migration15 backfills existing NUL-free statements using the database's
    // Unicode case mapping, which may differ from Rust's Unicode lowercase.
    sqlx::query("UPDATE mash.record_revisions SET statement_lower=convert_to(lower('İSTANBUL'),'UTF8') WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).execute(&store.pool).await.unwrap();
    mutation.operation_id = "reuse-unicode-case".into();
    let reused = store.mutate_record(&identity, &mutation).await.unwrap();
    assert!(reused.reused);
    assert_eq!(reused.record_id, original.record_id);
    let page = store
        .list_records(
            &identity,
            &records::List {
                query: Some("İSTANBUL".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(page.records.len(), 1);
    assert_eq!(page.records[0].id, original.record_id);
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics credentials"]
async fn postgres_memory_only_nul_discloses_analytical_projection_without_changing_canonical_body()
{
    use crate::history::analytics::{Limits, Query, Scalar};
    let store = HistoryStore::open_with_analytics(
        &std::env::var("MASH_TEST_POSTGRES_URL").unwrap(),
        &std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap(),
    )
    .await
    .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "memory".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let source = message("prompt", 0, Role::User);
    let mut citation = citation();
    citation.quote.clone_from(&source.content);
    citation.expected_fingerprint = None;
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat(), &[source])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let mutation = records::Mutation {
        operation_id: "memory-nul".into(),
        change: records::Change::Create {
            scope: records::Scope::Personal,
            body: body(),
            evidence: vec![citation],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    };
    let receipt = store.mutate_record(&identity, &mutation).await.unwrap();
    let query = Query {
        nodes: None,
        selection: None,
        sql: "SELECT body FROM memories".into(),
        parameters: std::collections::BTreeMap::new(),
        limits: Limits::default(),
    };
    let result = store
        .analyze(&identity, std::slice::from_ref(&identity.node_id), &query)
        .await
        .unwrap();
    assert_eq!(
        result.rows,
        vec![vec![Scalar::Text(body().statement.replace('\0', "␀"))]]
    );
    assert!(
        result
            .warnings
            .iter()
            .any(|warning| warning.contains("NUL"))
    );
    let record = store
        .get_record(
            &identity,
            &records::Get {
                id: receipt.record_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(record.revisions[0].body, body());
    store
        .mutate_record(
            &identity,
            &records::Mutation {
                operation_id: "forget-memory".into(),
                change: records::Change::Forget {
                    expected: records::Expected {
                        id: receipt.record_id,
                        revision: 1,
                    },
                },
            },
        )
        .await
        .unwrap();
    let result = store
        .analyze(&identity, std::slice::from_ref(&identity.node_id), &query)
        .await
        .unwrap();
    assert_eq!(result.rows, Vec::<Vec<Scalar>>::new());
    assert_eq!(result.warnings, Vec::<String>::new());
    store.retire(&identity).await.unwrap();
}

fn scope() -> records::Scope {
    records::Scope::Repository {
        identity: REPOSITORY.into(),
    }
}

fn body() -> records::Body {
    records::Body {
        statement: "Preserve Café\0東京 exactly".into(),
        rationale: "An explicit\0request".into(),
        review: records::Review::Established,
        details: records::Details::Preference {
            state: records::PreferenceState::Active,
            conditions: vec!["Every\0session".into()],
        },
        effective_at: None,
        recorded_by: "memory\0test".into(),
        icon: None,
    }
}

fn citation() -> records::Citation {
    records::Citation {
        message_id: "prompt".into(),
        session_id: None,
        quote: QUOTE.into(),
        purpose: records::EvidenceUse::Endorsement,
        expected_fingerprint: Some(blake3::hash(QUOTE.as_bytes()).to_hex().to_string()),
    }
}

fn create(operation: &str) -> records::Mutation {
    records::Mutation {
        operation_id: operation.into(),
        change: records::Change::Create {
            scope: scope(),
            body: body(),
            evidence: vec![citation()],
            on_duplicate: records::DuplicatePolicy::Reuse,
        },
    }
}

async fn assert_record(store: &HistoryStore, identity: &Identity, id: &str) {
    let record = store
        .get_record(
            identity,
            &records::Get {
                id: id.into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(record.scope, scope());
    assert_eq!(record.revisions[0].body, body());
    assert_eq!(record.revisions[0].evidence[0].quote, QUOTE);
    assert!(record.revisions[0].evidence_current);
    let page = store
        .list_records(
            identity,
            &records::List {
                node_id: Some(identity.node_id.clone()),
                scope: Some(scope()),
                query: Some("CAFÉ\0東京".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(page.records.len(), 1);
    assert_eq!(page.records[0].id, id);
    let matches = store
        .record_matches(
            identity,
            &records::matches::Request {
                scope: scope(),
                body: body(),
            },
            crate::redaction::Policy::ON,
        )
        .await
        .unwrap();
    assert!(matches.suggestions[0].exact);
    assert_eq!(matches.suggestions[0].statement, body().statement);
    let recalled = store
        .recall_records(
            identity,
            &records::recall::Request {
                scope: scope(),
                query: Some("CAFÉ\0東京".into()),
                file: None,
                include_personal: false,
                include_review: false,
                limit: None,
                byte_budget: None,
                machines: records::recall::Machines::default(),
                format: records::recall::Format::default(),
            },
            crate::redaction::Policy::ON,
        )
        .await
        .unwrap();
    assert_eq!(
        recalled
            .records
            .iter()
            .find(|record| record.id == id)
            .unwrap()
            .body,
        body()
    );
    let capture = store
        .record_capture(
            identity,
            &records::capture::Policy::default(),
            &records::capture::Request {
                session_id: Some("chat".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(capture.current.unwrap().scope, scope());
}

async fn extract(store: &HistoryStore, identity: &Identity) {
    let inspect = records::extraction::Inspect {
        scope: scope(),
        chat_id: "chat".into(),
    };
    let state = store
        .extraction_checkpoint(identity, &inspect)
        .await
        .unwrap();
    let mut candidate = body();
    candidate.review = records::Review::Candidate;
    let request = records::extraction::Request {
        operation_id: "extract".into(),
        scope: scope(),
        chat_id: "chat".into(),
        source_fingerprint: state.source_fingerprint,
        records: vec![records::extraction::Draft {
            body: candidate.clone(),
            evidence: vec![citation()],
            on_duplicate: records::DuplicatePolicy::Reuse,
        }],
    };
    let result = store.extract_records(identity, &request).await.unwrap();
    let record = store
        .get_record(
            identity,
            &records::Get {
                id: result.records[0].record_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(record.revisions[0].body, candidate);
    let retry = store.extract_records(identity, &request).await.unwrap();
    assert_eq!(
        records::encode(&retry).unwrap(),
        records::encode(&result).unwrap()
    );
    assert!(
        store
            .extraction_checkpoint(identity, &inspect)
            .await
            .unwrap()
            .up_to_date
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_memory_nul_text_preserves_scope_queries_receipts_and_archive() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let source = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "source".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let target = Identity {
        node_id: "target".into(),
        ..source.clone()
    };
    store.admit(&source).await.unwrap();
    store.admit(&target).await.unwrap();
    let mut chat = chat();
    chat.repository = Some(REPOSITORY.into());
    let mut message = message("prompt", 0, Role::User);
    message.content = QUOTE.into();
    message.projection = QUOTE.into();
    let mut transaction = store.write(&source).await.unwrap();
    crate::history::replace_chat(&mut transaction, &source, &chat, &[message])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let mutation = create("remember");
    let mut altered = create("altered-quote");
    if let records::Change::Create { evidence, .. } = &mut altered.change {
        evidence[0].quote = evidence[0].quote.replace('\0', "␀");
    }
    assert!(store.mutate_record(&source, &altered).await.is_err());
    let receipt = store.mutate_record(&source, &mutation).await.unwrap();
    let retry = store.mutate_record(&source, &mutation).await.unwrap();
    assert_eq!(
        records::encode(&retry).unwrap(),
        records::encode(&receipt).unwrap()
    );
    let duplicate = store
        .mutate_record(&source, &create("duplicate"))
        .await
        .unwrap();
    assert!(duplicate.reused);
    assert_eq!(duplicate.record_id, receipt.record_id);
    assert_record(&store, &source, &receipt.record_id).await;
    extract(&store, &source).await;
    let directory = tempfile::tempdir().unwrap();
    let archive = directory.path().join("memory.ndjson");
    let manifest = store.export_archive(&source, &archive).await.unwrap();
    let import = crate::shared::protocol::archive::Import {
        operation_id: "restore".into(),
        digest: manifest.digest,
    };
    store
        .import_archive(&target, &import, &archive)
        .await
        .unwrap();
    assert_record(&store, &target, &receipt.record_id).await;
    assert!(
        store
            .extraction_checkpoint(
                &target,
                &records::extraction::Inspect {
                    scope: scope(),
                    chat_id: "chat".into()
                }
            )
            .await
            .unwrap()
            .up_to_date
    );
    let replayed = store.mutate_record(&target, &mutation).await.unwrap();
    assert_eq!(
        records::encode(&replayed).unwrap(),
        records::encode(&receipt).unwrap()
    );
    store.retire(&source).await.unwrap();
    store.retire(&target).await.unwrap();
}
