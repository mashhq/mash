//! Model-free literal retrieval through the service.
use super::{
    client::{Endpoint, post},
    protocol,
};
use crate::{
    AppError,
    config::SharedConfig,
    search_filter::Scope,
    search_results::SearchUnit,
    storage::SearchHit,
    views::exact::{self, Literal},
};

pub async fn search(
    config: &SharedConfig,
    query: &str,
    unit: SearchUnit,
    filters: &Scope,
    output_redaction: crate::redaction::Policy,
) -> Result<Vec<SearchHit>, AppError> {
    let literal = Literal::with_mode(query, filters.match_mode)?;
    filters.filter.validate()?;
    let remote = async {
        let mut measured = crate::observability::retrieval::Guard::begin(
            crate::observability::retrieval::Stage::SharedCandidates,
        );
        let candidates = post::<protocol::Candidates>(
            config,
            Endpoint::Search,
            &protocol::Search {
                match_mode: filters.match_mode,
                intent: exact::Intent::ExactMention,
                vector_policy: None,
                query: query.to_owned(),
                unit,
                vector: vec![],
                generation: String::new(),
                provider: None,
                days: None,
                filter: Some(filters.filter.clone()),
                exclude_self: false,
            },
        )
        .await?;
        let hits = finish_exact(candidates, &literal, unit, output_redaction)?;
        measured.complete(None, Some(hits.len()));
        Ok(hits)
    };
    remote.await
}

pub fn finish_exact(
    candidates: protocol::Candidates,
    literal: &Literal,
    unit: SearchUnit,
    output_redaction: crate::redaction::Policy,
) -> Result<Vec<SearchHit>, AppError> {
    if !candidates.semantic.is_empty()
        || !candidates.documents.is_empty()
        || candidates.lexical.len() > unit.candidate_limit()
        || candidates.lexical.iter().any(|hit| {
            hit.node_id.as_ref().is_none_or(String::is_empty)
                || hit.semantic_score.is_some()
                || hit.rerank_score.is_some()
                || hit.lexical_score.is_none_or(|s| !s.is_finite())
        })
    {
        return Err(AppError::shared("invalid exact-mention response"));
    }
    let mut hits = crate::search_results::eligible(candidates.lexical);
    if hits.iter().any(|hit| !literal.matches(&hit.content)) {
        return Err(AppError::shared(
            "shared exact-mention response contains a nonliteral match",
        ));
    }
    for hit in &mut hits {
        crate::views::matching::annotate(hit, literal, output_redaction);
    }
    Ok(exact::rank(hits, unit))
}
