//! Typed remote history used to verify MCP presentation and request forwarding.
use super::*;
use crate::shared::protocol::{ChatPage, HistoryWindow, View};

pub(super) async fn start(directory: &std::path::Path) -> service::Fixture {
    let router = axum::Router::new()
        .route("/v1/chats", axum::routing::post(chats))
        .route("/v1/view", axum::routing::post(view))
        .route("/v1/chat", axum::routing::post(chat))
        .route(
            "/v1/search",
            axum::routing::post(|| async { axum::http::StatusCode::BAD_GATEWAY }),
        );
    service::Fixture::start(directory, router, "").await
}

async fn chat(axum::Json(request): axum::Json<ChatPage>) -> axum::Json<HistoryWindow> {
    assert_eq!(request.node_id, "machine");
    assert_eq!(request.limit, 1);
    if request.chat_id == "log-rotation" {
        return view(axum::Json(View {
            node_id: request.node_id,
            id: "first-message".into(),
            context: 0,
            content: crate::storage::MessageContent::Canonical,
        }))
        .await;
    }
    axum::Json(HistoryWindow {
        chat: (request.chat_id == "empty-chat").then_some(crate::storage::ChatWindow {
            chat_id: request.chat_id,
            message_count: 0,
            omitted_before: 0,
            omitted_after: 0,
        }),
        messages: Vec::new(),
    })
}

async fn chats() -> axum::Json<crate::chat_catalog::Page> {
    axum::Json(crate::chat_catalog::Page {
        chats: [
            ("log-rotation", Some("first-message")),
            ("empty-chat", None),
        ]
        .into_iter()
        .map(|(id, first)| crate::chat_catalog::Chat {
            chat_id: id.into(),
            provider: Provider::Codex,
            node_id: "machine".into(),
            metadata: crate::search_results::ChatMetadata {
                title: Some(format!("{id} title")),
                created_at: Some(1),
                updated_at: Some(5),
                ..Default::default()
            },
            first_message_id: first.map(str::to_owned),
            subagents: 0,
            references: Vec::new(),
        })
        .collect(),
        next_offset: None,
    })
}

async fn view(axum::Json(request): axum::Json<View>) -> axum::Json<HistoryWindow> {
    assert_eq!(request.node_id, "machine");
    let names = ["first-message", "second-message"];
    let Some(anchor) = names.iter().position(|name| *name == request.id) else {
        return axum::Json(HistoryWindow {
            chat: None,
            messages: Vec::new(),
        });
    };
    let start = anchor.saturating_sub(request.context as usize);
    let end = (anchor + request.context as usize + 1).min(names.len());
    axum::Json(HistoryWindow {
        chat: Some(crate::storage::ChatWindow {
            chat_id: "log-rotation".into(),
            message_count: 2,
            omitted_before: start as u64,
            omitted_after: (names.len() - end) as u64,
        }),
        messages: (start..end)
            .map(|ordinal| crate::storage::Message {
                source: None,
                id: names[ordinal].into(),
                ordinal: i64::try_from(ordinal).unwrap(),
                role: crate::role::Role::User,
                content: format!("{} text", names[ordinal]),
                dialogue: None,
                created_at: Some(i64::try_from(ordinal).unwrap() + 1),
                attachments: Vec::new(),
                tools: crate::tools::Activity::default(),
            })
            .collect(),
    })
}
