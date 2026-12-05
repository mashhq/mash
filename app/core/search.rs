//! Search one canonical service with explicit machine filters.
use super::{SearchMode, SearchResponse, required_shared};
use crate::{AppError, config::ResolvedConfig, shared};
use std::path::Path;

mod notice;
mod warnings;

pub(super) struct Input {
    pub(super) query: String,
    pub(super) intent: Option<crate::views::exact::Intent>,
    pub(super) limit: Option<usize>,
    pub(super) offset: usize,
    pub(super) unit: Option<crate::search_results::SearchUnit>,
    pub(super) fusion: crate::views::config::FusionOverrides,
    pub(super) ranking: Option<crate::views::config::Ranking>,
    pub(super) vector_search: Option<crate::views::vector::Search>,
    pub(super) diagnostics: bool,
    pub(super) filters: crate::search_filter::Selection,
}

pub(super) async fn preflight(
    configuration: &ResolvedConfig,
    operation: &super::Operation,
) -> Result<(), AppError> {
    if let super::Operation::Search {
        query,
        intent,
        limit,
        offset,
        unit,
        fusion,
        ranking,
        vector_search,
        filters,
        ..
    } = operation
    {
        let server = required_shared(configuration)?;
        let intent = intent.unwrap_or(configuration.views.query.intent);
        configuration.views.query.resolve(*limit, *offset, *unit)?;
        resolve(query, intent, (**filters).clone(), &server.node_id)?;
        resolve_fusion(*fusion, intent, configuration.views.query.fusion)?;
        resolve_ranking(*ranking, intent, configuration.views.query.ranking)?;
        validate_vector_search(*vector_search, intent)?;
        if intent.semantic() {
            shared::require_dense(server).await?;
        }
    }
    Ok(())
}

pub(super) fn resolve_fusion(
    overrides: crate::views::config::FusionOverrides,
    intent: crate::views::exact::Intent,
    defaults: crate::views::config::Fusion,
) -> Result<crate::views::config::Fusion, AppError> {
    if intent == crate::views::exact::Intent::ExactMention && !overrides.is_empty() {
        return Err(AppError::usage(
            "fusion overrides require related-discussion intent",
        ));
    }
    overrides.resolve(defaults)
}

pub(super) fn resolve_ranking(
    ranking: Option<crate::views::config::Ranking>,
    intent: crate::views::exact::Intent,
    default: crate::views::config::Ranking,
) -> Result<crate::views::config::Ranking, AppError> {
    if !intent.semantic() && ranking.is_some() {
        return Err(AppError::usage(
            "ranking overrides require related-discussion intent",
        ));
    }
    Ok(ranking.unwrap_or(default))
}

fn validate_vector_search(
    policy: Option<crate::views::vector::Search>,
    intent: crate::views::exact::Intent,
) -> Result<(), AppError> {
    if let Some(policy) = policy {
        if !intent.semantic() {
            return Err(AppError::usage(
                "vector search overrides require related-discussion intent",
            ));
        }
        policy.validate_request()?;
    }
    Ok(())
}

pub(super) fn resolve(
    query: &str,
    intent: crate::views::exact::Intent,
    filters: crate::search_filter::Selection,
    node: &str,
) -> Result<crate::search_filter::Scope, AppError> {
    match intent {
        crate::views::exact::Intent::RelatedDiscussion => crate::search_query::validate(query)?,
        crate::views::exact::Intent::ExactMention if crate::views::exact::literal(query) => {
            crate::views::exact::Literal::new(query)?;
        }
        crate::views::exact::Intent::ExactMention => crate::search_query::validate_words(query)?,
    }
    filters.resolve(node)
}

