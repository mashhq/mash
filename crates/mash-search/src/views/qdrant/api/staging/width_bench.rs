use super::{Client, Point, StagingBatch};
use crate::views::qdrant::{Document, MemoryPolicy, SearchUnit, document_id, tokens};
use serde::Deserialize;
use std::time::Instant;

const POINTS: usize = 8192;

fn document(index: usize) -> Point<Document> {
    let anchor = format!("message-{index}");
    let text = format!(
        "chat {} message {index} {}",
        index / 4096,
        "Reconcile the import report with the edited record and verify the resulting invoice. "
            .repeat(8)
    );
    Point {
        id: document_id("batch-fixture", &anchor),
        vector: Default::default(),
        payload: Document {
            node_id: "batch-fixture".into(),
            provider: crate::provider::Provider::Codex,
            exporter: None,
            role: crate::role::Role::User,
            chat_id: format!("chat-{}", index / 4096),
            project: None,
            repository: None,
            created_at: Some(1_820_000_000_000),
            tokens: tokens(&text),
            unit: SearchUnit {
                anchor,
                content: Some(text.clone()),
                text,
                sequence: (index % 4096) as i64,
                title: None,
                enrichment: None,
                chat_created_at: None,
                chat_updated_at: None,
                generation: None,
            },
            vector: None,
            embedding_fingerprint: None,
        },
    }
}

#[derive(Deserialize)]
struct Count {
    count: usize,
}

#[tokio::test]
#[ignore = "manual timing on disposable Qdrant"]
async fn benchmark_search_publication_batch_widths() {
    let http = std::env::var("MASH_TEST_QDRANT_URL").unwrap();
    let grpc = std::env::var("MASH_TEST_QDRANT_GRPC_URL").unwrap();
    let client = Client::new(&http, None, 64 * 1024 * 1024)
        .unwrap()
        .with_mutations(&grpc, None)
        .unwrap();
    let cases = [512, 1024, 2048, 4096, 8192];
    let mut reversed = cases;
    reversed.reverse();
    let suffix = getrandom::u64().unwrap();
    for (run, widths) in [cases, reversed].into_iter().enumerate() {
        for width in widths {
            let name = format!("mash_batch_bench_{suffix:016x}_{run}_{width}");
            client
                .initialize(&name, Some(384), MemoryPolicy::default())
                .await
                .unwrap();
            let bytes = (2 * 1024 * 1024 * (width / 512)).min(28 * 1024 * 1024);
            let mut batch = StagingBatch {
                limits: Some((width, bytes)),
                ..StagingBatch::default()
            };
            let points = (0..POINTS).map(document).collect::<Vec<_>>();
            let start = Instant::now();
            for point in points {
                batch.push(&client, &name, point).await.unwrap();
            }
            batch.flush(&client, &name).await.unwrap();
            let elapsed = start.elapsed();
            let count: Count = client
                .call(
                    reqwest::Method::POST,
                    &format!("collections/{name}/points/count"),
                    Some(&serde_json::json!({"exact": true})),
                )
                .await
                .unwrap();
            assert_eq!(count.count, POINTS);
            let last = client
                .retrieve::<Document>(&name, &[document_id("batch-fixture", "message-8191")])
                .await
                .unwrap();
            assert_eq!(last[0].payload.unit.anchor, "message-8191");
            client.delete_collection(&name).await.unwrap();
            println!(
                "qdrant_sweep run={run} width={width} bytes={bytes} ms={:.2}",
                elapsed.as_secs_f64() * 1000.0
            );
        }
    }
}
