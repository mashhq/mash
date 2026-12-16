use super::*;
use mash_ingest::{
    NormalizedMessage,
    enrichment::{Evidence, Origin, SourceField, TimestampField, TimestampOrigin, Timestamps},
    ingestion::{Chat, Receipt, Source, Stamp},
};

pub(super) fn source_uploads(
    sequence: u64,
    scan: &str,
    chat: ChatRecord,
    messages: &[MessageRecord],
) -> Vec<Upload> {
    let attempt = format!("{scan}-{}", chat.id);
    let count = messages.len() as u64;
    let source = Source {
        provider: chat.provider,
        key: blake3::hash(chat.id.as_bytes()).to_hex().to_string(),
    };
    let stamp = Stamp {
        size_bytes: serde_json::to_vec(&messages).unwrap().len() as u64,
        modified_ns: i64::try_from(sequence).unwrap(),
        fingerprint: blake3::hash(&serde_json::to_vec(&messages).unwrap())
            .to_hex()
            .to_string(),
        interpretation_version: mash_ingest::certificate::interpretation_version(source.provider),
    };
    let evidence = evidence(&chat);
    let metadata = Chat {
        delivery: None,
        id: chat.id,
        source_session: Some("fixture-session".into()),
        title: chat.title,
        project: chat.project,
        main_project: None,
        repository: chat.repository,
        created_at: chat.created_at,
        updated_at: chat.updated_at,
        subagent: chat.subagent,
        ssh_copy: false,
        started: mash_model::chat_start::ChatStart::default(),
        enrichment: evidence,
    };
    let mut commands = vec![
        Command::StartScan {
            scan: scan.into(),
            provider: source.provider,
            interpretation_version: mash_ingest::certificate::interpretation_version(
                source.provider,
            ),
            authoritative: false,
            cutoff_modified_ns: None,
            selection: mash_ingest::ingestion::Selection::Everything,
        },
        Command::BeginSource {
            base: None,
            scan: scan.into(),
            attempt: attempt.clone(),
            source,
            stamp,
            chat: Box::new(metadata),
        },
    ];
    for (chunk, rows) in messages.chunks(1024).enumerate() {
        commands.push(Command::AppendMessages {
            attempt: attempt.clone(),
            offset: (chunk * 1024) as u64,
            messages: rows
                .iter()
                .map(|message| NormalizedMessage {
                    source: None,
                    id: message.id.clone(),
                    ordinal: message.ordinal,
                    context: message.context.clone(),
                    role: message.role.clone(),
                    content: message.content.clone(),
                    dialogue_text: Some(message.projection.clone()),
                    created_at: message.created_at,
                    attachments: message
                        .attachments
                        .iter()
                        .cloned()
                        .map(|metadata| crate::attachments::Source::Retained { metadata })
                        .collect(),
                    tools: message.tools.clone(),
                    origin: mash_model::message_origin::MessageOrigin::Person,
                })
                .collect(),
        });
    }
    commands.extend([
        Command::CommitSource {
            attempt,
            messages: count,
        },
        Command::FinishScan {
            scan: scan.into(),
            complete: true,
        },
    ]);
    commands
        .into_iter()
        .enumerate()
        .map(|(index, command)| {
            Upload::new("installation".into(), sequence + index as u64, command).unwrap()
        })
        .collect()
}

pub(super) async fn ingest(
    server: &Server,
    identity: &Scope,
    uploads: Vec<Upload>,
) -> Result<Receipt, AppError> {
    let mut receipt = None;
    for upload in uploads {
        receipt = Some(server.ingest(identity, &upload).await?);
    }
    Ok(receipt.expect("source ingestion contains commands"))
}

fn evidence(chat: &ChatRecord) -> Evidence {
    Evidence {
        version: 1,
        title: chat.title.as_ref().map(|_| Origin::SourceMetadata {
            field: SourceField::ThreadTitle,
        }),
        project: chat.project.as_ref().map(|_| Origin::SourceMetadata {
            field: SourceField::Cwd,
        }),
        repository: chat.repository.as_ref().map(|_| Origin::Unknown),
        timestamps: Some(Timestamps {
            created_at: chat.created_at.map(|_| TimestampOrigin::SourceMetadata {
                field: TimestampField::ThreadCreatedAt,
                rule_version: 1,
            }),
            updated_at: chat.updated_at.map(|_| TimestampOrigin::SourceMetadata {
                field: TimestampField::ThreadUpdatedAt,
                rule_version: 1,
            }),
        }),
    }
}

pub(super) fn forget() -> protocol::Forget {
    protocol::Forget {
        id: "thread".into(),
        node_id: None,
    }
}