#[tracing::instrument(name = "search", skip_all)]
#[expect(
    clippy::too_many_lines,
    reason = "one search pipeline with shared paging and output policy"
)]
pub(super) async fn run(
    configuration: &ResolvedConfig,
    models: &Path,
    input: Input,
) -> Result<SearchResponse, AppError> {
    let server = required_shared(configuration)?;
    let intent = input.intent.unwrap_or(configuration.views.query.intent);
    let (page, unit) = configuration
        .views
        .query
        .resolve(input.limit, input.offset, input.unit)?;
    let mut options = crate::views::config::Options::new(unit);
    options.fusion = resolve_fusion(input.fusion, intent, configuration.views.query.fusion)?;
    options.ranking = resolve_ranking(input.ranking, intent, configuration.views.query.ranking)?;
    validate_vector_search(input.vector_search, intent)?;
    options.vector_search = input.vector_search;
    options.output_redaction = configuration.redaction.output();
    let fields = input.filters.fields();
    let sort = input.filters.sort;
    let filters = resolve(&input.query, intent, input.filters, &server.node_id)?;
    let literal = (intent == crate::views::exact::Intent::ExactMention
        && crate::views::exact::literal(&input.query))
    .then(|| crate::views::exact::Literal::with_mode(&input.query, filters.match_mode))
    .transpose()?;
    let (hits, context_error) = match intent {
        crate::views::exact::Intent::RelatedDiscussion => {
            let outcome = shared::search(
                server,
                &configuration.reranking,
                models,
                &input.query,
                options,
                &filters,
            )
            .await?;
            (outcome.hits, outcome.context_error)
        }
        crate::views::exact::Intent::ExactMention if literal.is_some() => {
            let hits = shared::search_exact(
                server,
                &input.query,
                unit,
                &filters,
                options.output_redaction,
            )
            .await?;
            (hits, None)
        }
        crate::views::exact::Intent::ExactMention => {
            let hits = shared::search_lexical(server, &input.query, options, &filters).await?;
            (hits, None)
        }
    };
    let collected = match literal {
        Some(literal) => crate::search_results::collect_exact(
            hits,
            unit,
            filters.subagents,
            page,
            &literal,
            options.output_redaction,
        ),
        None => crate::search_results::collect(
            hits,
            unit,
            filters.subagents,
            page,
            &input.query,
            options.output_redaction,
        ),
    };
    let mut response = SearchResponse {
        query: input.query,
        intent,
        realized_mode: if intent.semantic() {
            SearchMode::Hybrid
        } else {
            SearchMode::Lexical
        },
        unit,
        results: collected.results,
        next_offset: collected.next_offset,
        shared: true,
        shared_error: None,
        shared_context_error: context_error,
        diagnostics: None,
        notice: None,
        freshness_warnings: warnings::read(configuration, &filters.filter).await,
    };
    if page.offset == 0 {
        response.notice = notice::empty_notice(&response);
    }
    if sort == crate::search_filter::Sort::Recent {
        response.results.newest_first();
    }
    crate::search_results::lookup::attach(&mut response.results, &server.node_id, true, true);
    if input.diagnostics {
        let mut diagnostics = crate::views::diagnostics::Diagnostics::new(
            &response,
            crate::views::diagnostics::Scope::Shared,
            page,
            options.fusion,
            options.ranking,
        );
        diagnostics.filter_fields = fields;
        diagnostics.vector_override = input.vector_search;
        response.diagnostics = Some(diagnostics);
    }
    Ok(response)
}

pub(super) async fn live(
    configuration: &ResolvedConfig,
    query: String,
    limit: Option<usize>,
    selection: crate::search_filter::Selection,
) -> Result<SearchResponse, AppError> {
    let server = required_shared(configuration)?;
    let limit = limit.unwrap_or(8);
    if !(1..=20).contains(&limit) {
        return Err(AppError::usage("live search returns 1 to 20 results"));
    }
    let (page, unit) = configuration.views.query.resolve(
        Some(limit),
        0,
        Some(crate::search_results::SearchUnit::Chats),
    )?;
    let mut options = crate::views::config::Options::new(unit);
    options.output_redaction = configuration.redaction.output();
    options.fusion = configuration.views.query.fusion;
    let filters = selection.resolve(&server.node_id)?;
    let hits = shared::search_typing(server, &query, options, &filters).await?;
    let collected = crate::search_results::collect(
        hits,
        unit,
        filters.subagents,
        page,
        &query,
        options.output_redaction,
    );
    let mut response = SearchResponse {
        query,
        intent: crate::views::exact::Intent::ExactMention,
        realized_mode: SearchMode::Lexical,
        unit,
        results: collected.results,
        next_offset: collected.next_offset,
        shared: true,
        shared_error: None,
        shared_context_error: None,
        diagnostics: None,
        notice: None,
        freshness_warnings: warnings::read(configuration, &filters.filter).await,
    };
    crate::search_results::lookup::attach(&mut response.results, &server.node_id, true, true);
    Ok(response)
}
