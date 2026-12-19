//! SDK-produced files across ingestion, search, replacement and forgetting.
use super::*;
use mash_app::shared::protocol;
use std::{fs, io::Write, time::Instant};

#[cfg(unix)]
mod migration;

const SNAPSHOT: &str = include_str!("../../../../../connector-sdk/tests/fixtures/snapshot.json");
const LOG: &str = include_str!("../../../../../connector-sdk/tests/fixtures/append.jsonl");

fn write(root: &Path, exporter: &str, file: &str, body: &str) -> std::path::PathBuf {
    let folder = root.join(exporter);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(file);
    fs::write(
        &path,
        body.replace(
            "\"exporter\":\"reference\"",
            &format!("\"exporter\":\"{exporter}\""),
        ),
    )
    .unwrap();
    path
}

async fn search(fixture: &Fixture, query: &str, exporter: &str) -> protocol::Candidates {
    fixture
        .service
        .store
        .search(
            &fixture.service.identity,
            protocol::Search {
                match_mode: mash_app::views::matching::Mode::Strict,
                vector_policy: None,
                intent: mash_app::views::exact::Intent::ExactMention,
                unit: mash_app::search_results::SearchUnit::Messages,
                query: query.into(),
                generation: mash_app::views::retrieval::default_generation(),
                vector: Vec::new(),
                provider: None,
                days: None,
                exclude_self: false,
                filter: Some(mash_app::search_filter::Filter::Exporter(vec![
                    exporter.into(),
                ])),
            },
        )
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
#[expect(
    clippy::too_many_lines,
    reason = "one replacement and forgetting journey across two exporter namespaces"
)]
async fn native_postgres_custom_sdk_snapshots_preserve_namespaces_coverage_tools_and_tombstones() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("inbox");
    let first = write(&root, "reference", "snapshot.json", SNAPSHOT);
    write(&root, "other", "snapshot.json", SNAPSHOT);
    let fixture = Fixture::new(dir.path(), Provider::Custom, &root).await;
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 2);
    let rows = fixture.rows().await;
    assert_eq!(rows.len(), 8);
    let prompt = rows
        .iter()
        .find(|row| row.chat_id == "custom:reference:shared" && row.content == "Hello")
        .unwrap();
    let reply = rows
        .iter()
        .find(|row| row.chat_id == prompt.chat_id && row.content == "Reply")
        .unwrap();
    assert_eq!(
        reply.context,
        mash_model::message_context::MessageContext::Parent {
            id: prompt.id.clone()
        }
    );
    let result = fixture
        .service
        .store
        .history()
        .analyze(
            &fixture.service.identity,
            std::slice::from_ref(&fixture.service.identity.node_id),
            &mash_app::analytics::Query {
                nodes: None,
                selection: Some(mash_app::analytics::QueryScope {
                    exporters: Some(vec!["reference".into()]),
                    ..Default::default()
                }),
                sql: "SELECT count(*) AS messages FROM messages".into(),
                parameters: BTreeMap::new(),
                limits: mash_app::analytics::Limits::default(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        result.rows,
        vec![vec![mash_app::analytics::Scalar::Integer(4)]]
    );
    let grouped = fixture.service.store.history().analyze(&fixture.service.identity,
        std::slice::from_ref(&fixture.service.identity.node_id), &mash_app::analytics::Query {
            nodes: None, selection: None,
            sql: "SELECT CASE WHEN c.agent='custom' THEN concat('custom:',split_part(c.id,':',2)) ELSE c.agent END AS agent,count(*) FROM chats c GROUP BY 1 ORDER BY 1".into(),
            parameters: BTreeMap::new(), limits: mash_app::analytics::Limits::default(),
        }).await.unwrap();
    assert_eq!(
        grouped.rows,
        vec![
            vec![
                mash_app::analytics::Scalar::Text("custom:other".into()),
                mash_app::analytics::Scalar::Integer(1)
            ],
            vec![
                mash_app::analytics::Scalar::Text("custom:reference".into()),
                mash_app::analytics::Scalar::Integer(1)
            ],
        ]
    );
    assert_eq!(
        rows.iter()
            .map(|row| &row.id)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        8
    );
    assert_eq!(
        search(&fixture, "Hello", "reference").await.lexical.len(),
        1
    );
    assert!(
        search(&fixture, "needle", "reference")
            .await
            .lexical
            .is_empty()
    );
    assert!(
        rows.iter()
            .any(|row| row.content == "tool-only needle" && row.projection.is_empty())
    );

    // A failed/truncated export cannot replace the last acknowledged history.
    fs::write(&first, SNAPSHOT.replace("\"complete\"", "\"incomplete\"")).unwrap();
    fixture.index().await.unwrap();
    assert_eq!(
        fixture.snapshot().await,
        serde_json::to_string(&rows).unwrap()
    );
    let reports = mash_protocol::delivery::inbox::inspect(&dir.path().join("ingestion")).unwrap();
    assert_eq!(
        reports
            .iter()
            .find(|r| r.exporter == "reference")
            .unwrap()
            .rejected,
        1
    );
    assert_eq!(
        reports
            .iter()
            .find(|r| r.exporter == "other")
            .unwrap()
            .rejected,
        0
    );

    fs::write(&first, SNAPSHOT.replace("Hello", "Amendedjasper")).unwrap();
    fixture.index().await.unwrap();
    let amended = fixture.rows().await;
    assert_eq!(
        amended.iter().map(|row| &row.id).collect::<Vec<_>>(),
        rows.iter().map(|row| &row.id).collect::<Vec<_>>()
    );
    assert!(
        search(&fixture, "Hello", "reference")
            .await
            .lexical
            .is_empty()
    );
    assert_eq!(search(&fixture, "Hello", "other").await.lexical.len(), 1);
    assert_eq!(
        search(&fixture, "Amendedjasper", "reference")
            .await
            .lexical
            .len(),
        1
    );

    let page = fixture
        .service
        .store
        .list_chats(
            &fixture.service.identity,
            mash_app::chat_catalog::Request {
                exporter: vec!["reference".into()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(page.chats.len(), 1);
    assert_eq!(page.chats[0].chat_id, "custom:reference:shared");
    fixture
        .service
        .store
        .forget(
            &fixture.service.identity,
            protocol::Forget {
                id: "custom:reference:shared".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    // A later source write cannot resurrect the forgotten namespace.
    fs::write(&first, SNAPSHOT.replace("Hello", "Resurrectionjasper")).unwrap();
    fixture.index().await.unwrap();
    assert_eq!(fixture.rows().await.len(), 4);
    assert!(
        search(&fixture, "Resurrectionjasper", "reference")
            .await
            .lexical
            .is_empty()
    );
    fs::remove_file(root.join("other/snapshot.json")).unwrap();
    fixture.index().await.unwrap();
    assert!(fixture.rows().await.is_empty());
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_custom_sdk_append_is_searchable_only_after_commit_and_checks_protocols() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("inbox");
    let path = write(&root, "reference", "append.jsonl", LOG);
    let fixture = Fixture::new(dir.path(), Provider::Custom, &root).await;
    let started = Instant::now();
    fixture.index().await.unwrap();
    assert_eq!(
        search(&fixture, "Hello", "reference").await.lexical.len(),
        1
    );
    let whole_ms = started.elapsed().as_millis();
    let initial = fixture.rows().await;
    let record = "{\"kind\":\"message\",\"message\":{\"id\":\"next\",\"ordinal\":4,\"context\":{\"kind\":\"parent\",\"id\":\"two\"},\"role\":\"user\",\"content\":\"Tailjasper\",\"dialogue_text\":null,\"created_at\":null,\"tools\":{}}}\n";
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(record.as_bytes()).unwrap();
    file.sync_all().unwrap();
    fixture.index().await.unwrap();
    assert_eq!(
        fixture.snapshot().await,
        serde_json::to_string(&initial).unwrap()
    );
    let started = Instant::now();
    file.write_all(b"{\"kind\":\"commit\",\"messages\":5}\n")
        .unwrap();
    file.sync_all().unwrap();
    fixture.index().await.unwrap();
    assert_eq!(
        search(&fixture, "Tailjasper", "reference")
            .await
            .lexical
            .len(),
        1
    );
    let tail_ms = started.elapsed().as_millis();
    assert_eq!(fixture.rows().await.len(), 5);
    println!(
        "custom SDK: snapshot/log={} bytes, {} ms to searchable; append={} bytes, {} ms to searchable",
        LOG.len(),
        whole_ms,
        record.len() + b"{\"kind\":\"commit\",\"messages\":5}\n".len(),
        tail_ms
    );

    super::custom_window::verify(&fixture, &path).await;
    fixture.cleanup().await;
}
