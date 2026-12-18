use super::*;
use crate::history::analytics::tests::fixture;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn postgres_automatic_month_child_reuses_parent_admission() {
    let (store, identity) = fixture().await;
    let scope_key = "a".repeat(64);
    let instance = "b".repeat(32);
    let parent = "c".repeat(32);
    let child = "d".repeat(32);
    let explicit = "e".repeat(32);
    let month = Scope {
        scope_key: &scope_key,
        section: None,
        instance: &instance,
    };
    let summary = Scope {
        section: Some(ReportSectionKind::Summary),
        ..month
    };
    let projects = Scope {
        section: Some(ReportSectionKind::Projects),
        ..month
    };
    let topics = Scope {
        section: Some(ReportSectionKind::Topics),
        ..month
    };

    assert!(
        store
            .report_writing_reserve_section(&identity, summary, &child, &parent)
            .await
            .is_err()
    );
    assert!(
        store
            .report_writing_reserve(&identity, month, &parent)
            .await
            .unwrap()
            .started
    );
    assert!(
        store
            .report_writing_reserve(&identity, projects, &explicit)
            .await
            .unwrap()
            .started
    );
    assert!(
        store
            .report_writing_reserve(&identity, topics, &"1".repeat(32))
            .await
            .is_err()
    );
    let reserved = store
        .report_writing_reserve_section(&identity, summary, &child, &parent)
        .await
        .unwrap();
    assert!(reserved.started);
    let alias = store
        .report_writing_reserve(&identity, summary, &"2".repeat(32))
        .await
        .unwrap();
    assert!(!alias.started);
    assert_eq!(reserved.status, alias.status);
    assert!(
        store
            .report_writing_reserve_section(&identity, topics, &"3".repeat(32), &parent)
            .await
            .is_err()
    );
    store
        .report_writing_finish(&identity, summary, &child, None)
        .await
        .unwrap();
    store
        .report_writing_finish(&identity, projects, &explicit, Some("model reply failed"))
        .await
        .unwrap();
    let automatic = store
        .report_writing_reserve_section(&identity, projects, &"4".repeat(32), &parent)
        .await
        .unwrap();
    assert!(!automatic.started);
    assert!(
        matches!(automatic.status, WritingStatus::Failed { attempt, .. } if attempt == explicit)
    );
    assert!(
        store
            .report_writing_reserve_section(&identity, topics, &"3".repeat(32), &parent)
            .await
            .unwrap()
            .started
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn postgres_report_receipts_bound_paid_work_and_survive_process_restarts() {
    let (store, identity) = fixture().await;
    let peer = Identity {
        node_id: "peer".to_owned(),
        ..identity.clone()
    };
    store.admit(&peer).await.unwrap();
    let outsider = Identity {
        group_id: crate::history::token().unwrap(),
        ..peer.clone()
    };
    store.admit(&outsider).await.unwrap();
    let month = "a".repeat(64);
    let first_instance = "b".repeat(32);
    let summary = Scope {
        scope_key: &month,
        section: Some(ReportSectionKind::Summary),
        instance: &first_instance,
    };
    let topics = Scope {
        section: Some(ReportSectionKind::Topics),
        ..summary
    };
    let projects = Scope {
        section: Some(ReportSectionKind::Projects),
        ..summary
    };
    let first = "c".repeat(32);
    let alias = "d".repeat(32);
    let second = "e".repeat(32);
    let third = "f".repeat(32);
    assert_eq!(
        store
            .report_writing_status(&identity, summary)
            .await
            .unwrap(),
        WritingStatus::Idle
    );
    let (first_result, alias_result) = tokio::join!(
        store.report_writing_reserve(&identity, summary, &first),
        store.report_writing_reserve(&peer, summary, &alias),
    );
    let first_result = first_result.unwrap();
    let alias_result = alias_result.unwrap();
    assert_ne!(first_result.started, alias_result.started);
    assert_eq!(first_result.status, alias_result.status);
    let owner = if first_result.started { &first } else { &alias };
    assert!(
        store
            .report_writing_reserve(&peer, topics, owner)
            .await
            .is_err(),
        "one operation ID cannot start another section"
    );
    assert!(
        store
            .report_writing_reserve(&peer, topics, &second)
            .await
            .unwrap()
            .started
    );
    assert!(
        store
            .report_writing_reserve(&identity, projects, &third)
            .await
            .is_err()
    );
    assert_eq!(
        store
            .report_writing_status(&outsider, summary)
            .await
            .unwrap(),
        WritingStatus::Idle
    );
    store
        .report_writing_finish(&identity, summary, owner, None)
        .await
        .unwrap();
    let repeated = store
        .report_writing_reserve(&peer, summary, &alias)
        .await
        .unwrap();
    assert!(!repeated.started);
    assert!(
        matches!(&repeated.status, WritingStatus::Complete { attempt, .. } if attempt == owner)
    );
    assert_eq!(
        store
            .report_writing_attempt(&identity, summary, &alias)
            .await
            .unwrap(),
        Some(repeated.status),
    );
    assert!(
        store
            .report_writing_attempt(&outsider, summary, &alias)
            .await
            .unwrap()
            .is_none()
    );

    check_restart_fence(&store, &identity, &peer, topics, &second, &third).await;
}

async fn check_restart_fence(
    store: &HistoryStore,
    identity: &Identity,
    peer: &Identity,
    topics: Scope<'_>,
    second: &str,
    third: &str,
) {
    let restart = "1".repeat(32);
    let restarted = Scope {
        instance: &restart,
        ..topics
    };
    let abandoned = store
        .report_writing_reserve(identity, restarted, second)
        .await
        .unwrap();
    assert!(!abandoned.started);
    assert!(
        matches!(abandoned.status, WritingStatus::Failed { ref reason, .. } if reason == INTERRUPTED)
    );
    assert!(
        store
            .report_writing_reserve(identity, restarted, third)
            .await
            .unwrap()
            .started
    );
    assert!(
        store
            .report_writing_finish(peer, topics, second, None)
            .await
            .is_err()
    );
    assert!(matches!(
        store
            .report_writing_reserve(identity, restarted, second)
            .await
            .unwrap()
            .status,
        WritingStatus::Failed { .. }
    ));
    store
        .report_writing_finish(
            identity,
            restarted,
            third,
            Some("model reply failed validation"),
        )
        .await
        .unwrap();
    assert!(matches!(
        store.report_writing_status(peer, restarted).await.unwrap(),
        WritingStatus::Failed { attempt, reason, .. } if attempt == third && reason == "model reply failed validation"
    ));
}
