use super::{Example, Help};
use crate::views::exact::Intent;
use crate::{GetAttachment, ListAttachments, ListChats, Search, Status, View};
use serde::Serialize;
use serde_json::Value;

pub(super) fn example<T: Serialize>(
    tool: &'static str,
    input: T,
) -> Result<Example, serde_json::Error> {
    let mut arguments = serde_json::to_value(input)?;
    if let Some(fields) = arguments.as_object_mut() {
        fields.retain(|_, value| {
            !value.is_null()
                && value != &Value::Bool(false)
                && !value.as_array().is_some_and(Vec::is_empty)
        });
    }
    Ok(Example { tool, arguments })
}

fn search(query: &str, intent: Intent) -> Search {
    Search {
        detail: crate::core::output::Detail::Compact,
        query: query.into(),
        intent: Some(intent),
        limit: Some(5),
        offset: None,
        unit: Some(crate::search_results::SearchUnit::Chats),
        fusion: None,
        ranking: None,
        vector_policy: None,
        diagnostics: false,
        filters: crate::search_filter::Selection::default(),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "Keep the typed live-help examples together for contract generation."
)]
pub(crate) fn examples() -> Result<Vec<Example>, serde_json::Error> {
    let mut drill = search("Qdrant", Intent::ExactMention);
    drill.unit = Some(crate::search_results::SearchUnit::Messages);
    drill.filters.chat = vec!["RETURNED_CHAT_ID".into()];
    drill.filters.match_mode = crate::views::matching::Mode::Strict;
    let named = crate::chat_catalog::Request {
        title_contains: Some("branding".into()),
        limit: 5,
        ..Default::default()
    };
    let mut machine = search("Qdrant upgrade", Intent::ExactMention);
    machine.filters.node = vec!["MACHINE_ID".into()];
    // The same search, continued from a returned next_offset.
    let mut next_page = search("why we chose Qdrant", Intent::RelatedDiscussion);
    next_page.offset = Some(5);
    let preference = crate::records::Body {
        statement: "Use small focused commits".into(),
        rationale: "Review the cited user reply before establishing this preference".into(),
        review: crate::records::Review::Candidate,
        details: crate::records::Details::Preference {
            state: crate::records::PreferenceState::Active,
            conditions: Vec::new(),
        },
        effective_at: None,
        recorded_by: "YOUR_AGENT_NAME".into(),
        icon: None,
    };
    let citation = |purpose| crate::records::Citation {
        message_id: "RETURNED_USER_MESSAGE_ID".into(),
        session_id: None,
        quote: "EXACT_QUOTE_FROM_VIEW".into(),
        purpose,
        expected_fingerprint: None,
    };
    Ok(vec![
        example(
            "analyze_history",
            serde_json::json!({"request": {
                "action": "project_timeline", "project": "owner/project", "days": 30
            }}),
        )?,
        example(
            "resume_context",
            crate::core::history_evidence::Resume {
                project: Some("owner/project".into()),
                chat: None,
                nodes: None,
                after_ms: None,
                before_ms: None,
            },
        )?,
        example(
            "explain_failure",
            crate::core::history_evidence::Failure {
                chat: crate::core::history_evidence::Chat {
                    chat_id: "RETURNED_CHAT_ID".into(),
                    node: "MACHINE_ID".into(),
                },
                tool: None,
                after_ms: None,
                before_ms: None,
            },
        )?,
        example(
            "decision_history",
            crate::core::history_evidence::DecisionHistory {
                project: Some("owner/project".into()),
                chat: None,
                nodes: None,
                subject: Some("database engine".into()),
                after_ms: None,
                before_ms: None,
            },
        )?,
        example(
            "trace_change",
            crate::core::history_evidence::Trace {
                anchor: crate::core::history_evidence::LookupView {
                    id: "RETURNED_MESSAGE_ID".into(),
                    shared: "MACHINE_ID".into(),
                },
                project: None,
                artifact: None,
                before_ms: None,
            },
        )?,
        example(
            "record",
            crate::record::Record::arguments(&crate::records::Mutation {
                operation_id: "NEW_STABLE_OPERATION_ID".into(),
                change: crate::records::Change::Create {
                    scope: crate::records::Scope::Chat {
                        id: "RETURNED_CHAT_ID".into(),
                    },
                    body: preference.clone(),
                    evidence: vec![citation(crate::records::EvidenceUse::Context)],
                    on_duplicate: crate::records::DuplicatePolicy::Report,
                },
            })?,
        )?,
        example("list_records", crate::records::List::default())?,
        example(
            "get_record_capture",
            crate::records::capture::Request::default(),
        )?,
        example(
            "get_record",
            crate::records::Get {
                id: "RETURNED_RECORD_ID".into(),
                history: true,
                ..Default::default()
            },
        )?,
        example(
            "recall_records",
            crate::records::recall::Request {
                scope: crate::records::Scope::Chat {
                    id: "RETURNED_CHAT_ID".into(),
                },
                query: None,
                file: None,
                include_personal: false,
                include_review: true,
                limit: Some(8),
                byte_budget: None,
                machines: crate::records::recall::Machines::default(),
                format: crate::records::recall::Format::default(),
            },
        )?,
        example(
            "record",
            crate::record::Record::arguments(&crate::records::Mutation {
                operation_id: "NEW_STABLE_REVISE_OPERATION_ID".into(),
                change: crate::records::Change::Revise {
                    scope: None,
                    expected: crate::records::Expected {
                        id: "RETURNED_RECORD_ID".into(),
                        revision: 1,
                    },
                    body: crate::records::Body {
                        review: crate::records::Review::Established,
                        ..preference
                    },
                    evidence: vec![citation(crate::records::EvidenceUse::Endorsement)],
                },
            })?,
        )?,
        example(
            "record",
            crate::record::Record::arguments(&crate::records::Mutation {
                operation_id: "NEW_STABLE_FORGET_OPERATION_ID".into(),
                change: crate::records::Change::Forget {
                    expected: crate::records::Expected {
                        id: "RETURNED_RECORD_ID".into(),
                        revision: 2,
                    },
                },
            })?,
        )?,
        example(
            "search",
            search("why we chose Qdrant", Intent::RelatedDiscussion),
        )?,
        example("search", next_page)?,
        example("search", drill)?,
        example("search", machine)?,
        example(
            "list_chats",
            ListChats {
                detail: crate::core::output::Detail::Compact,
                input: crate::chat_catalog::Request {
                    reference_kind: Some(mash_model::references::Kind::PullRequest),
                    reference_key: Some("example/atlas#42".into()),
                    ..Default::default()
                },
                diagnostics: false,
            },
        )?,
        example(
            "list_chats",
            ListChats {
                detail: crate::core::output::Detail::Compact,
                input: named,
                diagnostics: false,
            },
        )?,
        example(
            "list_chats",
            ListChats {
                detail: crate::core::output::Detail::Compact,
                input: crate::chat_catalog::Request {
                    limit: 5,
                    ..Default::default()
                },
                diagnostics: false,
            },
        )?,
        example(
            "view",
            View {
                id: "RETURNED_MESSAGE_ID".into(),
                context: Some(2),
                shared: None,
            },
        )?,
        example(
            "view",
            View {
                id: "RETURNED_MESSAGE_ID".into(),
                context: Some(2),
                shared: Some("PUBLISHING_NODE_ID".into()),
            },
        )?,
        example(
            "status",
            Status {
                coverage: None,
                detail: crate::core::output::Detail::Extended,
            },
        )?,
        example(
            "list_attachments",
            ListAttachments {
                message_id: "RETURNED_MESSAGE_ID".into(),
                shared: None,
            },
        )?,
        example(
            "get_attachment",
            GetAttachment {
                message_id: "RETURNED_MESSAGE_ID".into(),
                attachment_id: "RETURNED_ATTACHMENT_ID".into(),
                shared: None,
            },
        )?,
        example(
            "help",
            Help {
                tool: Some("search".into()),
                topic: None,
                expected_contract: None,
            },
        )?,
    ])
}
