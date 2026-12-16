//! Catalogue semantics survive service-owned history and provider contributions.
use super::*;
use mash_model::provider::Provider;
use mash_silver::{
    enrichment::{Evidence, Origin, SourceField, TimestampField, TimestampOrigin, Timestamps},
    ingestion::Chat,
};
use mash_storage::chat_catalog::{Direction, Page, Request, Sort};

fn timestamp(provider: Provider, created: bool) -> TimestampOrigin {
    let field = match (provider, created) {
        (Provider::Codex, true) => TimestampField::ThreadCreatedAtMs,
        (Provider::Codex, false) => TimestampField::ThreadUpdatedAtMs,
        (Provider::Opencode, true) => TimestampField::SessionTimeCreated,
        (Provider::Opencode, false) => TimestampField::SessionTimeUpdated,
        _ => return TimestampOrigin::Unknown,
    };
    TimestampOrigin::SourceMetadata {
        field,
        rule_version: 1,
    }
}

async fn seed(service: &Service) {
    let mut sequence = 0;
    for (id, provider, title, created, updated) in [
        ("a", Provider::Codex, Some("Alpha"), Some(1000), Some(3000)),
        ("b", Provider::Cursor, Some("Beta"), Some(2000), Some(2000)),
        ("c", Provider::Codex, Some("Alpha"), Some(1000), Some(3000)),
        (
            "d",
            Provider::Opencode,
            Some("100%_literal"),
            Some(3000),
            Some(1000),
        ),
        ("e", Provider::Codex, None, None, None),
    ] {
        super::native::seed_chat(
            service,
            provider,
            Chat {
                delivery: None,
                id: id.into(),
                source_session: None,
                title: title.map(str::to_owned),
                project: None,
                main_project: None,
                repository: None,
                created_at: created,
                updated_at: updated,
                subagent: None,
                ssh_copy: false,
                started: mash_model::chat_start::ChatStart::default(),
                enrichment: Evidence {
                    version: 1,
                    title: title.map(|_| match provider {
                        Provider::Opencode => Origin::SourceMetadata {
                            field: SourceField::SessionTitle,
                        },
                        _ => Origin::Unknown,
                    }),
                    project: None,
                    repository: None,
                    timestamps: Some(Timestamps {
                        created_at: created.map(|_| timestamp(provider, true)),
                        updated_at: updated.map(|_| timestamp(provider, false)),
                    }),
                },
            },
            Vec::new(),
            &mut sequence,
        )
        .await;
    }
}

async fn page(service: &Service, token: &str, request: &Request) -> Page {
    service.json("chats", token, request).await
}

async fn ordering(service: &Service) {
    for (sort, direction, expected) in [
        (
            Sort::UpdatedAt,
            Direction::Asc,
            vec!["d", "b", "a", "c", "e"],
        ),
        (
            Sort::UpdatedAt,
            Direction::Desc,
            vec!["a", "c", "b", "d", "e"],
        ),
        (
            Sort::CreatedAt,
            Direction::Asc,
            vec!["a", "c", "b", "d", "e"],
        ),
        (
            Sort::CreatedAt,
            Direction::Desc,
            vec!["d", "b", "a", "c", "e"],
        ),
        (Sort::Title, Direction::Asc, vec!["d", "a", "c", "b", "e"]),
        (Sort::Title, Direction::Desc, vec!["b", "a", "c", "d", "e"]),
    ] {
        let mut ids = Vec::new();
        for offset in [0, 2, 4] {
            let result = page(
                service,
                FIRST,
                &Request {
                    sort,
                    direction,
                    limit: 2,
                    offset,
                    ..Default::default()
                },
            )
            .await;
            assert_eq!(
                result.next_offset,
                if offset < 4 { Some(offset + 2) } else { None }
            );
            assert!(result.chats.iter().all(|chat| chat.node_id == "first"));
            ids.extend(result.chats.into_iter().map(|chat| chat.chat_id));
        }
        assert_eq!(ids, expected);
    }
}

async fn filtering(service: &Service) {
    let filtered = page(
        service,
        FIRST,
        &Request {
            provider: vec![Provider::Codex, Provider::Cursor],
            title_contains: Some("aLPha".into()),
            after: Some(3),
            before: Some(4),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(filtered.chats.len(), 2);
    assert!(
        page(service, OTHER, &Request::default())
            .await
            .chats
            .is_empty()
    );
    let exclude_self = Request {
        exclude_self: true,
        ..Default::default()
    };
    assert!(page(service, FIRST, &exclude_self).await.chats.is_empty());
    assert_eq!(page(service, SECOND, &exclude_self).await.chats.len(), 5);
    let nonexistent = page(
        service,
        FIRST,
        &Request {
            node: vec!["unknown".into()],
            ..Default::default()
        },
    )
    .await;
    assert!(nonexistent.chats.is_empty());
    let literal = page(
        service,
        FIRST,
        &Request {
            title_contains: Some("%_".into()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(literal.chats.len(), 1);
    assert_eq!(literal.chats[0].chat_id, "d");
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_catalog_orders_pages_and_filters_metadata_only_chats() {
    let service = Service::start();
    seed(&service).await;
    ordering(&service).await;
    filtering(&service).await;
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_catalog_rejects_unauthorized_and_invalid_requests() {
    let service = Service::start();
    assert_eq!(
        service
            .post("chats", "wrong-token", &serde_json::json!({}))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    for (invalid, expected) in [
        (serde_json::json!({"limit":0}), StatusCode::BAD_REQUEST),
        (serde_json::json!({"offset":10001}), StatusCode::BAD_REQUEST),
        (
            serde_json::json!({"sort":"random"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            serde_json::json!({"extra":true}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (serde_json::json!({"after":-1}), StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(
            service.post("chats", FIRST, &invalid).await.status(),
            expected
        );
    }
    service.cleanup().await;
}
