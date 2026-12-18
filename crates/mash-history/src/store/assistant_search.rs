//! Search for service-owned conversations under the calling machine's identity.
use super::{Identity, Store, protocol};
use crate::{AppError, redaction::Policy};
use futures_util::{StreamExt, stream};
use mash_protocol::shared::{
    self,
    exact::finish_exact,
    retrieval::{CONTEXT_DEADLINE, ContextDocuments, prepare_search, rank_candidates},
};
use mash_search::{
    config::Reranking,
    semantic::Models,
    views::{
        config::Options,
        exact::{self, Intent, Literal},
    },
};
use mash_storage::{
    search_filter::Scope,
    search_query,
    search_results::{self, Page, Results, SearchUnit},
    storage::{MessageContent, SearchHit},
};

// Share the context budget with the HTTP batch path.
static CONTEXT_READS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);
const MAX_LIMIT: usize = 20;

pub struct AssistantSearchOptions {
    pub unit: SearchUnit,
    pub intent: Intent,
    pub limit: usize,
    pub offset: usize,
}

pub struct AssistantSearch {
    pub results: Results,
    pub next_offset: Option<usize>,
    pub lexical_reason: Option<&'static str>,
    pub context_error: Option<String>,
}

impl Store {
    pub async fn assistant_search(
        &self,
        identity: &Identity,
        query: &str,
        filters: &Scope,
        request: AssistantSearchOptions,
    ) -> Result<AssistantSearch, AppError> {
        let AssistantSearchOptions {
            unit,
            intent,
            limit,
            offset,
        } = request;
        if limit > MAX_LIMIT {
            return Err(AppError::usage(
                "assistant search returns at most 20 results",
            ));
        }
        let page = Page::new(limit, offset, unit)?;
        filters.filter.validate()?;
        search_query::validate(query)?;
        let options = Options::new(unit);
        let models = if intent.semantic() {
            if let Some(root) = self.models.clone() {
                crate::blocking(move || {
                    Ok(Models::new(root.clone()).is_installed().then_some(root))
                })
                .await?
            } else {
                None
            }
        } else {
            None
        };
        let (hits, literal, lexical_reason, context_error) = if let Some(models) = models {
            let prepared =
                prepare_search(&Reranking::default(), &models, query, options.ranking).await?;
            let (request, backend) = prepared.into_request(query, options, filters);
            let mut candidates = self.search(identity, request).await?;
            shared::prepare_candidates(&mut candidates, Policy::ON);
            let answer = Box::pin(rank_candidates(
                backend,
                query,
                options,
                candidates,
                async |hits| Ok(self.assistant_contexts(identity, query, hits).await),
            ))
            .await?;
            (answer.hits, None, None, answer.context_error)
        } else {
            let literal = exact::literal(query)
                .then(|| Literal::with_mode(query, filters.match_mode))
                .transpose()?;
            if literal.is_none() {
                search_query::validate_words(query)?;
            }
            let request = shared::word_request(query, options, filters, String::new(), false);
            let mut candidates = self.search(identity, request).await?;
            shared::prepare_candidates(&mut candidates, Policy::ON);
            let hits = match &literal {
                Some(literal) => finish_exact(candidates, literal, unit, Policy::ON)?,
                None => shared::finish_words(candidates, options)?,
            };
            let reason = intent
                .semantic()
                .then_some("The Mash service has no usable local search models. Used word search.");
            (hits, literal, reason, None)
        };
        let collected = match literal.as_ref() {
            Some(literal) => search_results::collect_exact(
                hits,
                unit,
                filters.subagents,
                page,
                literal,
                Policy::ON,
            ),
            None => search_results::collect(hits, unit, filters.subagents, page, query, Policy::ON),
        };
        Ok(AssistantSearch {
            results: collected.results,
            next_offset: collected.next_offset,
            lexical_reason,
            context_error,
        })
    }

    pub async fn read_search_context(
        &self,
        identity: &Identity,
        input: protocol::View,
    ) -> Result<protocol::HistoryWindow, AppError> {
        let _permit = CONTEXT_READS
            .acquire()
            .await
            .map_err(|_| AppError::shared("shared context admission is unavailable"))?;
        self.view(identity, input).await
    }

    async fn assistant_contexts(
        &self,
        identity: &Identity,
        query: &str,
        hits: &[SearchHit],
    ) -> (ContextDocuments, Option<String>) {
        // Build the bounded futures before polling the stream so the
        // response can be sent across threads while awaiting context.
        let queries: Vec<_> = hits
            .iter()
            .filter_map(|hit| {
                let node = hit.node_id.as_ref()?;
                let input = protocol::View {
                    node_id: node.clone(),
                    id: hit.id.clone(),
                    context: 2,
                    content: MessageContent::SearchProjection,
                };
                Some(async move { (node, hit, self.read_search_context(identity, input).await) })
            })
            .collect();
        let pending = stream::iter(queries).buffer_unordered(8);
        let mut pending = std::pin::pin!(pending);
        let mut documents = ContextDocuments::new();
        let mut reason = None;
        let received = tokio::time::timeout(CONTEXT_DEADLINE, async {
            while let Some((node, hit, result)) = pending.next().await {
                match result {
                    Ok(mut window) => {
                        for message in &mut window.messages {
                            message.mask_text(|text| Policy::ON.text(text));
                        }
                        documents.insert(
                            (node.clone(), hit.id.clone()),
                            search_results::contextual_document(hit, query, &window.messages),
                        );
                    }
                    Err(_) => {
                        reason = Some("Some search context was unavailable".to_owned());
                    }
                }
            }
        })
        .await;
        if received.is_err() {
            reason = Some("Some search context exceeded its time limit".to_owned());
        }
        (documents, reason)
    }
}
