//! An import writes every chat of the archive in one transaction, so its
//! statements run under the bulk limit, not the pool's 30 seconds.
use super::{clean, fixture, populate};
use crate::{history::tests::limits, shared::protocol::archive as protocol};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_import_writes_chats_under_the_bulk_statement_limit() {
    let (store, source, target, dir) = fixture().await;
    populate(&store, &source).await;
    let path = dir.path().join("history.ndjson");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    limits::watch(&store, &target.group_id).await;
    let request = protocol::Import {
        operation_id: "restore".into(),
        digest: manifest.digest,
    };
    let receipt = store
        .import_archive(&target, &request, &path)
        .await
        .unwrap();
    assert_eq!(receipt.chats, 1);
    assert_eq!(
        limits::limits(&store, &target.group_id, &target.node_id, "INSERT").await,
        limits::bulk()
    );
    clean(&store, &source).await;
}
