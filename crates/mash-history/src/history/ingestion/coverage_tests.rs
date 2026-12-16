use super::{tests::*, *};
use crate::provider::Provider;
use mash_ingest::{
    certificate::Completeness,
    ingestion::{Command, Selection, Source, Stamp},
};

struct Fixture {
    store: HistoryStore,
    identity: Identity,
    sequence: u64,
}

impl Fixture {
    async fn new() -> Self {
        let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
            .await
            .unwrap();
        let identity = Identity {
            group_id: crate::history::token().unwrap(),
            node_id: "coverage".into(),
            generation: String::new(),
            dimensions: 384,
        };
        store.admit(&identity).await.unwrap();
        Self {
            store,
            identity,
            sequence: 0,
        }
    }

    async fn apply(&mut self, command: Command) {
        self.sequence += 1;
        self.store
            .ingest(&self.identity, &upload(self.sequence, command))
            .await
            .unwrap();
    }

    async fn coverage(&self, completeness: Completeness, rejected: u64) {
        let certificate = self
            .store
            .head(&self.identity)
            .await
            .unwrap()
            .unwrap()
            .source_coverage
            .unwrap();
        assert_eq!(certificate.completeness, completeness);
        assert_eq!(certificate.rejected_sources, rejected);
    }

    async fn finish(&mut self, scan: &str, complete: bool) {
        self.apply(Command::FinishScan {
            scan: scan.into(),
            complete,
        })
        .await;
    }

    async fn reject(&mut self, scan: &str) {
        self.apply(Command::RejectSource {
            scan: scan.into(),
            source: Source {
                provider: Provider::Codex,
                key: "a".repeat(64),
            },
            stamp: Stamp {
                size_bytes: 10,
                modified_ns: 100,
                fingerprint: "source".into(),
                interpretation_version: mash_ingest::certificate::interpretation_version(
                    Provider::Codex,
                ),
            },
        })
        .await;
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_rejected_source_requires_repair_or_complete_in_range_absence() {
    let mut fixture = Fixture::new().await;
    fixture.apply(start("failed")).await;
    fixture.reject("failed").await;
    fixture.finish("failed", false).await;
    fixture.coverage(Completeness::Incomplete, 1).await;

    let mut unrelated = start("claude");
    let Command::StartScan { provider, .. } = &mut unrelated else {
        unreachable!()
    };
    *provider = Provider::ClaudeCode;
    fixture.apply(unrelated).await;
    fixture.finish("claude", true).await;
    fixture.coverage(Completeness::Incomplete, 1).await;

    let mut recent = start("recent");
    let Command::StartScan {
        cutoff_modified_ns, ..
    } = &mut recent
    else {
        unreachable!()
    };
    *cutoff_modified_ns = Some(200);
    fixture.apply(recent).await;
    fixture.finish("recent", true).await;
    fixture.coverage(Completeness::Incomplete, 1).await;

    fixture.apply(start("repair")).await;
    fixture.apply(begin("repair", "attempt")).await;
    fixture
        .apply(Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![message("repaired")],
        })
        .await;
    fixture.coverage(Completeness::Pending, 1).await;
    fixture
        .apply(Command::CommitSource {
            attempt: "attempt".into(),
            messages: 1,
        })
        .await;
    fixture.finish("repair", true).await;
    fixture.coverage(Completeness::Complete, 0).await;
    assert_eq!(
        fixture
            .store
            .counts(&fixture.identity)
            .await
            .unwrap()
            .messages,
        1
    );

    fixture.apply(start("rejected-again")).await;
    fixture.reject("rejected-again").await;
    fixture.finish("rejected-again", false).await;
    fixture.coverage(Completeness::Incomplete, 1).await;
    assert_eq!(
        fixture
            .store
            .counts(&fixture.identity)
            .await
            .unwrap()
            .messages,
        1
    );

    fixture.apply(start("partial-discovery")).await;
    fixture.finish("partial-discovery", false).await;
    fixture.coverage(Completeness::Incomplete, 1).await;
    let mut builtin = start("builtin-discovery");
    let Command::StartScan { authoritative, .. } = &mut builtin else {
        unreachable!()
    };
    *authoritative = false;
    fixture.apply(builtin).await;
    fixture.finish("builtin-discovery", true).await;
    fixture.coverage(Completeness::Incomplete, 1).await;
    fixture.apply(start("deleted")).await;
    fixture.finish("deleted", true).await;
    fixture.coverage(Completeness::Complete, 0).await;
    assert_eq!(
        fixture
            .store
            .counts(&fixture.identity)
            .await
            .unwrap()
            .messages,
        0
    );
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&fixture.identity.group_id)
        .execute(&fixture.store.pool)
        .await
        .unwrap();
}

/// A scan reading `selection`, as `mash index --since-days` or a memory
/// save's pass over its session starts one.
fn narrow(scan: &str, selection: Selection) -> Command {
    let mut command = start(scan);
    let Command::StartScan {
        authoritative,
        cutoff_modified_ns,
        selection: reach,
        ..
    } = &mut command
    else {
        unreachable!()
    };
    *reach = selection;
    if selection == Selection::Sessions {
        *authoritative = false;
    } else {
        *cutoff_modified_ns = Some(200);
    }
    command
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_narrower_scan_never_hides_an_incomplete_scan_of_everything() {
    let mut fixture = Fixture::new().await;
    // Only a save's pass over its session so far: nothing says the rest of
    // the agent's history was read.
    fixture.apply(narrow("save", Selection::Sessions)).await;
    fixture.finish("save", true).await;
    fixture.coverage(Completeness::Unverified, 0).await;

    fixture.apply(start("whole")).await;
    fixture.finish("whole", false).await;
    fixture.coverage(Completeness::Incomplete, 0).await;
    for (scan, selection) in [
        ("session", Selection::Sessions),
        ("recent", Selection::Recent),
    ] {
        fixture.apply(narrow(scan, selection)).await;
        fixture.coverage(Completeness::Pending, 0).await;
        fixture.finish(scan, true).await;
        fixture.coverage(Completeness::Incomplete, 0).await;
    }
    fixture.apply(start("again")).await;
    fixture.finish("again", true).await;
    fixture.coverage(Completeness::Complete, 0).await;

    // A narrower scan that does not finish reading what it chose leaves the
    // history incomplete until the next scan of everything, whatever
    // narrower scans complete meanwhile.
    fixture
        .apply(narrow("interrupted", Selection::Sessions))
        .await;
    fixture.apply(narrow("abandons", Selection::Recent)).await;
    fixture.finish("abandons", true).await;
    fixture.coverage(Completeness::Incomplete, 0).await;
    fixture.apply(start("last")).await;
    fixture.finish("last", true).await;
    fixture.coverage(Completeness::Complete, 0).await;

    // An archive carries the deciding scan's result.
    fixture.apply(narrow("failed", Selection::Recent)).await;
    fixture.finish("failed", false).await;
    let exported: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT to_jsonb(s)-'group_id'-'node_id' FROM mash.ingestion_scans s WHERE group_id=$1 AND selection='everything' ORDER BY start_sequence DESC LIMIT 1",
    )
    .bind(&fixture.identity.group_id)
    .fetch_all(&fixture.store.pool)
    .await
    .unwrap();
    assert_eq!(exported[0]["id"], "last");
    fixture.coverage(Completeness::Incomplete, 0).await;
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&fixture.identity.group_id)
        .execute(&fixture.store.pool)
        .await
        .unwrap();
}
