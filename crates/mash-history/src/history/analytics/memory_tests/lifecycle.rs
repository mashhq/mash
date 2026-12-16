//! One record history read back through each memory view.
use super::{TOKEN, apply, cite, expected, note, preference, read, store, text};
use crate::{
    history::{
        HistoryStore,
        analytics::{Scalar, tests::query},
    },
    records::{
        self, AssertionRelation, Body, Change, DecidedBy, DecisionState, Details, EvidenceUse,
        NoteState, PreferenceState, Receipt, Review, Scope,
    },
    shared::server::Identity,
};

const REPOSITORY: &str = "github.com/acme/widgets";

/// The records the history leaves, by what happened to them.
struct History {
    /// A note saved from the opencode chat, then withdrawn.
    withdrawn: Receipt,
    /// A Codex preference superseded by `successor`.
    old: Receipt,
    /// Confirmed, and contradicted by `contradicting`.
    successor: Receipt,
    contradicting: Receipt,
    /// A candidate proposal, then accepted.
    decision: Receipt,
}

fn id(receipt: &Receipt) -> &str {
    receipt.record_id.as_str()
}

fn secret_note(state: NoteState) -> Body {
    let mut body = note("Deploy with the token", state);
    body.rationale = "The token rotates monthly".into();
    body
}

