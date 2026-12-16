//! SQL and Rust see the same projects through writes, decisions and recovery.
use super::*;
use crate::history::analytics::{Query, QueryScope, REFLECTION_FINGERPRINT, Scalar};
use proptest::prelude::*;

pub(super) fn query(sql: &str) -> Query {
    Query {
        nodes: None,
        selection: None,
        sql: sql.into(),
        parameters: std::collections::BTreeMap::new(),
        limits: crate::history::analytics::Limits::default(),
    }
}

pub(super) async fn fixture() -> (HistoryStore, Identity) {
    let store = HistoryStore::open_with_analytics(
        &std::env::var("MASH_TEST_POSTGRES_URL").unwrap(),
        &std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap(),
    )
    .await
    .unwrap();
    let identity = machine(&store, &crate::history::token().unwrap(), "node").await;
    (store, identity)
}

pub(super) async fn read(store: &HistoryStore, identity: &Identity, sql: &str) -> Vec<Vec<Scalar>> {
    store
        .analyze(
            identity,
            std::slice::from_ref(&identity.node_id),
            &query(sql),
        )
        .await
        .unwrap()
        .rows
}

pub(super) async fn key(store: &HistoryStore, identity: &Identity, raw: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT project_key FROM mash.project_lookup WHERE group_id=$1 AND node_id=$2 AND value=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(raw.as_bytes())
    .fetch_optional(&store.pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_project_lookup_writes_aliases_names_backfill_and_versions() {
    let (store, identity) = fixture().await;
    ran(&store, &identity, "old", 1000, Some(CHECKOUT), Some(KOJAH)).await;
    assert_eq!(
        key(&store, &identity, KOJAH).await.as_deref(),
        Some("github.com/kojah/mash")
    );
    ran(&store, &identity, "new", 2000, Some(CHECKOUT), Some(MASHHQ)).await;
    assert_eq!(
        key(&store, &identity, KOJAH).await.as_deref(),
        Some("github.com/mashhq/mash")
    );
    store
        .change_project(
            &identity,
            &Change::Describe {
                project: address(MASHHQ),
                name: Some("Agent history".into()),
                colour: None,
                icon: None,
            },
        )
        .await
        .unwrap();
    let grouped = read(
        &store,
        &identity,
        "SELECT project_key,project_name,count(*) FROM chats GROUP BY project_key,project_name",
    )
    .await;
    assert_eq!(
        grouped,
        vec![vec![
            Scalar::Text("github.com/mashhq/mash".into()),
            Scalar::Text("Agent history".into()),
            Scalar::Integer(2)
        ]]
    );
    store
        .change_project(
            &identity,
            &Change::Detach {
                identifier: address(KOJAH),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        key(&store, &identity, KOJAH).await.as_deref(),
        Some("github.com/kojah/mash")
    );
    store
        .change_project(
            &identity,
            &Change::Join {
                identifier: address(KOJAH),
                project: address(MASHHQ),
            },
        )
        .await
        .unwrap();
    // Both missing rows after an upgrade and an old normalization version
    // are repaired before startup serves requests.
    sqlx::query("DELETE FROM mash.project_lookup WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    store.detect_renames().await.unwrap();
    assert_eq!(
        read(
            &store,
            &identity,
            "SELECT project_key,project_name,count(*) FROM chats GROUP BY project_key,project_name"
        )
        .await,
        grouped
    );
    sqlx::query(
        "UPDATE mash.project_lookup SET version=0,project_key='old-normalizer' WHERE group_id=$1",
    )
    .bind(&identity.group_id)
    .execute(&store.pool)
    .await
    .unwrap();
    store.detect_renames().await.unwrap();
    assert_eq!(
        key(&store, &identity, KOJAH).await.as_deref(),
        Some("github.com/mashhq/mash")
    );
    let versions: Vec<i32> =
        sqlx::query_scalar("SELECT DISTINCT version FROM mash.project_lookup WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_all(&store.pool)
            .await
            .unwrap();
    assert_eq!(versions, [super::super::lookup::VERSION]);
    store.retire(&identity).await.unwrap();
    assert_eq!(key(&store, &identity, KOJAH).await, None);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_project_lookup_folders_records_moves_and_forgets() {
    let (store, identity) = fixture().await;
    let old = Identifier::Folder {
        node_id: identity.node_id.clone(),
        path: "/old".into(),
    };
    ran(&store, &identity, "chat", 1000, Some("/old"), None).await;
    save(
        &store,
        &identity,
        "chat",
        Scope::LocalProject {
            path: "/old".into(),
        },
        "Keep this note",
    )
    .await;
    store
        .change_project(
            &identity,
            &Change::Join {
                identifier: old.clone(),
                project: address(MASHHQ),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        read(&store, &identity, "SELECT project_key FROM memory_records").await,
        vec![vec![Scalar::Text("github.com/mashhq/mash".into())]]
    );
    store
        .change_project(&identity, &Change::Detach { identifier: old })
        .await
        .unwrap();
    assert_eq!(
        key(&store, &identity, "/old").await.as_deref(),
        Some("node:/old")
    );
    let mut request = records::moving::Request {
        from: Some(Scope::LocalProject {
            path: "/old".into(),
        }),
        to: repository("https://github.com/other/place.git"),
        ids: Vec::new(),
        kind: None,
        after: None,
        before: None,
        confirm: None,
    };
    let preview = store.move_records(&identity, &request).await.unwrap();
    request.confirm = Some(preview.revision);
    store.move_records(&identity, &request).await.unwrap();
    assert_eq!(
        read(&store, &identity, "SELECT project_key FROM memory_records").await,
        vec![vec![Scalar::Text("github.com/other/place".into())]]
    );
    let id = &preview.records[0].id;
    let revision: i64 =
        sqlx::query_scalar("SELECT revision FROM mash.records WHERE group_id=$1 AND id=$2")
            .bind(&identity.group_id)
            .bind(id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    store
        .mutate_record(
            &identity,
            &Mutation {
                operation_id: "forget".into(),
                change: records::Change::Forget {
                    expected: records::Expected {
                        id: id.clone(),
                        revision,
                    },
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(
        key(&store, &identity, "https://github.com/other/place.git").await,
        None
    );
    store.retire(&identity).await.unwrap();
}

async fn fingerprint(
    store: &HistoryStore,
    identity: &Identity,
    start: i64,
    end: i64,
) -> Vec<Vec<Scalar>> {
    let mut request = query(REFLECTION_FINGERPRINT);
    request.selection = Some(QueryScope {
        start: Some(start),
        end: Some(end),
        ..Default::default()
    });
    store
        .analyze(identity, std::slice::from_ref(&identity.node_id), &request)
        .await
        .unwrap()
        .rows
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_project_lookup_alias_stales_only_the_period_that_uses_it() {
    let (store, identity) = fixture().await;
    ran(&store, &identity, "chat", 1000, Some("/a"), Some(KOJAH)).await;
    ran(
        &store,
        &identity,
        "other",
        3000,
        Some("/b"),
        Some("other/unrelated"),
    )
    .await;
    // Helpers give messages fixed timestamps; assign each period explicitly.
    let mut connection = store.pool.acquire().await.unwrap();
    sqlx::query("UPDATE mash.messages SET created_at=CASE WHEN chat_id='chat' THEN 1000 ELSE 3000 END WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&mut *connection)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE mash.message_analytics SET created_at=CASE WHEN chat_id='chat' THEN 1000 ELSE 3000 END,partition_key=CASE WHEN chat_id='chat' THEN 1000 ELSE 3000 END WHERE group_id=$1",
    )
    .bind(&identity.group_id)
    .execute(&mut *connection)
    .await
    .unwrap();
    drop(connection);
    let used = fingerprint(&store, &identity, 0, 2000).await;
    let other = fingerprint(&store, &identity, 2000, 4000).await;
    store
        .change_project(
            &identity,
            &Change::Join {
                identifier: address(KOJAH),
                project: address(MASHHQ),
            },
        )
        .await
        .unwrap();
    assert_ne!(fingerprint(&store, &identity, 0, 2000).await, used);
    assert_eq!(fingerprint(&store, &identity, 2000, 4000).await, other);
    store
        .change_project(
            &identity,
            &Change::Describe {
                project: address("unused/unrelated"),
                name: Some("Unrelated".into()),
                colour: None,
                icon: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(fingerprint(&store, &identity, 2000, 4000).await, other);
    store.retire(&identity).await.unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(8))]
    #[test]
    #[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
    fn postgres_project_lookup_views_equal_rust_resolution(places in prop::collection::vec((0..5usize, any::<bool>(), any::<bool>()), 1..16)) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let (store, identity) = fixture().await;
            let addresses = [Some("git@github.com:Owner/Repo.git"), Some("https://github.com/owner/repo"), Some("file:///local"), None, Some("other/repo")];
            let mut expected = Vec::new();
            for (index, (address, windows, main)) in places.into_iter().enumerate() {
                let id = format!("chat-{index:02}");
                let folder = if windows { "C:\\Work\\Repo" } else { "/work/repo" };
                let main = main.then_some("/main");
                ran(&store, &identity, &id, 1000, Some(folder), addresses[address]).await;
                sqlx::query("UPDATE mash.chats SET main_project=$3 WHERE group_id=$1 AND id=$2")
                    .bind(&identity.group_id).bind(&id).bind(main.map(str::as_bytes)).execute(&store.pool).await.unwrap();
                expected.push((id, crate::projects::chats::of_chat(&identity.node_id, Some(folder), main, addresses[address])));
            }
            store.change_project(&identity, &Change::Join { identifier: super::address("owner/repo"), project: super::address("unified/project") }).await.unwrap();
            let resolver = store.project_resolver(&identity.group_id).await.unwrap();
            let expected: Vec<Vec<Scalar>> = expected.into_iter().map(|(id, key)| {
                let project = key.map(|key| resolver.reference(&key));
                vec![Scalar::Text(id),project.as_ref().map_or(Scalar::Null, |p| Scalar::Text(p.key.clone())),project.map_or(Scalar::Null, |p| Scalar::Text(p.name))]
            }).collect();
            assert_eq!(read(&store, &identity, "SELECT id,project_key,project_name FROM chats ORDER BY id").await, expected);
            store.retire(&identity).await.unwrap();
        });
    }
}
