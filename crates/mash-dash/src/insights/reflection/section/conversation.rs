//! Bounded section writing with scoped lookups and one correction.
use super::super::model as exchange;
use crate::{
    AppError, Dash,
    assistant::{Message, Tool},
    insights::documents,
};
use mash_app::{
    core::insights::{self, document_lookups, document_sections, documents::ReportSectionKind},
    model::reflection::{self, Allowance, Turn, lookup_tool, measured, opening},
};

pub(in crate::insights) use reflection::FreshConversation;

pub(in crate::insights) async fn write(
    state: &Dash,
    page: &documents::Page,
    kind: ReportSectionKind,
) -> Result<document_sections::SectionResult, AppError> {
    write_bounded(state, page, kind, 100_000, 10, None).await
}

pub(in crate::insights) async fn write_bounded(
    state: &Dash,
    page: &documents::Page,
    kind: ReportSectionKind,
    tokens: u32,
    lookups: usize,
    fresh: Option<&mut FreshConversation>,
) -> Result<document_sections::SectionResult, AppError> {
    if page.data.context.chats.is_empty() {
        return Err(AppError::usage(
            "This report has no citable chats in its selected period.",
        ));
    }
    let scored = super::scoring::prepare(state, page).await?;
    let page = scored.as_ref().unwrap_or(page);
    let (_, assistant, token) = crate::insights::assistant(state).await?;
    let opening = opening(&page.data.context, kind)?;
    let tools = [lookup_tool()?];
    let allowance = Allowance {
        tokens: assistant.reflection_max_tokens().min(tokens),
        lookups,
        fresh,
    };
    let session = Session {
        state,
        page,
        kind,
        assistant,
        token,
        tools,
    };
    reflection::write(
        &session,
        opening,
        allowance,
        |session, messages, tokens, look| Box::pin(session.exchange(messages, tokens, look)),
        |session, request| Box::pin(lookup(session.state, session.page, request)),
        |session, text| {
            Box::pin(save(
                session.state,
                session.page,
                session.kind,
                text,
                session.assistant.reflection_model(),
            ))
        },
    )
    .await
}

struct Session<'a> {
    state: &'a Dash,
    page: &'a documents::Page,
    kind: ReportSectionKind,
    assistant: mash_app::config::Assistant,
    token: String,
    tools: [Tool; 1],
}

impl Session<'_> {
    async fn exchange(
        &self,
        messages: &[Message],
        tokens: u32,
        look: bool,
    ) -> Result<Turn, AppError> {
        exchange::section_exchange(
            &self.assistant,
            &self.token,
            messages,
            self.kind,
            tokens,
            &self.tools,
            look,
        )
        .await
    }
}

async fn lookup(
    state: &Dash,
    page: &documents::Page,
    lookup: document_lookups::Lookup,
) -> Result<String, AppError> {
    let response = documents::execute(
        state,
        insights::Request::DocumentLookup(Box::new(document_lookups::Request {
            prepared: page.prepared.clone(),
            lookup,
            expected_source_revision: page.data.context.source_revision.clone(),
            expected_history_fingerprint: page.data.context.history_fingerprint.clone(),
        })),
    )
    .await?;
    let insights::Response::DocumentLookup(found) = response else {
        return Err(AppError::internal("unexpected report lookup answer"));
    };
    serde_json::to_string(&found).map_err(|_| AppError::internal("encode report lookup"))
}

async fn save(
    state: &Dash,
    page: &documents::Page,
    kind: ReportSectionKind,
    text: &str,
    model: &str,
) -> Result<document_sections::SectionResult, AppError> {
    let draft = measured(text, kind, &page.data.context)?;
    let response = documents::execute(
        state,
        insights::Request::DocumentSection(Box::new(document_sections::Write {
            prepared: page.prepared.clone(),
            draft,
            model: model.into(),
            expected_history_fingerprint: page.data.context.history_fingerprint.clone(),
            expected_source_revision: page.data.context.source_revision.clone(),
            expected_memory_fingerprint: page.data.memory_fingerprint.clone(),
        })),
    )
    .await?;
    let insights::Response::DocumentSection(saved) = response else {
        return Err(AppError::internal("unexpected report section answer"));
    };
    Ok(*saved)
}
