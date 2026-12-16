//! Concrete mutation sequence and its independently specified visible states.
use super::{Expected, FIRST, Interval, Service, State, checkpoint};
use crate::contracts::{Command, ingestion, protocol};
use mash_ingest::{
    NormalizedMessage,
    enrichment::{Boundary, TimestampOrigin},
    ingestion::{Receipt, Upload},
};
use mash_model::{
    message_context::MessageContext,
    provider::Provider,
    role::Role,
    tools::{Activity, Execution},
};
use mash_storage::records::{
    self, Body, Change, Citation, Details, DuplicatePolicy, EvidenceUse,
    Expected as ExpectedRecord, Get, Mutation, NoteState, Review, Scope,
};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};

fn begin(version: u64) -> Command {
    let mut command = ingestion::begin();
    let Command::BeginSource {
        attempt,
        stamp,
        chat,
        ..
    } = &mut command
    else {
        unreachable!()
    };
    *attempt = format!("version-{version}");
    stamp.fingerprint = format!("version-{version}");
    chat.title = Some(format!("Version {version}"));
    if version > 1 {
        chat.updated_at = Some(4000);
        chat.enrichment.timestamps.as_mut().unwrap().updated_at =
            Some(TimestampOrigin::MessageBoundary {
                message_id: "next".into(),
                selection: Boundary::Maximum,
                rule_version: 1,
            });
    }
    command
}

fn messages(extended: bool, corrected: bool) -> Vec<NormalizedMessage> {
    let Command::AppendMessages { mut messages, .. } = ingestion::append() else {
        unreachable!()
    };
    messages[1].context = MessageContext::Parent {
        id: "question".into(),
    };
    messages[1].tools = Activity::call(Some("shell"), Some("call"), None);
    messages[2].context = MessageContext::Parent {
        id: "answer".into(),
    };
    messages[2].role = Role::Tool;
    messages[2].content = if corrected {
        "corrected result"
    } else {
        "initial result"
    }
    .into();
    messages[2].tools = Activity::result(Some("call"), Some(false));
    messages[2].tools.tool_results[0].execution = Execution::provider(
        Some("completed".into()),
        Some(if corrected { 30 } else { 20 }),
    )
    .present();
    if extended {
        let mut next = messages[0].clone();
        next.id = "next".into();
        next.ordinal = 3;
        next.created_at = Some(4000);
        next.content = "Another request".into();
        next.context = MessageContext::Parent {
            id: "follow-up".into(),
        };
        messages.push(next);
    }
    messages
}

fn append(version: u64, offset: u64, messages: Vec<NormalizedMessage>) -> Command {
    Command::AppendMessages {
        attempt: format!("version-{version}"),
        offset,
        messages,
    }
}

fn commit(version: u64, messages: u64) -> Command {
    Command::CommitSource {
        attempt: format!("version-{version}"),
        messages,
    }
}

async fn upload(
    service: &Service,
    sequence: &mut u64,
    command: Command,
    writes: &mut Vec<Interval>,
) -> (Upload, Receipt) {
    *sequence += 1;
    let upload = ingestion::upload(*sequence, command);
    let started = Instant::now();
    let receipt = service.upload(FIRST, &upload).await;
    writes.push(Interval {
        started,
        finished: Instant::now(),
    });
    assert_eq!(receipt.outcome, mash_ingest::ingestion::Outcome::Applied);
    (upload, receipt)
}

pub(super) async fn seed(service: &Service) -> u64 {
    let mut sequence = 0;
    let mut writes = Vec::new();
    for command in [
        Command::StartScan {
            scan: "scan".into(),
            provider: Provider::Codex,
            interpretation_version: mash_ingest::certificate::interpretation_version(
                Provider::Codex,
            ),
            authoritative: false,
            cutoff_modified_ns: None,
            selection: mash_ingest::ingestion::Selection::Everything,
        },
        begin(1),
        append(1, 0, messages(false, false)),
        commit(1, 3),
    ] {
        upload(service, &mut sequence, command, &mut writes).await;
    }
    sequence
}

fn body(statement: &str) -> Body {
    Body {
        statement: statement.into(),
        rationale: String::new(),
        review: Review::Established,
        details: Details::Note {
            state: NoteState::Active,
        },
        effective_at: None,
        recorded_by: "concurrent-http-fixture".into(),
        icon: None,
    }
}

fn citation() -> Citation {
    Citation {
        message_id: String::new(),
        session_id: Some("native-session".into()),
        quote: "Please preserve the complete history.".into(),
        purpose: EvidenceUse::Endorsement,
        expected_fingerprint: None,
    }
}

async fn edit_memory(
    service: &Service,
    saved: &records::Receipt,
    writes: &mut Vec<Interval>,
) -> (Mutation, records::Receipt) {
    let edit = |operation: &str| Mutation {
        operation_id: operation.into(),
        change: Change::Revise {
            scope: None,
            expected: ExpectedRecord {
                id: saved.record_id.clone(),
                revision: 1,
            },
            body: body(operation),
            evidence: vec![citation()],
        },
    };
    let first = edit("first edit");
    let second = edit("second edit");
    let started = Instant::now();
    let (left, right) = tokio::join!(
        service.post("records/mutate", FIRST, &first),
        service.post("records/mutate", FIRST, &second)
    );
    writes.push(Interval {
        started,
        finished: Instant::now(),
    });
    assert_ne!(left.status().is_success(), right.status().is_success());
    let (winner, success, failure) = if left.status().is_success() {
        (first, left, right)
    } else {
        (second, right, left)
    };
    assert_eq!(failure.status(), reqwest::StatusCode::CONFLICT);
    let error: mash_model::AppError = failure.json().await.unwrap();
    assert_eq!(error.error.kind, mash_model::ErrorKind::Conflict);
    assert!(error.error.message.contains("record revision changed"));
    let receipt: records::Receipt = success.json().await.unwrap();
    assert_eq!(receipt.revision, 2);
    assert_eq!(receipt.record_id, saved.record_id);
    let record: records::Record = service
        .json(
            "record",
            FIRST,
            &Get {
                id: saved.record_id.clone(),
                history: true,
                ..Default::default()
            },
        )
        .await;
    assert_eq!(record.current_revision, 2);
    assert_eq!(record.revisions.len(), 2);
    assert_eq!(record.revisions[0].body.statement, winner.operation_id);
    let replay: records::Receipt = service.json("records/mutate", FIRST, &winner).await;
    assert_eq!(
        serde_json::to_value(replay).unwrap(),
        serde_json::to_value(&receipt).unwrap()
    );
    (winner, receipt)
}

