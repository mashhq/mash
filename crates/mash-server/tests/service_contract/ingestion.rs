use super::*;
use mash_ingest::{
    NormalizedMessage,
    enrichment::{Boundary, Evidence, Origin, SourceField, TimestampOrigin, Timestamps},
    ingestion::{Chat, Source, Stamp},
};
use mash_model::{
    message_context::MessageContext, provider::Provider, role::Role, tools::Activity,
};

pub(super) fn upload(sequence: u64, command: Command) -> Upload {
    Upload::new("http-installation".into(), sequence, command).unwrap()
}

fn start() -> Command {
    Command::StartScan {
        scan: "scan".into(),
        provider: Provider::Codex,
        interpretation_version: mash_ingest::certificate::interpretation_version(Provider::Codex),
        authoritative: true,
        cutoff_modified_ns: None,
        selection: mash_ingest::ingestion::Selection::Everything,
    }
}

pub(super) fn begin() -> Command {
    Command::BeginSource {
        base: None,
        scan: "scan".into(),
        attempt: "attempt".into(),
        source: Source {
            provider: Provider::Codex,
            key: blake3::hash(b"fixture-source").to_hex().to_string(),
        },
        stamp: Stamp {
            size_bytes: 100,
            modified_ns: 1000,
            fingerprint: "fixture-version-one".into(),
            interpretation_version: mash_ingest::certificate::interpretation_version(
                Provider::Codex,
            ),
        },
        chat: Box::new(Chat {
            delivery: None,
            id: "conversation".into(),
            source_session: Some("native-session".into()),
            title: Some("Service contract history".into()),
            project: Some("/fixture/project".into()),
            main_project: None,
            repository: None,
            created_at: Some(1000),
            updated_at: Some(3000),
            subagent: None,
            ssh_copy: false,
            started: mash_model::chat_start::ChatStart::default(),
            enrichment: Evidence {
                version: 1,
                title: Some(Origin::SourceMetadata {
                    field: SourceField::ThreadTitle,
                }),
                project: Some(Origin::SourceMetadata {
                    field: SourceField::Cwd,
                }),
                repository: None,
                timestamps: Some(Timestamps {
                    created_at: Some(TimestampOrigin::MessageBoundary {
                        message_id: "question".into(),
                        selection: Boundary::Minimum,
                        rule_version: 1,
                    }),
                    updated_at: Some(TimestampOrigin::MessageBoundary {
                        message_id: "follow-up".into(),
                        selection: Boundary::Maximum,
                        rule_version: 1,
                    }),
                }),
            },
        }),
    }
}

pub(super) fn append() -> Command {
    let rows = [
        (
            "question",
            Role::User,
            "Please preserve the complete history.",
        ),
        (
            "answer",
            Role::Assistant,
            "The canonical service retains it.",
        ),
        ("follow-up", Role::User, "Show its final message."),
    ];
    Command::AppendMessages {
        attempt: "attempt".into(),
        offset: 0,
        messages: rows
            .into_iter()
            .enumerate()
            .map(|(index, (id, role, content))| NormalizedMessage {
                source: None,
                id: id.into(),
                ordinal: i64::try_from(index).unwrap(),
                role,
                context: MessageContext::Root,
                content: content.into(),
                dialogue_text: None,
                created_at: Some((i64::try_from(index).unwrap() + 1) * 1000),
                attachments: Vec::new(),
                tools: Activity::default(),
                origin: mash_model::message_origin::MessageOrigin::Person,
            })
            .collect(),
    }
}

pub(super) fn commit() -> Command {
    Command::CommitSource {
        attempt: "attempt".into(),
        messages: 3,
    }
}

