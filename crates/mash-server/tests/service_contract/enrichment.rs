//! Canonical provenance is validated before source replacement and survives read boundaries.
use super::*;
use mash_model::{message_context::MessageContext, provider::Provider, role::Role};
use mash_silver::{
    NormalizedMessage,
    enrichment::{
        Boundary, Evidence, Origin, SourceField, TimestampField, TimestampOrigin, Timestamps,
    },
    ingestion::Chat,
};

fn chat(provider: Provider) -> Chat {
    let native = provider == Provider::Opencode;
    let title = if native {
        Origin::SourceMetadata {
            field: SourceField::SessionTitle,
        }
    } else {
        Origin::FirstVisibleUserMessage {
            message_id: "message".into(),
            rule_version: 1,
        }
    };
    let timestamp = |created| {
        if native {
            TimestampOrigin::SourceMetadata {
                field: if created {
                    TimestampField::SessionTimeCreated
                } else {
                    TimestampField::SessionTimeUpdated
                },
                rule_version: 1,
            }
        } else {
            TimestampOrigin::MessageBoundary {
                message_id: "message".into(),
                selection: if created {
                    Boundary::Minimum
                } else {
                    Boundary::Maximum
                },
                rule_version: 1,
            }
        }
    };
    Chat {
        delivery: None,
        id: "conversation".into(),
        source_session: None,
        title: Some("hello enriched history".into()),
        project: Some("/work/mash".into()),
        main_project: None,
        repository: Some("/work/repository".into()),
        created_at: Some(1000),
        updated_at: Some(1000),
        subagent: None,
        ssh_copy: false,
        started: mash_model::chat_start::ChatStart::default(),
        enrichment: Evidence {
            version: 1,
            title: Some(title),
            project: Some(Origin::SourceMetadata {
                field: if native {
                    SourceField::SessionDirectory
                } else {
                    SourceField::Cwd
                },
            }),
            repository: Some(if native {
                Origin::SourceMetadata {
                    field: SourceField::ProjectWorktree,
                }
            } else {
                Origin::Unknown
            }),
            timestamps: Some(Timestamps {
                created_at: Some(timestamp(true)),
                updated_at: Some(timestamp(false)),
            }),
        },
    }
}

fn message() -> NormalizedMessage {
    NormalizedMessage {
        source: None,
        id: "message".into(),
        ordinal: 0,
        role: Role::User,
        context: MessageContext::Linear,
        content: "hello enriched history".into(),
        dialogue_text: None,
        created_at: Some(1000),
        attachments: Vec::new(),
        tools: mash_model::tools::Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    }
}

