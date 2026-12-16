use super::*;

pub(super) async fn commits(store: &HistoryStore) {
    const GATE: i64 = 81_003;
    let mut commands = Vec::new();
    for index in 0..10 {
        let identity = Identity {
            group_id: format!("crowded-{index}"),
            node_id: "node".into(),
            generation: String::new(),
            dimensions: 384,
        };
        store.admit(&identity).await.unwrap();
        let command = stage_at(store, &identity, Some(604_800_000 * 100)).await;
        commands.push((identity, command));
    }
    let mut gate = store.pool.acquire().await.unwrap();
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(GATE)
        .execute(&mut *gate)
        .await
        .unwrap();
    sqlx::raw_sql(
        "CREATE FUNCTION mash.test_crowded_gate() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
           PERFORM pg_advisory_xact_lock_shared(81003::bigint);
           RETURN NEW;
         END $$;
         CREATE TRIGGER test_crowded_gate AFTER INSERT ON mash.chats
         FOR EACH ROW EXECUTE FUNCTION mash.test_crowded_gate()",
    )
    .execute(&store.pool)
    .await
    .unwrap();
    let mut tasks: Vec<_> = commands
        .iter()
        .cloned()
        .map(|(identity, command)| {
            let store = store.clone();
            tokio::spawn(async move { store.ingest(&identity, &command).await })
        })
        .collect();
    let synchronized = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_locks WHERE database=(
                 SELECT oid FROM pg_database WHERE datname=current_database())
                 AND locktype='advisory' AND classid=0 AND objid=81003 AND NOT granted",
            )
            .fetch_one(&store.pool)
            .await
            .unwrap();
            if waiting == 10 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    release(&mut gate, GATE).await;
    drop(gate);
    let completed = tokio::time::timeout(Duration::from_secs(30), join_all(&mut tasks)).await;
    if completed.is_err() {
        for task in &tasks {
            task.abort();
        }
        let _ = join_all(tasks).await;
    }
    sqlx::raw_sql(
        "DROP TRIGGER test_crowded_gate ON mash.chats;
         DROP FUNCTION mash.test_crowded_gate()",
    )
    .execute(&store.pool)
    .await
    .unwrap();
    synchronized.expect("all ten transactions must hold their chat writes together");
    for ((identity, command), receipt) in commands.iter().zip(completed.unwrap()) {
        let receipt = receipt.unwrap().expect("crowded cohort must finish");
        assert_eq!(receipt.history_revision, 1);
        assert_eq!(store.ingest(identity, command).await.unwrap(), receipt);
        let messages = store.chat_messages(identity, "chat").await.unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].id, "message");
        assert_eq!(messages[0].content, identity.node_id);
        assert_eq!(messages[0].created_at, Some(604_800_000 * 100));
        super::super::message_analytics::assert_projection(store, identity).await;
    }
}