/// Stores a credential in a record's statement and rationale as a release
/// before writes refused one did: whole in the body, masked in the copy shown.
async fn hold_credential(store: &HistoryStore, identity: &Identity, record: &str) {
    let text = |words: &str| serde_json::json!({"statement": words, "rationale": words});
    sqlx::query(
        "UPDATE mash.record_revisions SET body=(body::jsonb || $4)::json,
                display_body=display_body || $5
         WHERE group_id=$1 AND node_id=$2 AND record_id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(record)
    .bind(text(&format!("Deploy with {TOKEN}")))
    .bind(text("Deploy with [REDACTED_SECRET]"))
    .execute(&store.pool)
    .await
    .unwrap();
}

fn decision(state: DecisionState, review: Review) -> Body {
    Body {
        details: Details::Decision {
            state,
            decided_by: DecidedBy::User,
            alternatives: Vec::new(),
            consequences: Vec::new(),
        },
        review,
        ..note("Ship on Fridays", NoteState::Active)
    }
}

async fn history(store: &HistoryStore, identity: &Identity) -> History {
    let repository = || Scope::Repository {
        identity: REPOSITORY.into(),
    };
    let create = |scope: Scope, body: Body, evidence| Change::Create {
        scope,
        body,
        evidence,
        on_duplicate: records::DuplicatePolicy::Report,
    };
    let endorsed = |message| vec![cite(message, EvidenceUse::Endorsement)];
    // Codex context comes first, but the opencode endorsement attributes it.
    let context = vec![
        cite("codex-0", EvidenceUse::Context),
        cite("message-0", EvidenceUse::Endorsement),
    ];
    let kept = create(Scope::Personal, secret_note(NoteState::Active), context);
    let kept = apply(store, identity, "kept", kept).await;
    let tabs = preference("Use tabs", PreferenceState::Active, None);
    let old = apply(
        store,
        identity,
        "old",
        create(repository(), tabs, endorsed("codex-0")),
    )
    .await;
    let spaces = preference(
        "Use spaces",
        PreferenceState::Active,
        Some(1_700_000_000_000),
    );
    let supersede = Change::Supersede {
        scope: None,
        expected: expected(&old),
        body: spaces,
        evidence: endorsed("codex-0"),
    };
    let successor = apply(store, identity, "new", supersede).await;
    let confirm = Change::Confirm {
        expected: expected(&successor),
        evidence: endorsed("codex-2"),
    };
    apply(store, identity, "confirm", confirm).await;
    let indent = preference("Indent four spaces", PreferenceState::Active, None);
    let indent = create(repository(), indent, endorsed("codex-0"));
    let contradicting = apply(store, identity, "contradicting", indent).await;
    let link = Change::Link {
        expected: expected(&contradicting),
        target: expected(&successor),
        relation: AssertionRelation::Contradicts,
    };
    apply(store, identity, "link", link).await;
    let withdraw = Change::Revise {
        scope: None,
        expected: expected(&kept),
        body: secret_note(NoteState::Withdrawn),
        evidence: endorsed("message-1"),
    };
    let withdrawn = apply(store, identity, "withdraw", withdraw).await;
    let proposed = decision(DecisionState::Proposed, Review::Candidate);
    let context = vec![cite("message-1", EvidenceUse::Context)];
    let proposed = create(Scope::Personal, proposed, context);
    let proposed = apply(store, identity, "proposed", proposed).await;
    let accept = Change::Revise {
        scope: None,
        expected: expected(&proposed),
        body: decision(DecisionState::Accepted, Review::Established),
        evidence: endorsed("message-1"),
    };
    let decision = apply(store, identity, "accepted", accept).await;
    History {
        withdrawn,
        old,
        successor,
        contradicting,
        decision,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_records_derive_state_attribution_and_masked_text() {
    let (store, identity) = store().await;
    let nodes = [identity.node_id.clone()];
    let saved = history(&store, &identity).await;
    hold_credential(&store, &identity, id(&saved.withdrawn)).await;
    let records = read(&store, &identity, &nodes, "SELECT id,kind,state,review,decided_by,scope_kind,project,chat_id,agent,machine,evidence_current,conflicted,body,rationale,ended_at IS NOT NULL AS ended,first_saved_at<=recorded_at AS ordered,effective_at IS NOT NULL AS dated FROM memory_records").await;
    let row = |receipt: &Receipt| {
        let id = text(&receipt.record_id);
        records.iter().find(|row| row[0] == id).unwrap().clone()
    };
    let flags = |values: &[bool]| {
        values
            .iter()
            .copied()
            .map(Scalar::Boolean)
            .collect::<Vec<_>>()
    };
    let codex = |receipt: &Receipt, state: &str, conflicted: bool, ended: bool, dated: bool| {
        let row = row(receipt);
        let mut wanted = ["preference", state, "established"].map(text).to_vec();
        wanted.extend([Scalar::Null, text("repository"), text(REPOSITORY)]);
        wanted.extend(["codex-chat", "codex", "analytics"].map(text));
        wanted.extend(flags(&[true, conflicted]));
        assert_eq!(row[1..12], wanted);
        assert_eq!(row[14..], flags(&[ended, true, dated]));
    };
    codex(&saved.old, "superseded", false, true, false);
    codex(&saved.successor, "active", true, false, true);
    codex(&saved.contradicting, "active", true, false, false);
    let withdrawn = row(&saved.withdrawn);
    let mut wanted = ["note", "withdrawn", "established"].map(text).to_vec();
    wanted.extend([Scalar::Null, text("personal"), Scalar::Null]);
    wanted.extend(["chat", "opencode", "analytics"].map(text));
    wanted.extend(flags(&[true, false]));
    assert_eq!(withdrawn[1..12], wanted);
    for column in &withdrawn[12..14] {
        let Scalar::Text(value) = column else {
            panic!("{column:?}")
        };
        assert!(
            !value.contains(TOKEN) && value.contains("[REDACTED_SECRET]"),
            "{value}"
        );
    }
    assert_eq!(withdrawn[14], Scalar::Boolean(true));
    let decided = ["decision", "accepted", "established", "user", "personal"].map(text);
    assert_eq!(row(&saved.decision)[1..6], decided);

    // A superseded record ended when its successor took effect; a withdrawn
    // one when the withdrawing revision was saved.
    let ends = format!(
        "SELECT r.ended_at=s.effective_at AS superseded, k.ended_at=k.recorded_at AS withdrawn FROM memory_records r, memory_records s, memory_records k WHERE r.id='{}' AND s.id='{}' AND k.id='{}'",
        saved.old.record_id, saved.successor.record_id, saved.withdrawn.record_id
    );
    assert_eq!(
        read(&store, &identity, &nodes, &ends).await,
        [flags(&[true, true])]
    );
    // `memories` is exactly the records whose evidence is current, with the
    // appended attribution.
    let difference = read(&store, &identity, &nodes, "SELECT id,agent,machine,state,review FROM memories EXCEPT SELECT id,agent,machine,state,review FROM memory_records WHERE evidence_current").await;
    assert!(difference.is_empty(), "{difference:?}");
    let count = read(&store, &identity, &nodes, "SELECT count(*) FROM memories").await;
    assert_eq!(count, [[Scalar::Integer(5)]]);
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_events_and_links_follow_each_change() {
    let (store, identity) = store().await;
    let nodes = [identity.node_id.clone()];
    let saved = history(&store, &identity).await;
    let events = read(&store, &identity, &nodes, "SELECT record_id,event,revision,related_id,chat_id,agent,occurred_at IS NOT NULL AS timed FROM memory_events").await;
    let codex = Some(("codex-chat", "codex"));
    let opencode = Some(("chat", "opencode"));
    let mut wanted = [
        (id(&saved.withdrawn), "saved", Some(1), None, opencode),
        (id(&saved.withdrawn), "withdrawn", Some(2), None, opencode),
        (id(&saved.old), "saved", Some(1), None, codex),
        (
            id(&saved.old),
            "superseded",
            Some(2),
            Some(id(&saved.successor)),
            codex,
        ),
        (
            id(&saved.successor),
            "saved",
            Some(1),
            Some(id(&saved.old)),
            codex,
        ),
        (id(&saved.successor), "confirmed", Some(1), None, codex),
        (id(&saved.contradicting), "saved", Some(1), None, codex),
        (
            id(&saved.contradicting),
            "linked",
            None,
            Some(id(&saved.successor)),
            None,
        ),
        (id(&saved.decision), "saved", Some(1), None, opencode),
        (id(&saved.decision), "accepted", Some(2), None, opencode),
    ]
    .map(|(record, event, revision, related, origin)| {
        let optional = |value: Option<&str>| value.map_or(Scalar::Null, text);
        let row = vec![
            text(record),
            text(event),
            revision.map_or(Scalar::Null, Scalar::Integer),
            optional(related),
            optional(origin.map(|(chat, _)| chat)),
            optional(origin.map(|(_, agent)| agent)),
            Scalar::Boolean(true),
        ];
        format!("{row:?}")
    })
    .to_vec();
    let mut found = events
        .iter()
        .map(|row| format!("{row:?}"))
        .collect::<Vec<_>>();
    wanted.sort();
    found.sort();
    assert_eq!(found, wanted);

    let links = read(&store, &identity, &nodes, "SELECT record_id,target_id,relation,linked_at IS NOT NULL AS timed,machine FROM memory_links ORDER BY relation").await;
    let link = |source: &Receipt, target: &Receipt, relation: &str| {
        let mut row = [id(source), id(target), relation].map(text).to_vec();
        row.extend([Scalar::Boolean(true), text("analytics")]);
        row
    };
    assert_eq!(
        links,
        [
            link(&saved.contradicting, &saved.successor, "contradicts"),
            link(&saved.successor, &saved.old, "supersedes"),
        ]
    );

    // A record write changes the revision a saved report is checked against.
    let report = query("SELECT count(*) FROM memory_records");
    let before = store.analyze(&identity, &nodes, &report).await.unwrap();
    let later = Change::Create {
        scope: Scope::Personal,
        body: note("Another note", NoteState::Active),
        evidence: vec![cite("message-0", EvidenceUse::Endorsement)],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    apply(&store, &identity, "later", later).await;
    let after = store.analyze(&identity, &nodes, &report).await.unwrap();
    assert_ne!(
        after.provenance.source_revision,
        before.provenance.source_revision
    );
    assert_eq!(
        (before.rows, after.rows),
        (
            vec![vec![Scalar::Integer(5)]],
            vec![vec![Scalar::Integer(6)]]
        )
    );
    store.retire(&identity).await.unwrap();
}

/// The analyze skill's worked memory queries run through the restricted SQL.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_worked_queries_run() {
    let (store, identity) = store().await;
    let nodes = [identity.node_id.clone()];
    history(&store, &identity).await;
    let examples =
        include_str!("../../../../../../plugins/mash/skills/analyze/references/queries.md");
    let mut answers = Vec::new();
    for block in examples.split("```sql\n").skip(1) {
        let sql = block.split("```").next().unwrap();
        answers.push(read(&store, &identity, &nodes, sql).await);
    }
    let in_use = |agent: &str, saved, in_use| {
        vec![text(agent), Scalar::Integer(saved), Scalar::Integer(in_use)]
    };
    assert_eq!(
        answers[0],
        [in_use("codex", 3, 2), in_use("opencode", 2, 1)]
    );
    assert_eq!(answers[1], Vec::<Vec<Scalar>>::new());
    assert_eq!(answers[2].len(), 2);
    // Nothing read these records, so every one in force is never asked for.
    assert_eq!(answers[3].len(), 3);
    assert!(answers[3].iter().all(|row| row[4] == Scalar::Integer(0)));
    assert_eq!(answers.len(), 4);
    store.retire(&identity).await.unwrap();
}