pub(super) async fn seed(service: &Service) {
    for (index, command) in [start(), begin(), append(), commit()]
        .into_iter()
        .enumerate()
    {
        service
            .upload(FIRST, &upload(index as u64 + 1, command))
            .await;
    }
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_ingestion_receipts_stage_visibility_and_process_restart() {
    let mut service = Service::start();
    let first = upload(1, start());
    assert_eq!(
        service
            .post("ingestion", "invalid-token", &first)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let mut invalid = first.clone();
    invalid.digest = "0".repeat(64);
    assert_eq!(
        service.post("ingestion", FIRST, &invalid).await.status(),
        StatusCode::BAD_REQUEST
    );
    let initial = service.upload(FIRST, &first).await;
    assert_eq!(initial, service.upload(FIRST, &first).await);
    let mut conflicting = start();
    let Command::StartScan { scan, .. } = &mut conflicting else {
        unreachable!()
    };
    *scan = "different".into();
    let conflicting = upload(1, conflicting);
    assert!(
        service
            .post("ingestion", FIRST, &conflicting)
            .await
            .status()
            .is_client_error()
    );
    for (sequence, command) in [(2, begin()), (3, append())] {
        let receipt = service.upload(FIRST, &upload(sequence, command)).await;
        assert_eq!(receipt.history_revision, initial.history_revision);
        let window = service.chat(FIRST, 0, 10).await;
        assert!(window.chat.is_none());
        assert!(window.messages.is_empty());
    }
    let committed = upload(4, commit());
    let receipt = service.upload(FIRST, &committed).await;
    assert!(receipt.history_revision > initial.history_revision);
    service.restart();
    assert_eq!(receipt, service.upload(FIRST, &committed).await);
    let window = service.chat(FIRST, 0, 10).await;
    assert_eq!(window.messages.len(), 3);
    assert_eq!(window.chat.unwrap().message_count, 3);
    let finished = service
        .upload(
            FIRST,
            &upload(
                5,
                Command::FinishScan {
                    scan: "scan".into(),
                    complete: true,
                },
            ),
        )
        .await;
    assert!(finished.history_revision >= receipt.history_revision);
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_history_windows_group_scope_and_forget() {
    let service = Service::start();
    seed(&service).await;
    let middle = service.chat(SECOND, 1, 1).await;
    assert_eq!(middle.messages.len(), 1);
    assert_eq!(middle.messages[0].id, "answer");
    let position = middle.chat.unwrap();
    assert_eq!(position.message_count, 3);
    assert_eq!(position.omitted_before, 1);
    assert_eq!(position.omitted_after, 1);
    let view: protocol::HistoryWindow = service
        .json(
            "view",
            SECOND,
            &protocol::View {
                node_id: "first".into(),
                id: "answer".into(),
                context: 0,
                content: mash_storage::storage::MessageContent::Canonical,
            },
        )
        .await;
    assert_eq!(view.messages[0].id, "answer");
    assert_eq!(view.chat.unwrap(), position);
    let last = service.chat(FIRST, 2, 1).await;
    assert_eq!(last.messages[0].id, "follow-up");
    assert_eq!(last.chat.unwrap().omitted_after, 0);
    let unrelated = service.chat(OTHER, 0, 10).await;
    assert!(unrelated.messages.is_empty());
    assert!(unrelated.chat.is_none());
    for limit in [0, 501] {
        let input = protocol::ChatPage {
            node_id: "first".into(),
            chat_id: "conversation".into(),
            offset: 0,
            limit,
        };
        assert_eq!(
            service.post("chat", FIRST, &input).await.status(),
            StatusCode::BAD_REQUEST
        );
    }
    let input = protocol::Forget {
        id: "conversation".into(),
        node_id: None,
    };
    let unrelated: protocol::ForgetResult = service.json("forget", OTHER, &input).await;
    assert!(!unrelated.forgotten);
    assert_eq!(service.chat(FIRST, 0, 10).await.messages.len(), 3);
    let forgotten: protocol::ForgetResult = service.json("forget", FIRST, &input).await;
    assert!(forgotten.forgotten);
    assert!(service.chat(FIRST, 0, 10).await.messages.is_empty());
    let again: protocol::ForgetResult = service.json("forget", FIRST, &input).await;
    assert!(again.forgotten);
    assert_eq!(again.revision, forgotten.revision);
    service.cleanup().await;
}