#[expect(
    clippy::too_many_lines,
    reason = "Keep the ordered mutation and oracle sequence together"
)]
pub(super) async fn exercise(
    service: &Service,
    mut sequence: u64,
    phase: watch::Sender<Option<usize>>,
    mut observed: mpsc::Receiver<(usize, usize)>,
) -> (Vec<Expected>, Vec<Interval>) {
    let mut expected = Vec::new();
    let mut writes = Vec::new();
    let mut state = State::initial();
    checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    for command in [begin(2), append(2, 0, messages(true, false))] {
        let (_, staged) = upload(service, &mut sequence, command, &mut writes).await;
        assert_eq!(
            i64::try_from(staged.history_revision).unwrap(),
            expected.last().unwrap().revision.sources[0].revision
        );
        checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    }
    let (_, appended) = upload(service, &mut sequence, commit(2, 4), &mut writes).await;
    assert!(
        i64::try_from(appended.history_revision).unwrap()
            > expected.last().unwrap().revision.sources[0].revision
    );
    state.messages = 4;
    state.turns = 2;
    state.title = "Version 2";
    checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    for command in [begin(3), append(3, 0, messages(true, true))] {
        let (_, staged) = upload(service, &mut sequence, command, &mut writes).await;
        assert_eq!(
            i64::try_from(staged.history_revision).unwrap(),
            expected.last().unwrap().revision.sources[0].revision
        );
        checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    }
    let (committed, receipt) = upload(service, &mut sequence, commit(3, 4), &mut writes).await;
    assert!(
        i64::try_from(receipt.history_revision).unwrap()
            > expected.last().unwrap().revision.sources[0].revision
    );
    state.duration = 30;
    state.result = "corrected result";
    state.title = "Version 3";
    checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    let create = Mutation {
        operation_id: "create-note".into(),
        change: Change::Create {
            scope: Scope::Personal,
            body: body("Initial note"),
            evidence: vec![citation()],
            on_duplicate: DuplicatePolicy::Report,
        },
    };
    let started = Instant::now();
    let saved: records::Receipt = service.json("records/mutate", FIRST, &create).await;
    writes.push(Interval {
        started,
        finished: Instant::now(),
    });
    assert_eq!(saved.revision, 1);
    state.memory_revision = 1;
    state.statement = "Initial note".into();
    checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    let (winner, edited) = edit_memory(service, &saved, &mut writes).await;
    state.memory_revision = 2;
    state.statement.clone_from(&winner.operation_id);
    checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    for command in [begin(4), append(4, 0, messages(true, true)[..2].to_vec())] {
        let (_, staged) = upload(service, &mut sequence, command, &mut writes).await;
        assert_eq!(
            i64::try_from(staged.history_revision).unwrap(),
            expected.last().unwrap().revision.sources[0].revision
        );
        checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    }
    let forget = protocol::Forget {
        id: "conversation".into(),
        node_id: None,
    };
    let started = Instant::now();
    let forgotten: protocol::ForgetResult = service.json("forget", FIRST, &forget).await;
    writes.push(Interval {
        started,
        finished: Instant::now(),
    });
    assert!(forgotten.forgotten);
    state = State::forgotten();
    checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    let record_revision = expected.last().unwrap().revision.sources[0]
        .record_revision
        .clone();
    // Completing a discarded source still acknowledges its new source stamp.
    // Only that commit advances history coverage, while all content stays absent.
    for (command, revision) in [
        (
            append(4, 2, messages(true, true)[2..].to_vec()),
            forgotten.revision,
        ),
        (commit(4, 4), forgotten.revision + 1),
    ] {
        let (_, drained) = upload(service, &mut sequence, command, &mut writes).await;
        assert_eq!(drained.history_revision, u64::try_from(revision).unwrap());
        checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
        let source = &expected.last().unwrap().revision.sources[0];
        assert_eq!(source.revision, revision);
        assert_eq!(source.record_revision, record_revision);
    }
    assert_eq!(service.upload(FIRST, &committed).await, receipt);
    for (mutation, original) in [(&create, &saved), (&winner, &edited)] {
        let replay: records::Receipt = service.json("records/mutate", FIRST, mutation).await;
        assert_eq!(
            serde_json::to_value(replay).unwrap(),
            serde_json::to_value(original).unwrap()
        );
    }
    assert!(
        service
            .post(
                "record",
                FIRST,
                &Get {
                    id: saved.record_id,
                    history: true,
                    ..Default::default()
                }
            )
            .await
            .status()
            .is_client_error()
    );
    let again: protocol::ForgetResult = service.json("forget", FIRST, &forget).await;
    assert!(again.forgotten);
    assert_eq!(again.revision, forgotten.revision + 1);
    checkpoint(service, &state, &mut expected, &phase, &mut observed).await;
    assert_eq!(
        expected.last().unwrap().revision.sources[0].revision,
        again.revision
    );
    phase.send(None).unwrap();
    (expected, writes)
}
