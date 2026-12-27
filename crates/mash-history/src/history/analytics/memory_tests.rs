//! The memory views over saved records. One history's columns, events and
//! links are in `lifecycle`, scope and forgetting in `scope`, generated
//! histories in `events`.
use super::Scalar;
use super::tests::{fixture, query};
use crate::{
    history::{HistoryStore, replace_chat},
    records::{
        self, AssertionRelation, Body, Change, Citation, Details, EvidenceUse, Expected, Mutation,
        NoteState, PreferenceState, Review, Scope,
    },
    role::Role,
    shared::{
        protocol::{ChatRecord, MessageRecord},
        server::Identity,
    },
};

mod events;
mod lifecycle;
mod memory_queries;
mod reflection;
mod reviews;
mod scope;
mod volume;

pub(super) const TOKEN: &str = "ghp_K9nR2xW7bT4qM8vC6zA3sF5uH1jL0dE9pQ2r";

/// The fixture's opencode chat (`message-0` to `message-2`, from the person),
/// plus a Codex chat in a repository (`codex-0` and `codex-2` from the person,
/// `codex-1` from the agent).
pub(super) async fn store() -> (HistoryStore, Identity) {
    let (store, identity) = fixture().await;
    codex_chat(&store, &identity).await;
    (store, identity)
}

pub(super) async fn codex_chat(store: &HistoryStore, identity: &Identity) {
    let chat = ChatRecord {
        delivery: None,
        id: "codex-chat".into(),
        provider: crate::provider::Provider::Codex,
        title: Some("Repository work".into()),
        project: None,
        repository: Some("github.com/acme/widgets".into()),
        created_at: Some(5000),
        updated_at: Some(6000),
        enrichment: None,
        subagent: None,
        started: mash_model::chat_start::ChatStart::default(),
    };
    let messages = [
        ("codex-0", Role::User),
        ("codex-1", Role::Assistant),
        ("codex-2", Role::User),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (id, role))| MessageRecord {
        source: None,
        id: id.into(),
        chat_id: "codex-chat".into(),
        ordinal: i64::try_from(index).unwrap(),
        role,
        content: format!("Codex said {id}"),
        projection: format!("Codex said {id}"),
        created_at: Some(5000),
        context: crate::message_context::MessageContext::Linear,
        attachments: Vec::new(),
        tools: crate::tools::Activity::default(),
        generation: None,
        vector: None,
        origin: mash_model::message_origin::MessageOrigin::Person,
    })
    .collect::<Vec<_>>();
    let mut transaction = store.write(identity).await.unwrap();
    replace_chat(&mut transaction, identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

/// A citation of the fixture's `message-N` (opencode) or `codex-N` message.
pub(super) fn cite(message: &str, purpose: EvidenceUse) -> Citation {
    let quote = if message.starts_with("codex") {
        format!("Codex said {message}")
    } else {
        format!("Question {}", message.trim_start_matches("message-"))
    };
    Citation {
        message_id: message.into(),
        session_id: None,
        quote,
        purpose,
        expected_fingerprint: None,
    }
}

pub(super) fn note(statement: &str, state: NoteState) -> Body {
    Body {
        statement: statement.into(),
        rationale: String::new(),
        review: Review::Established,
        details: Details::Note { state },
        effective_at: None,
        recorded_by: "Some Agent v2".into(),
        icon: None,
    }
}

pub(super) fn preference(
    statement: &str,
    state: PreferenceState,
    effective_at: Option<i64>,
) -> Body {
    Body {
        details: Details::Preference {
            state,
            conditions: Vec::new(),
        },
        effective_at,
        ..note(statement, NoteState::Active)
    }
}

pub(super) async fn apply(
    store: &HistoryStore,
    identity: &Identity,
    operation: &str,
    change: Change,
) -> records::Receipt {
    store
        .mutate_record(
            identity,
            &Mutation {
                operation_id: operation.into(),
                change,
            },
        )
        .await
        .unwrap()
}

pub(super) fn expected(receipt: &records::Receipt) -> Expected {
    Expected {
        id: receipt.record_id.clone(),
        revision: receipt.revision,
    }
}

/// Rows the restricted reader sees for `sql` over the authorized machines.
pub(super) async fn read(
    store: &HistoryStore,
    identity: &Identity,
    nodes: &[String],
    sql: &str,
) -> Vec<Vec<Scalar>> {
    let mut request = query(sql);
    request.limits.max_rows = 10_000;
    store.analyze(identity, nodes, &request).await.unwrap().rows
}

pub(super) fn text(value: &str) -> Scalar {
    Scalar::Text(value.into())
}

/// A supersession made before schema 28 has no stored time; the view reads
/// its successor's first save instead. Other links stay unknown.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_links_made_before_schema_28_read_their_successor_time() {
    let (store, identity) = store().await;
    let nodes = [identity.node_id.clone()];
    let first = apply(
        &store,
        &identity,
        "first",
        Change::Create {
            scope: Scope::Personal,
            body: note("First", NoteState::Active),
            evidence: vec![cite("message-0", EvidenceUse::Endorsement)],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    )
    .await;
    let second = apply(
        &store,
        &identity,
        "second",
        Change::Supersede {
            scope: None,
            expected: expected(&first),
            body: note("Second", NoteState::Active),
            evidence: vec![cite("message-0", EvidenceUse::Endorsement)],
        },
    )
    .await;
    let third = apply(
        &store,
        &identity,
        "third",
        Change::Create {
            scope: Scope::Personal,
            body: note("Third", NoteState::Active),
            evidence: vec![cite("message-1", EvidenceUse::Endorsement)],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    )
    .await;
    apply(
        &store,
        &identity,
        "link",
        Change::Link {
            expected: expected(&third),
            target: expected(&second),
            relation: AssertionRelation::Supports,
        },
    )
    .await;
    sqlx::query("UPDATE mash.record_links SET linked_at=NULL WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    let links = read(&store, &identity, &nodes, &format!("SELECT l.relation, l.linked_at=r.first_saved_at AS successor, l.linked_at IS NULL AS unknown FROM memory_links l JOIN memory_records r ON r.source_id=l.source_id AND r.id='{}' ORDER BY l.relation", second.record_id)).await;
    assert_eq!(
        links,
        [
            [
                text("supersedes"),
                Scalar::Boolean(true),
                Scalar::Boolean(false)
            ],
            [text("supports"), Scalar::Null, Scalar::Boolean(true)],
        ]
    );
    store.retire(&identity).await.unwrap();
}
