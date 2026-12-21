//! Service-owned model exchanges followed by canonical report validation.
use super::native::Driver;
use crate::{
    AppError,
    assistant::{Service, model::Transport},
};
use mash_llm::{
    Completion, Message, Tool,
    reflection::{self, Allowance, Turn},
};
use mash_protocol::insights::{
    document_sections::{Lookup, Page, SectionResult},
    documents::{PreparedDocument, ReportSectionKind},
};

struct Session<'a> {
    driver: &'a Driver<'a>,
    prepared: &'a PreparedDocument,
    page: &'a Page,
    kind: ReportSectionKind,
    model: Service,
    tools: [Tool; 1],
}

pub(in crate::insights) async fn write(
    driver: &Driver<'_>,
    prepared: &PreparedDocument,
    page: &Page,
    kind: ReportSectionKind,
    model: Service,
    mut allowance: Allowance<'_>,
) -> Result<SectionResult, AppError> {
    if page.context.chats.is_empty() {
        return Err(AppError::usage(
            "This report has no citable chats in its selected period.",
        ));
    }
    allowance.tokens = allowance.tokens.min(model.config.reflection_max_tokens);
    let opening = reflection::opening(&page.context, kind)?;
    let session = Session {
        driver,
        prepared,
        page,
        kind,
        model,
        tools: [reflection::lookup_tool()?],
    };
    reflection::write(
        &session,
        opening,
        allowance,
        |session, messages, tokens, look| Box::pin(session.exchange(messages, tokens, look)),
        |session, request| Box::pin(session.lookup(request)),
        |session, text| Box::pin(session.save(text)),
    )
    .await
}

impl Session<'_> {
    async fn exchange(
        &self,
        messages: &[Message],
        tokens: u32,
        look: bool,
    ) -> Result<Turn, AppError> {
        reflection::check_input(messages)?;
        let config = &self.model.config;
        let response = mash_llm::section_on(
            &config.base_url,
            &self.model.token,
            Completion {
                model: config.reflection_model(),
                messages,
                tools: &self.tools,
                tool_choice: if look { "auto" } else { "none" },
                stream: false,
                max_tokens: tokens,
                reasoning: config.reasoning(),
            },
            reflection::section_schema(self.kind)?,
            Transport {
                app: self.driver.app.clone(),
                identity: self.driver.identity.clone(),
                service: self.model.clone(),
                max_request: 2 * reflection::MAX_INPUT,
                session_id: None,
            },
        )
        .await?;
        reflection::read_turn(&response)
    }

    async fn lookup(&self, request: Lookup) -> Result<String, AppError> {
        let found = self
            .driver
            .lookup(self.prepared, self.page, request)
            .await?;
        serde_json::to_string(&found).map_err(|_| AppError::internal("encode report lookup"))
    }

    async fn save(&self, text: &str) -> Result<SectionResult, AppError> {
        let draft = reflection::measured(text, self.kind, &self.page.context)?;
        self.driver
            .write(
                self.prepared,
                self.page,
                draft,
                self.model.config.reflection_model(),
            )
            .await
    }
}
