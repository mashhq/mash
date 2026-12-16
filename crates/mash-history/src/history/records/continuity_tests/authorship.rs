use super::*;

fn decision(author: records::DecidedBy) -> Body {
    Body {
        details: records::Details::Decision {
            state: records::DecisionState::Accepted,
            decided_by: author,
            alternatives: Vec::new(),
            consequences: Vec::new(),
        },
        ..body("Keep search modular")
    }
}

fn reported(id: &str) -> records::Citation {
    records::Citation {
        purpose: records::EvidenceUse::Report,
        ..citation(id)
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_agent_authorship_requires_agent_evidence_and_respects_user_decisions() {
    let (store, identity) = fixture().await;
    let agent_body = decision(records::DecidedBy::Agent);
    let mut request = create("agent", agent_body.clone());
    if let Change::Create { evidence, .. } = &mut request.change {
        *evidence = vec![reported("person")];
    }
    let error = store.mutate_record(&identity, &request).await.unwrap_err();
    assert!(error.error.message.contains("agent's own message"));
    if let Change::Create { evidence, .. } = &mut request.change {
        *evidence = vec![reported("agent")];
    }
    let agent = store.mutate_record(&identity, &request).await.unwrap();
    let person = store
        .mutate_record(
            &identity,
            &create("person", decision(records::DecidedBy::User)),
        )
        .await
        .unwrap();
    for change in [
        Change::Revise {
            scope: None,
            expected: expected(&person),
            body: agent_body.clone(),
            evidence: vec![reported("agent")],
        },
        Change::Supersede {
            scope: None,
            expected: expected(&person),
            body: agent_body,
            evidence: vec![reported("agent")],
        },
    ] {
        let error = store
            .mutate_record(
                &identity,
                &Mutation {
                    operation_id: "agent-over-person".into(),
                    change,
                },
            )
            .await
            .unwrap_err();
        assert!(error.error.message.contains("cannot replace the person"));
    }
    let successor = store
        .mutate_record(
            &identity,
            &Mutation {
                operation_id: "person-over-agent".into(),
                change: Change::Supersede {
                    scope: None,
                    expected: expected(&agent),
                    body: Body {
                        statement: "Keep search inline".into(),
                        ..decision(records::DecidedBy::User)
                    },
                    evidence: vec![citation("later")],
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(successor.related.unwrap().id, agent.record_id);
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_notes_and_session_citations_require_current_user_evidence() {
    let (store, identity) = fixture().await;
    let mut candidate = body("A requested note");
    candidate.review = records::Review::Candidate;
    assert!(
        store
            .mutate_record(&identity, &create("note", candidate))
            .await
            .is_err()
    );
    let mut request = create("note", body("A requested note"));
    if let Change::Create { evidence, .. } = &mut request.change {
        *evidence = vec![citation("agent")];
    }
    assert!(store.mutate_record(&identity, &request).await.is_err());
    let mut transaction = store.write(&identity).await.unwrap();
    sqlx::query(
        "UPDATE mash.chats SET source_session='native-session' WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    if let Change::Create { evidence, .. } = &mut request.change {
        *evidence = vec![records::Citation {
            message_id: String::new(),
            session_id: Some("native-session".into()),
            quote: "content".into(),
            ..citation("later")
        }];
    }
    assert_eq!(
        request.change.cited_sessions(),
        std::collections::BTreeSet::from(["native-session"])
    );
    let saved = store.mutate_record(&identity, &request).await.unwrap();
    let record = store
        .get_record(
            &identity,
            &records::Get {
                id: saved.record_id,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(record.revisions[0].evidence[0].message_id, "later");
    assert!(record.revisions[0].evidence_current);
    request.operation_id = "both-identities".into();
    if let Change::Create { evidence, .. } = &mut request.change {
        evidence[0].message_id = "person".into();
    }
    assert!(store.mutate_record(&identity, &request).await.is_err());
    store.retire(&identity).await.unwrap();
}
