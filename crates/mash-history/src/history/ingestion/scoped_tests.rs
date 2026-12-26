//! Scoped reconciliation at `CommitSource`: a commit whose difference is
//! empty — same messages by chain, same lineage, same metadata, same
//! interpretation, from the source the chat is (or stays) derived from —
//! leaves the stored chat exactly as a whole re-read would, without doing
//! it. Anything else reconciles whole. Absence of a source from a pass
//! deletes nothing; only `RemoveSource` and tombstones delete.
use super::commit::reconcile::SCOPED_SKIPS;
use super::tests::upload;
use super::{HistoryStore, Identity};
use crate::history::writing::tests::snapshot;
use crate::{message_context::MessageContext, provider::Provider, role::Role, tools::Activity};
use mash_ingest::{
    NormalizedMessage,
    enrichment::{Evidence, Timestamps},
    ingestion::{Chat, Command, Outcome, Source, Stamp},
};
use std::sync::atomic::Ordering;

fn skips() -> u64 {
    SCOPED_SKIPS.load(Ordering::Relaxed)
}

fn begin(scan: &str, attempt: &str, key: &str, modified_ns: i64, ssh_copy: bool) -> Command {
    Command::BeginSource {
        base: None,
        scan: scan.into(),
        attempt: attempt.into(),
        source: Source {
            provider: Provider::Codex,
            key: key.into(),
        },
        stamp: Stamp {
            size_bytes: 10,
            modified_ns,
            fingerprint: "source".into(),
            interpretation_version: mash_ingest::certificate::interpretation_version(
                Provider::Codex,
            ),
        },
        chat: Box::new(Chat {
            delivery: None,
            id: "chat".into(),
            source_session: Some("native-session".into()),
            title: None,
            project: None,
            main_project: None,
            repository: None,
            created_at: None,
            updated_at: None,
            subagent: None,
            ssh_copy,
            started: mash_model::chat_start::ChatStart::default(),
            enrichment: Evidence {
                version: 1,
                title: None,
                project: None,
                repository: None,
                timestamps: Some(Timestamps {
                    created_at: None,
                    updated_at: None,
                }),
            },
        }),
    }
}

fn start(scan: &str) -> Command {
    Command::StartScan {
        scan: scan.into(),
        provider: Provider::Codex,
        interpretation_version: mash_ingest::certificate::interpretation_version(Provider::Codex),
        authoritative: true,
        cutoff_modified_ns: None,
        selection: mash_ingest::ingestion::Selection::Everything,
    }
}

fn row(id: &str, ordinal: i64, text: &str) -> NormalizedMessage {
    NormalizedMessage {
        source: None,
        id: id.into(),
        ordinal,
        role: Role::User,
        context: MessageContext::Root,
        content: text.into(),
        dialogue_text: None,
        created_at: Some(1000 + ordinal),
        attachments: Vec::new(),
        tools: Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    }
}

fn rows(texts: &[&str]) -> Vec<NormalizedMessage> {
    texts
        .iter()
        .enumerate()
        .map(|(index, text)| row(&format!("m{index}"), i64::try_from(index).unwrap(), text))
        .collect()
}

struct Machine {
    identity: Identity,
    sequence: u64,
    attempts: u64,
}

impl Machine {
    async fn send(&mut self, store: &HistoryStore, command: Command) -> Outcome {
        self.sequence += 1;
        store
            .ingest(&self.identity, &upload(self.sequence, command))
            .await
            .unwrap()
            .outcome
    }

    async fn commit(
        &mut self,
        store: &HistoryStore,
        key: &str,
        modified_ns: i64,
        ssh_copy: bool,
        messages: &[NormalizedMessage],
    ) -> Outcome {
        self.attempts += 1;
        let scan = format!("scan-{}", self.attempts);
        let attempt = format!("attempt-{}", self.attempts);
        self.send(store, start(&scan)).await;
        self.send(store, begin(&scan, &attempt, key, modified_ns, ssh_copy))
            .await;
        for (index, chunk) in messages.chunks(4).enumerate() {
            self.send(
                store,
                Command::AppendMessages {
                    attempt: attempt.clone(),
                    offset: u64::try_from(index).unwrap() * 4,
                    messages: chunk.to_vec(),
                },
            )
            .await;
        }
        let outcome = self
            .send(
                store,
                Command::CommitSource {
                    attempt,
                    messages: messages.len() as u64,
                },
            )
            .await;
        self.send(
            store,
            Command::FinishScan {
                scan,
                complete: false,
            },
        )
        .await;
        outcome
    }
}