async fn metadata(service: &Service) -> mash_storage::chat_catalog::Chat {
    let page: mash_storage::chat_catalog::Page = service
        .json(
            "chats",
            FIRST,
            &mash_storage::chat_catalog::Request::default(),
        )
        .await;
    assert_eq!(page.chats.len(), 1);
    page.chats.into_iter().next().unwrap()
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_enrichment_origins_survive_catalog_search_and_clear_on_replacement() {
    for provider in [Provider::Codex, Provider::ClaudeCode, Provider::Opencode] {
        let service = Service::start();
        let mut sequence = 0;
        let mut source = chat(provider);
        let expected = source.enrichment.clone();
        super::native::seed_chat(
            &service,
            provider,
            source.clone(),
            vec![message()],
            &mut sequence,
        )
        .await;
        assert_eq!(
            metadata(&service).await.metadata.enrichment,
            Some(expected.clone())
        );
        let found: protocol::Candidates = service
            .json(
                "search",
                SECOND,
                &serde_json::json!({
                    "query":"hello", "intent":"exact-mention", "vector":[], "generation":""
                }),
            )
            .await;
        assert_eq!(found.lexical.len(), 1);
        assert_eq!(found.lexical[0].metadata.enrichment, Some(expected));

        source.title = Some(String::new());
        super::native::seed_chat(
            &service,
            provider,
            source.clone(),
            vec![message()],
            &mut sequence,
        )
        .await;
        assert_eq!(metadata(&service).await.metadata.title.as_deref(), Some(""));

        source.title = None;
        source.project = None;
        source.repository = None;
        source.created_at = None;
        source.updated_at = None;
        source.enrichment = Evidence {
            version: 1,
            title: None,
            project: None,
            repository: None,
            timestamps: Some(Timestamps {
                created_at: None,
                updated_at: None,
            }),
        };
        super::native::seed_chat(
            &service,
            provider,
            source.clone(),
            vec![message()],
            &mut sequence,
        )
        .await;
        let current = metadata(&service).await.metadata;
        assert!(
            current.title.is_none() && current.project.is_none() && current.repository.is_none()
        );
        assert!(current.created_at.is_none() && current.updated_at.is_none());
        assert_eq!(current.enrichment, Some(source.enrichment));
        service.cleanup().await;
    }
}

fn invalid_headers() -> Vec<Command> {
    let mut invalid = Vec::new();
    for field in ["title", "project", "repository", "created", "updated"] {
        for missing_origin in [false, true] {
            let mut command = super::ingestion::begin();
            let Command::BeginSource { chat, .. } = &mut command else {
                unreachable!()
            };
            chat.repository = Some("/work/repository".into());
            chat.enrichment.repository = Some(Origin::Unknown);
            match (field, missing_origin) {
                ("title", true) => chat.enrichment.title = None,
                ("title", false) => chat.title = None,
                ("project", true) => chat.enrichment.project = None,
                ("project", false) => chat.project = None,
                ("repository", true) => chat.enrichment.repository = None,
                ("repository", false) => chat.repository = None,
                ("created", true) => chat.enrichment.timestamps.as_mut().unwrap().created_at = None,
                ("created", false) => chat.created_at = None,
                ("updated", true) => chat.enrichment.timestamps.as_mut().unwrap().updated_at = None,
                ("updated", false) => chat.updated_at = None,
                _ => unreachable!(),
            }
            invalid.push(command);
        }
    }
    for (id, version) in [
        (String::new(), 1),
        ("x".repeat(4097), 1),
        ("question".into(), 2),
    ] {
        let mut command = super::ingestion::begin();
        let Command::BeginSource { chat, .. } = &mut command else {
            unreachable!()
        };
        chat.enrichment.timestamps.as_mut().unwrap().created_at =
            Some(TimestampOrigin::MessageBoundary {
                message_id: id.clone(),
                selection: Boundary::Minimum,
                rule_version: version,
            });
        invalid.push(command);
        let mut command = super::ingestion::begin();
        let Command::BeginSource { chat, .. } = &mut command else {
            unreachable!()
        };
        chat.enrichment.title = Some(Origin::FirstVisibleUserMessage {
            message_id: id,
            rule_version: version,
        });
        invalid.push(command);
    }
    let mut command = super::ingestion::begin();
    let Command::BeginSource { chat, .. } = &mut command else {
        unreachable!()
    };
    chat.enrichment.version = 2;
    invalid.push(command);
    invalid
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_invalid_enrichment_preserves_history_revision_and_next_sequence() {
    let service = Service::start();
    super::ingestion::seed(&service).await;
    let before = metadata(&service).await;
    let revision: serde_json::Value = service.get("freshness", FIRST).await.json().await.unwrap();
    for command in invalid_headers() {
        // Compute a valid digest for intentionally invalid metadata, so the route
        // exercises evidence validation after authenticating the upload envelope.
        let upload = Upload {
            version: 1,
            instance: "http-installation".into(),
            sequence: 5,
            digest: blake3::hash(&serde_json::to_vec(&command).unwrap())
                .to_hex()
                .to_string(),
            command,
        };
        let response = service.post("ingestion", FIRST, &upload).await;
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "{:?}",
            upload.command
        );
        let error: mash_model::AppError = response.json().await.unwrap();
        assert!(
            error.error.message.contains("metadata evidence"),
            "{error:?}"
        );
        assert_eq!(
            serde_json::to_value(metadata(&service).await).unwrap(),
            serde_json::to_value(&before).unwrap()
        );
        let current: serde_json::Value =
            service.get("freshness", FIRST).await.json().await.unwrap();
        assert_eq!(current, revision);
    }
    service
        .upload(
            FIRST,
            &super::ingestion::upload(5, super::ingestion::begin()),
        )
        .await;
    service
        .upload(
            FIRST,
            &super::ingestion::upload(6, super::ingestion::append()),
        )
        .await;
    service
        .upload(
            FIRST,
            &super::ingestion::upload(7, super::ingestion::commit()),
        )
        .await;
    assert_eq!(
        serde_json::to_value(metadata(&service).await).unwrap(),
        serde_json::to_value(before).unwrap()
    );
    service.cleanup().await;
}
