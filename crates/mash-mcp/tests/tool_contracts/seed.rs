//! Seed the service through its canonical ingestion commands. The MCP index
//! fixture can then run with no providers configured or connector executable.
use super::history::{QUOTE, START};
use mash_ingest::{
    Chat, NormalizedMessage, SourceIdentity, certificate,
    ingestion::{self, Command, Selection, Stamp, Upload},
};
use mash_model::{
    attachments, message_context::MessageContext, message_origin::MessageOrigin,
    provider::Provider, role::Role, tools::Activity,
};
use mash_server::test_support::Service;

const NOTES: &[u8] = b"fixture notes";
pub(super) const BLOB: &str = "Zml4dHVyZSBub3Rlcw==";

pub(super) async fn history(service: &Service) {
    let provider = Provider::ClaudeCode;
    let version = certificate::interpretation_version(provider);
    let metadata = attachments::Metadata {
        id: "1".repeat(64),
        name: "notes.txt".into(),
        media_type: "text/plain".into(),
        availability: attachments::Availability::Retained,
        bytes: Some(NOTES.len() as u64),
        digest: Some(blake3::hash(NOTES).to_hex().to_string()),
        redacted: true,
    };
    let message = NormalizedMessage {
        source: None,
        id: "fixture-message".into(),
        ordinal: 0,
        context: MessageContext::Linear,
        role: Role::User,
        content: QUOTE.into(),
        dialogue_text: None,
        created_at: Some(START),
        attachments: vec![attachments::Source::Retained {
            metadata: metadata.clone(),
        }],
        tools: Activity::default(),
        origin: MessageOrigin::Person,
    };
    let chat = fixture_chat(provider, &message);
    let commands = [
        Command::StartScan {
            scan: "scan".into(),
            provider,
            interpretation_version: version,
            authoritative: false,
            cutoff_modified_ns: None,
            selection: Selection::Everything,
        },
        Command::BeginSource {
            scan: "scan".into(),
            attempt: "attempt".into(),
            source: ingestion::Source::from_native(provider, &chat.source),
            stamp: Stamp {
                size_bytes: 1,
                modified_ns: 1,
                fingerprint: "fixture".into(),
                interpretation_version: version,
            },
            chat: Box::new(ingestion::Chat::from_parsed(&chat).unwrap()),
            base: None,
        },
        Command::AppendAttachment {
            attempt: "attempt".into(),
            metadata,
            data: BLOB.into(),
        },
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![message],
        },
        // Current main takes Claude ancestry as its own command (the
        // pilot predates the split): the single root message has no parent.
        Command::AppendLineage {
            attempt: "attempt".into(),
            parents: std::collections::BTreeMap::from([("fixture-message".to_owned(), None)]),
        },
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 1,
        },
        Command::FinishScan {
            scan: "scan".into(),
            complete: true,
        },
    ];
    for (index, command) in commands.into_iter().enumerate() {
        let sequence = index as u64 + 1;
        let upload = Upload::new("fixture-seed".into(), sequence, command).unwrap();
        let receipt = service
            .store
            .ingest(&service.identity, &upload)
            .await
            .unwrap();
        assert_eq!(receipt.sequence, sequence);
        assert!(
            matches!(receipt.outcome, ingestion::Outcome::Applied),
            "{receipt:?}"
        );
    }
}

fn fixture_chat(provider: Provider, message: &NormalizedMessage) -> Chat {
    Chat {
        id: "fixture-chat".into(),
        provider,
        source: SourceIdentity::file("fixture"),
        // Current main requires a lineage for Claude chats (the pilot
        // predates that rule): the single root message has no parent.
        claude_lineage: Some(std::collections::BTreeMap::from([(
            "fixture-message".to_owned(),
            None,
        )])),
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some("Shared backend choice".into()),
        created_at: Some(START),
        updated_at: Some(START),
        messages: vec![message.clone()].into(),
    }
}