async fn setup(node: &str) -> (HistoryStore, Machine) {
    let store = HistoryStore::for_test().await.unwrap();
    let machine = Machine {
        identity: Identity {
            group_id: crate::history::token().unwrap(),
            node_id: node.into(),
            generation: String::new(),
            dimensions: 384,
        },
        sequence: 0,
        attempts: 0,
    };
    store.admit(&machine.identity).await.unwrap();
    (store, machine)
}

const OLD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const NEW: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_unchanged_recommit_skips_reconcile_and_matches() {
    let (store, mut machine) = setup("scoped-unchanged").await;
    let messages = rows(&["one", "two", "three"]);
    assert_eq!(
        machine.commit(&store, OLD, 100, false, &messages).await,
        Outcome::Applied
    );
    let before = snapshot(&store, &machine.identity).await;
    let skips_before = skips();
    assert_eq!(
        machine.commit(&store, OLD, 100, false, &messages).await,
        Outcome::Applied
    );
    assert_eq!(skips(), skips_before + 1, "the recommit must be scoped");
    assert_eq!(snapshot(&store, &machine.identity).await, before);
    store.retire(&machine.identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_changed_and_metadata_only_recommits_reconcile() {
    let (store, mut machine) = setup("scoped-changed").await;
    machine
        .commit(&store, OLD, 100, false, &rows(&["one", "two"]))
        .await;
    let skips_before = skips();
    // A changed message: whole reconcile, and the new text is stored.
    machine
        .commit(&store, OLD, 100, false, &rows(&["one", "two edited"]))
        .await;
    assert_eq!(skips(), skips_before);
    let changed = snapshot(&store, &machine.identity).await.to_string();
    assert!(changed.contains("two edited"), "{changed}");
    assert!(!changed.contains("\\\"two\\\""), "{changed}");
    // Same messages, changed metadata (`ssh_copy`): metadata is part of
    // what a commit contributes, so this reconciles whole too and the
    // change lands on the chat row.
    let before = snapshot(&store, &machine.identity).await;
    machine
        .commit(&store, OLD, 100, true, &rows(&["one", "two edited"]))
        .await;
    assert_eq!(skips(), skips_before);
    let after = snapshot(&store, &machine.identity).await;
    assert_ne!(after["chats"], before["chats"]);
    assert_eq!(after["chats"][0]["ssh_copy"], serde_json::json!(true));
    store.retire(&machine.identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_unselected_source_and_absence_delete_nothing() {
    let (store, mut machine) = setup("scoped-unselected").await;
    // OLD is committed first, then NEW with a newer stamp: NEW is selected.
    machine
        .commit(&store, OLD, 100, false, &rows(&["from old"]))
        .await;
    machine
        .commit(&store, NEW, 200, false, &rows(&["from new"]))
        .await;
    let before = snapshot(&store, &machine.identity).await;
    // An unchanged recommit of the unselected source is scoped: its
    // ordering key did not move, so the selection cannot have changed.
    let skips_before = skips();
    machine
        .commit(&store, OLD, 100, false, &rows(&["from old"]))
        .await;
    assert_eq!(skips(), skips_before + 1);
    let after = snapshot(&store, &machine.identity).await;
    assert_eq!(after, before);
    // Absence is not deletion: passes that mention only OLD leave NEW's
    // contribution and messages stored, and the chat stays NEW's.
    let contributions = after["source_contributions"].to_string();
    assert!(contributions.contains(OLD), "{contributions}");
    assert!(contributions.contains(NEW), "{contributions}");
    let messages = after["source_messages"].to_string();
    assert!(messages.contains("from old"), "{messages}");
    assert!(messages.contains("from new"), "{messages}");
    store.retire(&machine.identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_tombstoned_chat_is_never_scoped() {
    let (store, mut machine) = setup("scoped-tombstone").await;
    let messages = rows(&["one"]);
    machine.commit(&store, OLD, 100, false, &messages).await;
    store.forget(&machine.identity, "chat").await.unwrap();
    let skips_before = skips();
    machine.commit(&store, OLD, 100, false, &messages).await;
    assert_eq!(skips(), skips_before, "a tombstone must reconcile whole");
    let snap = snapshot(&store, &machine.identity).await;
    assert_eq!(snap["chats"], serde_json::json!([]), "{snap}");
    assert_eq!(snap["messages"], serde_json::json!([]), "{snap}");
    store.retire(&machine.identity).await.unwrap();
}
