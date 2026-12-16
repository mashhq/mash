//! Provider identity, group scoping and canonical context through production HTTP.
use super::*;
use mash_model::{message_context::MessageContext, provider::Provider, role::Role};
use mash_silver::{
    NormalizedMessage,
    ingestion::{Chat, Source, Stamp},
};

async fn seed(service: &Service, provider: Provider, sequence: &mut u64) {
    let chat_id = provider.as_str();
    let messages = [
        ("question", Role::User, "providerneedle canonical dialogue"),
        ("answer", Role::Assistant, "providerneedle assistant answer"),
        ("tool", Role::Tool, "toolonlycanary raw output"),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (id, role, content))| NormalizedMessage {
        source: None,
        id: format!("{chat_id}-{id}"),
        ordinal: i64::try_from(index).unwrap(),
        role,
        context: MessageContext::Linear,
        content: content.into(),
        dialogue_text: None,
        created_at: None,
        attachments: Vec::new(),
        tools: mash_model::tools::Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    })
    .collect();
    seed_messages(service, provider, chat_id, messages, sequence).await;
}

pub(super) async fn seed_messages(
    service: &Service,
    provider: Provider,
    chat_id: &str,
    messages: Vec<NormalizedMessage>,
    sequence: &mut u64,
) {
    seed_chat(
        service,
        provider,
        Chat {
            delivery: None,
            id: chat_id.into(),
            source_session: Some(format!("native-{chat_id}")),
            title: None,
            project: None,
            main_project: None,
            repository: None,
            created_at: None,
            updated_at: None,
            subagent: None,
            ssh_copy: false,
            started: mash_model::chat_start::ChatStart::default(),
            enrichment: mash_silver::enrichment::Evidence {
                version: 1,
                title: None,
                project: None,
                repository: None,
                timestamps: Some(mash_silver::enrichment::Timestamps {
                    created_at: None,
                    updated_at: None,
                }),
            },
        },
        messages,
        sequence,
    )
    .await;
}

pub(super) async fn seed_chat(
    service: &Service,
    provider: Provider,
    chat: Chat,
    messages: Vec<NormalizedMessage>,
    sequence: &mut u64,
) {
    let attempt = format!("source-{}-{sequence}", chat.id);
    let version = mash_silver::certificate::interpretation_version(provider);
    let count = u64::try_from(messages.len()).unwrap();
    let mut commands = vec![
        Command::StartScan {
            scan: attempt.clone(),
            provider,
            interpretation_version: version,
            authoritative: false,
            cutoff_modified_ns: None,
            selection: mash_silver::ingestion::Selection::Everything,
        },
        Command::BeginSource {
            base: None,
            scan: attempt.clone(),
            attempt: attempt.clone(),
            source: Source {
                provider,
                key: blake3::hash(chat.id.as_bytes()).to_hex().to_string(),
            },
            stamp: Stamp {
                size_bytes: 1,
                modified_ns: 1,
                fingerprint: "version-one".into(),
                interpretation_version: version,
            },
            chat: Box::new(chat),
        },
    ];
    for (index, chunk) in messages.chunks(1024).enumerate() {
        commands.push(Command::AppendMessages {
            attempt: attempt.clone(),
            offset: u64::try_from(index * 1024).unwrap(),
            messages: chunk.to_vec(),
        });
    }
    if provider == Provider::ClaudeCode {
        let mut parents = mash_silver::claude::Lineage::new();
        let mut previous = None;
        for message in &messages {
            parents.insert(message.id.clone(), previous.replace(message.id.clone()));
        }
        commands.push(Command::AppendLineage {
            attempt: attempt.clone(),
            parents,
        });
    }
    commands.extend([
        Command::CommitSource {
            attempt: attempt.clone(),
            messages: count,
        },
        Command::FinishScan {
            scan: attempt,
            complete: true,
        },
    ]);
    for command in commands {
        *sequence += 1;
        service
            .upload(
                FIRST,
                &Upload::new("provider-contract".into(), *sequence, command).unwrap(),
            )
            .await;
    }
}

fn search(query: &str) -> protocol::Search {
    protocol::Search {
        intent: mash_search::views::exact::Intent::ExactMention,
        match_mode: mash_search::views::matching::Mode::Strict,
        unit: mash_storage::search_results::SearchUnit::Messages,
        query: query.into(),
        vector_policy: None,
        vector: Vec::new(),
        generation: String::new(),
        provider: None,
        days: None,
        exclude_self: false,
        filter: None,
    }
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_every_provider_preserves_identity_dialogue_and_tool_context() {
    let service = Service::start();
    let mut sequence = 0;
    for provider in Provider::ALL {
        seed(&service, *provider, &mut sequence).await;
    }
    let own: Vec<mash_storage::chat_catalog::Chat> = service
        .get("catalog", FIRST)
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(own.len(), Provider::ALL.len());
    let outsider: Vec<mash_storage::chat_catalog::Chat> = service
        .get("catalog", OTHER)
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(outsider.is_empty());
    for provider in Provider::ALL {
        for direct in [true, false] {
            let mut query = search("providerneedle");
            query.provider = direct.then_some(*provider);
            query.filter =
                (!direct).then(|| mash_storage::search_filter::Filter::Provider(vec![*provider]));
            let found: protocol::Candidates = service.json("search", SECOND, &query).await;
            assert_eq!(found.lexical.len(), 2, "{provider}");
            assert!(found.semantic.is_empty());
            assert!(found.lexical.iter().all(|hit| hit.provider == *provider
                && hit.chat_id == provider.as_str()
                && hit.node_id.as_deref() == Some("first")));
            let outside: protocol::Candidates = service.json("search", OTHER, &query).await;
            assert!(outside.lexical.is_empty());
        }
        let window: protocol::HistoryWindow = service
            .json(
                "view",
                SECOND,
                &protocol::View {
                    node_id: "first".into(),
                    id: format!("{provider}-tool"),
                    context: 0,
                    content: mash_storage::storage::MessageContent::Canonical,
                },
            )
            .await;
        assert_eq!(window.messages.len(), 1);
        assert_eq!(window.messages[0].content, "toolonlycanary raw output");
        assert_eq!(window.chat.unwrap().message_count, 3);
    }
    let tools: protocol::Candidates = service
        .json("search", FIRST, &search("toolonlycanary"))
        .await;
    assert!(tools.lexical.is_empty());
    let mut excluded = search("providerneedle");
    excluded.exclude_self = true;
    let found: protocol::Candidates = service.json("search", FIRST, &excluded).await;
    assert!(found.lexical.is_empty());
    let peer: protocol::Candidates = service.json("search", SECOND, &excluded).await;
    assert_eq!(peer.lexical.len(), Provider::ALL.len() * 2);
    service.cleanup().await;
}
