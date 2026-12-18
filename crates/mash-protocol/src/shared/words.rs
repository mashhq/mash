//! Word retrieval from the canonical service, including prefix typing search.
use super::{
    client::{Endpoint, post},
    protocol,
    retrieval::{apply_projections, projected_documents},
};
use crate::{AppError, config::SharedConfig, storage::SearchHit, views::config::Options};

pub async fn search_lexical(
    config: &SharedConfig,
    query: &str,
    options: Options,
    filters: &crate::search_filter::Scope,
) -> Result<Vec<SearchHit>, AppError> {
    retrieve(config, Endpoint::Search, query, options, filters).await
}

pub async fn search_typing(
    config: &SharedConfig,
    query: &str,
    options: Options,
    filters: &crate::search_filter::Scope,
) -> Result<Vec<SearchHit>, AppError> {
    retrieve(config, Endpoint::SearchTyping, query, options, filters).await
}

async fn retrieve(
    config: &SharedConfig,
    endpoint: Endpoint,
    query: &str,
    options: Options,
    filters: &crate::search_filter::Scope,
) -> Result<Vec<SearchHit>, AppError> {
    filters.filter.validate()?;
    crate::search_query::validate_words(query)?;
    let request = word_request(query, options, filters, String::new(), false);
    let mut measured = crate::observability::retrieval::Guard::begin(
        crate::observability::retrieval::Stage::SharedCandidates,
    );
    let candidates: protocol::Candidates = post(config, endpoint, &request).await?;
    validate_words(&candidates, options)?;
    measured.complete(None, Some(candidates.lexical.len()));
    drop(measured);
    Ok(order_words(candidates, options))
}

pub fn finish_words(
    candidates: protocol::Candidates,
    options: Options,
) -> Result<Vec<SearchHit>, AppError> {
    validate_words(&candidates, options)?;
    Ok(order_words(candidates, options))
}

fn validate_words(candidates: &protocol::Candidates, options: Options) -> Result<(), AppError> {
    if !candidates.semantic.is_empty()
        || candidates.lexical.len() > options.unit.candidate_limit()
        || candidates.lexical.iter().any(|hit| {
            hit.node_id.as_ref().is_none_or(String::is_empty)
                || hit.lexical_score.is_none_or(|score| !score.is_finite())
        })
    {
        return Err(AppError::shared("invalid lexical response"));
    }
    Ok(())
}

fn order_words(candidates: protocol::Candidates, options: Options) -> Vec<SearchHit> {
    let documents = projected_documents(candidates.documents);
    let mut hits = candidates.lexical;
    apply_projections(hits.iter_mut(), &documents);
    rank_words(hits, options)
}

pub fn word_request(
    query: &str,
    options: Options,
    filters: &crate::search_filter::Scope,
    generation: String,
    exclude_self: bool,
) -> protocol::Search {
    protocol::Search {
        match_mode: filters.match_mode,
        vector_policy: None,
        intent: crate::views::exact::Intent::ExactMention,
        query: query.to_owned(),
        unit: options.unit,
        vector: Vec::new(),
        generation,
        provider: None,
        days: None,
        filter: Some(filters.filter.clone()),
        exclude_self,
    }
}

/// Order word hits from any source the same way: best BM25 first, one per
/// chat or message, newer favoured, then spread across chats.
fn rank_words(mut hits: Vec<SearchHit>, options: Options) -> Vec<SearchHit> {
    // BM25 is negated on arrival, so the best match has the lowest score.
    hits.sort_by(|a, b| {
        a.lexical_score
            .unwrap_or(f64::INFINITY)
            .total_cmp(&b.lexical_score.unwrap_or(f64::INFINITY))
            .then_with(|| a.node_id.cmp(&b.node_id))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut hits = crate::search_results::deduplicate(hits, options.unit);
    crate::search_ranking::favour_recent(&mut hits, options.fusion);
    crate::search_results::diversify(hits, options.unit)
}
