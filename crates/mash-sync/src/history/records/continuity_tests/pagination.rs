use super::*;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_revision_cursor_survives_concurrent_new_revision() {
    let (store, identity) = fixture().await;
    let mut receipt = store
        .mutate_record(&identity, &create("initial", body("choice")))
        .await
        .unwrap();
    for index in 0..10 {
        receipt = revise(&store, &identity, &receipt, &format!("revision-{index}")).await;
    }
    let mut request = records::Get {
        id: receipt.record_id.clone(),
        history: true,
        limit: Some(3),
        ..Default::default()
    };
    let first = store.get_record(&identity, &request).await.unwrap();
    let mut seen: Vec<_> = first.revisions.iter().map(|row| row.revision).collect();
    assert_eq!(seen, [11, 10, 9]);
    request.before_revision = first.next_before_revision;
    revise(&store, &identity, &receipt, "arrived-during-pagination").await;
    loop {
        let page = store.get_record(&identity, &request).await.unwrap();
        seen.extend(page.revisions.iter().map(|row| row.revision));
        request.before_revision = page.next_before_revision;
        if request.before_revision.is_none() {
            break;
        }
    }
    assert_eq!(seen, (1..=11).rev().collect::<Vec<_>>());
    request.history = false;
    assert!(store.get_record(&identity, &request).await.is_err());
    request.history = true;
    request.before_revision = Some(0);
    assert!(store.get_record(&identity, &request).await.is_err());
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_links_page_without_losing_relationships() {
    let (store, identity) = fixture().await;
    let receipt = store
        .mutate_record(&identity, &create("initial", body("choice")))
        .await
        .unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    sqlx::query("INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,display_scope,revision)
        SELECT group_id,node_id,'target-'||lpad(n::text,3,'0'),owner,kind,scope,display_scope,revision
        FROM mash.records CROSS JOIN generate_series(0,129) n WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&receipt.record_id)
        .execute(&mut *transaction).await.unwrap();
    sqlx::query(
        "INSERT INTO mash.record_links(group_id,node_id,source_id,target_id,relation)
        SELECT $1,$2,$3,'target-'||lpad(n::text,3,'0'),'supports' FROM generate_series(0,129) n",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(&receipt.record_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let mut request = records::Get {
        id: receipt.record_id,
        ..Default::default()
    };
    let first = store.get_record(&identity, &request).await.unwrap();
    assert_eq!(first.links.len(), 128);
    request.link_offset = first.next_link_offset.unwrap();
    let next = store.get_record(&identity, &request).await.unwrap();
    assert_eq!(next.links.len(), 2);
    assert_eq!(next.next_link_offset, None);
    assert_eq!(first.links[127].target_id, "target-127");
    assert_eq!(next.links[0].target_id, "target-128");
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_history_byte_cap_keeps_a_complete_continuation() {
    let (store, identity) = fixture().await;
    let mut receipt = store
        .mutate_record(&identity, &create("initial", body("choice")))
        .await
        .unwrap();
    for index in 0..9 {
        receipt = revise(&store, &identity, &receipt, &format!("revision-{index}")).await;
    }
    let mut transaction = store.write(&identity).await.unwrap();
    sqlx::query("DELETE FROM mash.record_evidence WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&mut *transaction)
        .await
        .unwrap();
    sqlx::query("INSERT INTO mash.record_evidence(group_id,node_id,record_id,revision,position,chat_id,message_id,fingerprint,quote,display_quote,purpose,source_role)
        SELECT group_id,node_id,record_id,revision,n,'chat','missing-'||n,repeat('a',64),convert_to(repeat('x',8192),'UTF8'),repeat('x',8192),'context','user'
        FROM mash.record_revisions CROSS JOIN generate_series(0,255) n WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).execute(&mut *transaction).await.unwrap();
    transaction.commit().await.unwrap();
    let request = records::Get {
        id: receipt.record_id,
        history: true,
        limit: Some(20),
        ..Default::default()
    };
    let page = store.get_record(&identity, &request).await.unwrap();
    assert!(records::encode(&page).unwrap().len() <= 16 * 1024 * 1024);
    assert!(page.revisions.len() < 10);
    assert!(page.next_before_revision.is_some());
    let next = store
        .get_record(
            &identity,
            &records::Get {
                before_revision: page.next_before_revision,
                ..request
            },
        )
        .await
        .unwrap();
    assert_eq!(page.revisions.len() + next.revisions.len(), 10);
    assert_eq!(next.next_before_revision, None);
    listing_bytes(&store, &identity).await;
    store.retire(&identity).await.unwrap();
}

async fn listing_bytes(store: &HistoryStore, identity: &Identity) {
    let mut transaction = store.write(identity).await.unwrap();
    sqlx::query(
        "INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,display_scope,revision)
        SELECT group_id,node_id,'copy-'||n,owner,kind,scope,display_scope,revision
        FROM mash.records CROSS JOIN generate_series(0,14) n WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query("INSERT INTO mash.record_revisions(group_id,node_id,record_id,revision,body,display_body,recorded_at,statement_lower,analytical_nul)
        SELECT group_id,node_id,'copy-'||n,revision,body,display_body,recorded_at,statement_lower,analytical_nul
        FROM mash.record_revisions CROSS JOIN generate_series(0,14) n WHERE group_id=$1 AND node_id=$2 AND revision=10")
        .bind(&identity.group_id).bind(&identity.node_id).execute(&mut *transaction).await.unwrap();
    sqlx::query("INSERT INTO mash.record_evidence(group_id,node_id,record_id,revision,position,chat_id,message_id,fingerprint,quote,display_quote,purpose,source_role)
        SELECT group_id,node_id,'copy-'||n,revision,position,chat_id,message_id,fingerprint,quote,display_quote,purpose,source_role
        FROM mash.record_evidence CROSS JOIN generate_series(0,14) n WHERE group_id=$1 AND node_id=$2 AND revision=10")
        .bind(&identity.group_id).bind(&identity.node_id).execute(&mut *transaction).await.unwrap();
    transaction.commit().await.unwrap();
    let mut request = records::List {
        include_inactive: true,
        limit: Some(100),
        ..Default::default()
    };
    let first = store.list_records(identity, &request).await.unwrap();
    assert!(records::encode(&first).unwrap().len() <= 32 * 1024 * 1024);
    assert!(first.records.len() < 16);
    request.offset = first.next_offset.unwrap();
    let next = store.list_records(identity, &request).await.unwrap();
    let ids: std::collections::BTreeSet<_> = first
        .records
        .iter()
        .chain(&next.records)
        .map(|row| row.id.clone())
        .collect();
    assert_eq!(ids.len(), 16);
    assert_eq!(next.next_offset, None);
}
