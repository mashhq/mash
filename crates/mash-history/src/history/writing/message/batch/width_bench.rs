use super::{Batch, TARGET_BYTES};
use crate::history::{
    HistoryStore, tests, token,
    writing::{self, message::PreparedMessage},
};
use crate::{role::Role, shared::server::Identity};
use std::time::Instant;

const MESSAGES: i64 = 4096;

#[tokio::test]
#[ignore = "manual timing on disposable PostgreSQL"]
async fn benchmark_canonical_message_insert_widths() {
    let store = HistoryStore::for_test().await.unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "batch".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let chat = tests::chat();
    let records: Vec<_> = (0..MESSAGES)
        .map(|ordinal| {
            let mut row = tests::message(&format!("message-{ordinal}"), ordinal, Role::User);
            row.content = format!(
                "fixture message {ordinal} {}",
                "The invoice is reconciled. ".repeat(24)
            );
            row.projection.clone_from(&row.content);
            let prepared = PreparedMessage::new(&chat.id, false, &row).unwrap();
            let input = writing::message::input(false, &row).unwrap();
            (row, prepared, input)
        })
        .collect();
    let cases = [32, 64, 128, 256, 512, 1024, 2048];
    let mut reversed = cases;
    reversed.reverse();
    for (run, widths) in [cases, reversed].into_iter().enumerate() {
        for width in widths {
            let mut connection = store.write_bulk(&identity).await.unwrap();
            writing::begin_chat(&mut connection, &identity, &chat)
                .await
                .unwrap()
                .unwrap();
            let bytes = if width <= 512 {
                TARGET_BYTES
            } else {
                8 * 1024 * 1024
            };
            let mut batch = Batch {
                limits: Some((width, bytes)),
                ..Default::default()
            };
            let start = Instant::now();
            for (record, prepared, input) in &records {
                batch
                    .insert(&mut connection, &identity, &prepared.row(record), input)
                    .await
                    .unwrap();
            }
            batch.flush(&mut connection).await.unwrap();
            println!(
                "canonical_sweep run={run} width={width} bytes={bytes} ms={:.2}",
                start.elapsed().as_secs_f64() * 1000.0
            );
            let rows: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM mash.message_payloads WHERE group_id=$1 AND node_id=$2",
            )
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&mut *connection)
            .await
            .unwrap();
            assert_eq!(rows, MESSAGES);
            connection.rollback().await.unwrap();
        }
    }
}
