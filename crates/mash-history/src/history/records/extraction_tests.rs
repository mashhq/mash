use super::tests::{body, citation};
use super::*;
use crate::{
    history::tests::{chat, message},
    role::Role,
};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one canonical review sequence covers atomic extraction, capture, masked matches and bounded recall"
)]
async fn postgres_records_capture_extraction_matches_and_recall_use_current_history() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "review".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[message("first", 0, Role::User)],
    )
    .await
    .unwrap();
    sqlx::query("UPDATE mash.chats SET source_session='native-session' WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&mut *transaction)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let capture = records::capture::Request {
        session_id: Some("native-session".into()),
        ..Default::default()
    };
    let policy = records::capture::Policy {
        enabled: true,
        backfill_since: Some(0),
    };
    let discovery = store
        .record_capture(&identity, &policy, &capture)
        .await
        .unwrap();
    let task = discovery.current.unwrap();
    assert_eq!(task.chat_id, "chat");
    let inspect = records::extraction::Inspect {
        scope: task.scope.clone(),
        chat_id: task.chat_id.clone(),
    };
    assert!(
        !store
            .extraction_checkpoint(&identity, &inspect)
            .await
            .unwrap()
            .up_to_date
    );
    let mut candidate = body("Token ghp_K9nR2xW7bT4qM8vC6zA3sF5uH1jL0dE9pQ2r is configured");
    candidate.review = records::Review::Candidate;
    candidate.details = records::Details::Preference {
        state: records::PreferenceState::Active,
        conditions: Vec::new(),
    };
    let draft = records::extraction::Draft {
        body: candidate.clone(),
        evidence: vec![citation("first")],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    let mut request = records::extraction::Request {
        operation_id: "review".into(),
        scope: task.scope.clone(),
        chat_id: task.chat_id,
        source_fingerprint: task.source_fingerprint,
        records: vec![draft],
    };
    // Record text may not carry a credential, so nothing is saved and the
    // chat stays due; the same draft without the value is accepted below.
    let refused = store
        .extract_records(&identity, &request)
        .await
        .unwrap_err();
    assert!(refused.error.message.contains("credentials"));
    assert!(
        store
            .record_matches(
                &identity,
                &records::matches::Request {
                    scope: task.scope.clone(),
                    body: candidate.clone(),
                },
                crate::redaction::Policy::ON,
            )
            .await
            .is_err()
    );
    candidate.statement = "Token is configured in Infisical".into();
    request.records[0].body.clone_from(&candidate);
    let mut invalid = request.records[0].clone();
    invalid.evidence[0].message_id = "missing".into();
    request.records.push(invalid);
    assert!(store.extract_records(&identity, &request).await.is_err());
    assert!(
        !store
            .extraction_checkpoint(&identity, &inspect)
            .await
            .unwrap()
            .up_to_date
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.records WHERE group_id=$1")
        .bind(&identity.group_id)
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    request.records.pop();
    let extracted = store.extract_records(&identity, &request).await.unwrap();
    assert_eq!(extracted.records.len(), 1);
    let replayed = store.extract_records(&identity, &request).await.unwrap();
    assert_eq!(
        replayed.records[0].record_id,
        extracted.records[0].record_id
    );
    assert!(
        store
            .extraction_checkpoint(&identity, &inspect)
            .await
            .unwrap()
            .up_to_date
    );
    let backfill = store
        .record_capture(
            &identity,
            &policy,
            &records::capture::Request {
                backfill: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(backfill.backfill.is_none());
    let matches = store
        .record_matches(
            &identity,
            &records::matches::Request {
                scope: task.scope.clone(),
                body: candidate,
            },
            crate::redaction::Policy::ON,
        )
        .await
        .unwrap();
    assert_eq!(matches.suggestions.len(), 1);
    assert!(matches.suggestions[0].exact);
    let mut recall = records::recall::Request {
        scope: task.scope,
        query: None,
        file: None,
        include_personal: false,
        include_review: false,
        limit: None,
        byte_budget: None,
        machines: records::recall::Machines::default(),
        format: records::recall::Format::default(),
    };
    let remembered = store
        .recall_records(&identity, &recall, crate::redaction::Policy::ON)
        .await
        .unwrap();
    assert_eq!(remembered.records.len(), 1);
    assert_eq!(
        remembered.records[0].status,
        records::recall::Status::Candidate
    );
    let mut changed = message("first", 0, Role::User);
    changed.content = "changed source".into();
    changed.projection.clone_from(&changed.content);
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat(), &[changed])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert!(
        !store
            .extraction_checkpoint(&identity, &inspect)
            .await
            .unwrap()
            .up_to_date
    );
    request.operation_id = "outdated".into();
    assert!(store.extract_records(&identity, &request).await.is_err());
    assert!(
        store
            .recall_records(&identity, &recall, crate::redaction::Policy::ON)
            .await
            .unwrap()
            .records
            .is_empty()
    );
    recall.include_review = true;
    let stale = store
        .recall_records(&identity, &recall, crate::redaction::Policy::ON)
        .await
        .unwrap();
    assert_eq!(
        stale.records[0].status,
        records::recall::Status::StaleEvidence
    );
    let disabled = records::capture::Policy {
        enabled: false,
        ..policy
    };
    assert!(
        store
            .record_capture(&identity, &disabled, &capture)
            .await
            .unwrap()
            .current
            .is_none()
    );
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}
