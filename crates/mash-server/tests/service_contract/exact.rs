//! Literal verification applies filters and visibility before bounded result limits.
use super::*;
use mash_ingest::{
    NormalizedMessage,
    enrichment::{Evidence, Origin, SourceField, Timestamps},
    ingestion::Chat,
};
use mash_model::{
    message_context::MessageContext, provider::Provider, role::Role, tools::Activity,
};
use mash_search::views::exact::Intent;
use mash_storage::search_filter::{Filter, Selection};

fn row(id: &str, ordinal: i64, content: &str, created_at: Option<i64>) -> NormalizedMessage {
    NormalizedMessage {
        source: None,
        id: id.into(),
        ordinal,
        role: Role::User,
        context: MessageContext::Linear,
        content: content.into(),
        dialogue_text: Some(content.into()),
        created_at,
        attachments: Vec::new(),
        tools: Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    }
}

async fn seed(service: &Service, messages: Vec<NormalizedMessage>) {
    super::native::seed_chat(
        service,
        Provider::Codex,
        Chat {
            delivery: None,
            id: "conversation".into(),
            source_session: None,
            title: Some("title-only-marker".into()),
            project: Some("/work/mash".into()),
            main_project: None,
            repository: Some("repo://mash".into()),
            created_at: None,
            updated_at: None,
            subagent: None,
            ssh_copy: false,
            started: mash_model::chat_start::ChatStart::default(),
            enrichment: Evidence {
                version: 1,
                title: Some(Origin::Unknown),
                project: Some(Origin::SourceMetadata {
                    field: SourceField::Cwd,
                }),
                repository: Some(Origin::Unknown),
                timestamps: Some(Timestamps {
                    created_at: None,
                    updated_at: None,
                }),
            },
        },
        messages,
        &mut 0,
    )
    .await;
}

fn query(text: &str, filter: Filter) -> protocol::Search {
    protocol::Search {
        intent: Intent::ExactMention,
        match_mode: mash_search::views::matching::Mode::Strict,
        unit: mash_storage::search_results::SearchUnit::Messages,
        query: text.into(),
        generation: String::new(),
        vector: Vec::new(),
        vector_policy: None,
        provider: None,
        days: None,
        exclude_self: false,
        filter: Some(filter),
    }
}

fn rows() -> Vec<NormalizedMessage> {
    let mut messages: Vec<_> = (0..1100)
        .map(|id| row(&format!("noise-{id}"), id, "voyage code 4", Some(id)))
        .collect();
    for (id, content, time) in [
        ("old", "use voyage-code-4", Some(1000)),
        ("recent", "use VOYAGE-code-4", Some(2000)),
        ("undated", "use voyage-code-4 without a timestamp", None),
        ("suffix", "voyage-code-40 voyage-code-4-v2", Some(3000)),
        ("cpp", "use C++", Some(1000)),
        ("cpp-decoy", "use C++20", Some(1000)),
        ("overlap", "xfoo foo foo", Some(1000)),
        ("phrase", "connection pool", Some(1000)),
        ("phrase-decoy", "connection  pool", Some(1000)),
        ("for", "for loops in Rust", Some(1000)),
    ] {
        let content = if id == "recent" {
            format!(
                "voyage-code-40 {} ({content}) {}",
                "🦀 ".repeat(1200),
                "界".repeat(1200)
            )
        } else {
            content.to_owned()
        };
        messages.push(row(
            id,
            i64::try_from(messages.len()).unwrap(),
            &content,
            time,
        ));
    }
    for index in 0..60 {
        let mut tool = row(
            &format!("tool-{index}"),
            i64::try_from(messages.len()).unwrap(),
            "hidden-output-marker voyage-code-4",
            Some(10000 + index),
        );
        tool.role = Role::Tool;
        messages.push(tool);
    }
    messages
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_exact_search_verifies_literals_before_limits_and_combines_filters() {
    let service = Service::start();
    seed(&service, rows()).await;
    for (text, expected) in [
        ("voyage-code-4", 3),
        ("\"voyage-code-4\"", 3),
        ("C++", 1),
        ("\"foo foo\"", 1),
        ("\"connection pool\"", 1),
        ("for", 1),
        ("hidden-output-marker", 0),
        ("title-only-marker", 0),
    ] {
        let result: protocol::Candidates = service
            .json(
                "search",
                SECOND,
                &query(text, Filter::Provider(vec![Provider::Codex])),
            )
            .await;
        assert_eq!(result.lexical.len(), expected, "{text}");
        assert!(result.semantic.is_empty() && result.documents.is_empty());
        assert!(
            result
                .lexical
                .iter()
                .all(|hit| hit.semantic_score.is_none() && hit.rerank_score.is_none())
        );
    }
    let filter = Selection {
        provider: vec![Provider::Codex],
        node: vec!["first".into()],
        chat: vec!["conversation".into()],
        role: vec![Role::User],
        project: vec!["/work/mash".into()],
        repository: vec!["repo://mash".into()],
        after: Some(2),
        before: Some(3),
        ..Default::default()
    }
    .resolve("first")
    .unwrap()
    .filter;
    let request = query("voyage-code-4", filter);
    let result: protocol::Candidates = service.json("search", FIRST, &request).await;
    assert_eq!(
        result
            .lexical
            .iter()
            .map(|hit| hit.id.as_str())
            .collect::<Vec<_>>(),
        ["recent"]
    );
    let other: protocol::Candidates = service.json("search", OTHER, &request).await;
    assert!(other.lexical.is_empty());
    let excluded: protocol::Candidates = service
        .json(
            "search",
            FIRST,
            &protocol::Search {
                exclude_self: true,
                ..request
            },
        )
        .await;
    assert!(excluded.lexical.is_empty());
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_exact_search_rejects_broad_scans_and_recovers_with_time_filter() {
    let service = Service::start();
    let messages = (0..=10_000)
        .map(|index| {
            row(
                &format!("budget-{index}"),
                index,
                if index == 10_000 {
                    "use voyage-code-4"
                } else {
                    "voyage code 4"
                },
                Some(index),
            )
        })
        .collect();
    seed(&service, messages).await;
    let broad = service
        .post(
            "search",
            FIRST,
            &query("voyage-code-4", Filter::All(Vec::new())),
        )
        .await;
    assert_eq!(broad.status(), StatusCode::BAD_REQUEST);
    let body: serde_json::Value = broad.json().await.unwrap();
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("budget")
    );
    let narrow: protocol::Candidates = service
        .json("search", FIRST, &query("voyage-code-4", Filter::After(10)))
        .await;
    assert_eq!(
        narrow
            .lexical
            .iter()
            .map(|hit| hit.id.as_str())
            .collect::<Vec<_>>(),
        ["budget-10000"]
    );
    service.cleanup().await;
}
