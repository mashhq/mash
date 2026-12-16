use super::{Fixture, Ingestion, Provider};
use mash_ingest::{
    Chat, NormalizedMessage, SourceIdentity,
    ingestion::{Stamp, Upload},
};
use mash_model::{message_context::MessageContext, role::Role, tools::Activity};

pub(super) fn chat(projection: Option<&str>) -> Chat {
    Chat {
        id: "session".into(),
        provider: Provider::Codex,
        source: SourceIdentity::file("readiness-fixture"),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: None,
        created_at: None,
        updated_at: None,
        messages: vec![NormalizedMessage {
            source: None,
            id: "message".into(),
            ordinal: 0,
            context: MessageContext::Linear,
            role: Role::Assistant,
            content: "canonical tool output".into(),
            dialogue_text: projection.map(str::to_owned),
            created_at: Some(3000),
            attachments: vec![],
            tools: Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        }]
        .into(),
    }
}

pub(super) fn upload(sequence: u64, command: Ingestion) -> Upload {
    Upload::new("readiness-client".into(), sequence, command).unwrap()
}

/// Commit real normalized history while deliberately leaving search uncertified.
pub(super) async fn seed_canonical(fixture: &Fixture, projection: Option<&str>) -> Upload {
    let chat = chat(projection);
    let version = mash_ingest::certificate::interpretation_version(Provider::Codex);
    let commands = vec![
        Ingestion::StartScan {
            scan: "first".into(),
            provider: Provider::Codex,
            interpretation_version: version,
            authoritative: false,
            cutoff_modified_ns: None,
            selection: mash_ingest::ingestion::Selection::Everything,
        },
        Ingestion::BeginSource {
            base: None,
            scan: "first".into(),
            attempt: "source".into(),
            source: mash_ingest::ingestion::Source::from_native(chat.provider, &chat.source),
            stamp: Stamp {
                size_bytes: 1,
                modified_ns: 1,
                fingerprint: "fixture".into(),
                interpretation_version: version,
            },
            chat: Box::new(mash_ingest::ingestion::Chat::from_parsed(&chat).unwrap()),
        },
        Ingestion::AppendMessages {
            attempt: "source".into(),
            offset: 0,
            messages: chat
                .messages
                .rows()
                .unwrap()
                .map(|message| message.unwrap().into_owned())
                .collect(),
        },
        Ingestion::CommitSource {
            attempt: "source".into(),
            messages: 1,
        },
        Ingestion::FinishScan {
            scan: "first".into(),
            complete: true,
        },
    ];
    let uploads: Vec<_> = commands
        .into_iter()
        .enumerate()
        .map(|(index, command)| upload(index as u64 + 1, command))
        .collect();
    for upload in &uploads {
        fixture
            .service
            .store
            .history()
            .ingest(&fixture.service.identity, upload)
            .await
            .unwrap();
    }
    uploads.last().unwrap().clone()
}
