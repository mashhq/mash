//! Service candidate retrieval, fusion and contextual ranking.
use super::client::{Endpoint, get, post};
use super::protocol;
use crate::semantic::{self, Models};
use crate::storage::SearchHit;
use crate::views::config::Options;
use crate::{AppError, config::SharedConfig};
use std::{collections::HashMap, path::Path, time::Duration};

/// Masks and compacts search candidates before the shared server sends them:
/// a hit whose text its node's document already carries travels without it.
pub fn prepare_candidates(
    candidates: &mut protocol::Candidates,
    redaction: crate::redaction::Policy,
) {
    for document in &mut candidates.documents {
        document.projection = redaction.projection(&document.projection);
    }
    let projections: std::collections::HashMap<_, _> = candidates
        .documents
        .iter()
        .map(|document| {
            (
                (document.node_id.as_str(), document.id.as_str()),
                document.projection.as_str(),
            )
        })
        .collect();
    for hit in candidates
        .lexical
        .iter_mut()
        .chain(&mut candidates.semantic)
    {
        hit.content = redaction.projection(&hit.content);
        hit.metadata.redact(redaction);
        // Clients restore projections before fusion and reranking. Send text
        // once when the same node/message document supplies it; exact matches
        // have no document records and keep their content inline.
        if projections
            .get(&(hit.node_id.as_deref().unwrap_or_default(), hit.id.as_str()))
            .is_some_and(|projection| *projection == hit.content)
        {
            hit.content = String::new();
        }
    }
}

#[cfg(test)]
mod tests;

pub const CONTEXT_DEADLINE: Duration = Duration::from_secs(1);

pub struct SearchOutcome {
    pub hits: Vec<SearchHit>,
    pub context_error: Option<String>,
}

pub type ContextDocuments = HashMap<(String, String), String>;

pub async fn require_dense(config: &SharedConfig) -> Result<(), AppError> {
    let freshness: super::Freshness = get(config, Endpoint::Freshness).await?;
    freshness
        .group_views
        .ok_or_else(|| AppError::shared("shared group views settings are unavailable"))?
        .build
        .require_intent(crate::views::exact::Intent::RelatedDiscussion)
}

#[tracing::instrument(name = "combined_search", skip_all)]
pub async fn search(
    config: &SharedConfig,
    reranking: &crate::config::Reranking,
    models_dir: &Path,
    query: &str,
    options: Options,
    filters: &crate::search_filter::Scope,
) -> Result<SearchOutcome, AppError> {
    filters.filter.validate()?;
    crate::search_query::validate(query)?;
    let prepared = prepare_search(reranking, models_dir, query, options.ranking).await?;
    search_prepared(config, query, options, filters, prepared).await
}

pub struct PreparedSearch {
    backend: semantic::LoadedBackend,
    vector: Vec<f64>,
    generation: String,
}

#[tracing::instrument(name = "prepare_search", skip_all)]
pub async fn prepare_search(
    reranking: &crate::config::Reranking,
    models_dir: &Path,
    query: &str,
    ranking: crate::views::config::Ranking,
) -> Result<PreparedSearch, AppError> {
    let root = models_dir.to_path_buf();
    let reranking = reranking.clone();
    let text = query.to_owned();
    let generation = semantic::SHARED_EMBEDDING_GENERATION.to_owned();
    crate::blocking(move || {
        let models = Models::new(root).with_reranking(reranking);
        models.require_installed()?;
        let mut backend = models
            .load_search(ranking)?
            .ok_or_else(|| AppError::model("run `mash models install`"))?;
        let vector = semantic::shared_query_vector(&mut backend, &text)?;
        Ok(PreparedSearch {
            backend,
            vector,
            generation,
        })
    })
    .await
}

#[tracing::instrument(name = "retrieve_and_rank", skip_all)]
pub async fn search_prepared(
    config: &SharedConfig,
    query: &str,
    options: Options,
    filters: &crate::search_filter::Scope,
    prepared: PreparedSearch,
) -> Result<SearchOutcome, AppError> {
    let (request, backend) = prepared.into_request(query, options, filters);
    let candidates = request_candidates(config, &request).await?;
    Box::pin(rank_candidates(
        backend,
        query,
        options,
        candidates,
        async |hits| measured_context_documents(config, query, hits).await,
    ))
    .await
}

impl PreparedSearch {
    pub fn into_request(
        self,
        query: &str,
        options: Options,
        filters: &crate::search_filter::Scope,
    ) -> (protocol::Search, semantic::LoadedBackend) {
        let Self {
            backend,
            vector,
            generation,
        } = self;
        let request = protocol::Search {
            match_mode: filters.match_mode,
            vector_policy: options.vector_search,
            intent: crate::views::exact::Intent::RelatedDiscussion,
            query: query.to_owned(),
            unit: options.unit,
            vector,
            generation,
            provider: None,
            days: None,
            filter: Some(filters.filter.clone()),
            exclude_self: false,
        };
        (request, backend)
    }
}

/// Fuse and rerank one authorized candidate response using its local model
/// and the caller's bounded read of the selected messages' context.
pub async fn rank_candidates(
    backend: semantic::LoadedBackend,
    query: &str,
    options: Options,
    candidates: protocol::Candidates,
    contexts: impl AsyncFnOnce(&[SearchHit]) -> Result<(ContextDocuments, Option<String>), AppError>,
) -> Result<SearchOutcome, AppError> {
    let Options { unit, ranking, .. } = options;
    let protocol::Candidates {
        mut lexical,
        mut semantic,
        documents,
    } = candidates;
    let mut documents = projected_documents(documents);
    // Older servers returned canonical history in hits. Always search and
    // display their projection, which also omits embedded tool results.
    apply_projections(lexical.iter_mut().chain(&mut semantic), &documents);
    let query = query.to_owned();
    let (backend, selection) = crate::blocking(move || {
        let fused = combine_candidates(lexical, semantic, options);
        let selection = if ranking == crate::views::config::Ranking::Fusion {
            crate::search_ranking::Selection {
                hits: fused,
                count: 0,
            }
        } else {
            crate::search_ranking::select(fused, unit)
        };
        Ok((backend, selection))
    })
    .await?;
    if ranking == crate::views::config::Ranking::Fusion {
        return finish_fused(backend, selection.hits, options).await;
    }
    let (context, context_error) = contexts(&selection.hits[..selection.count]).await?;
    documents.extend(context);
    let pending = rerank_combined(&query, selection, &documents, options)?;
    let hits =
        crate::search_ranking::finish(backend, crate::search_ranking::Ranked::Rerank(pending))
            .await?;
    Ok(SearchOutcome {
        hits,
        context_error,
    })
}

fn combine_candidates(
    lexical: Vec<SearchHit>,
    semantic: Vec<SearchHit>,
    options: Options,
) -> Vec<SearchHit> {
    let mut fused = semantic::fuse(lexical, semantic, options.unit, options.fusion);
    fused.sort_by(|a, b| {
        b.fusion_score
            .total_cmp(&a.fusion_score)
            .then_with(|| a.node_id.cmp(&b.node_id))
            .then_with(|| a.id.cmp(&b.id))
    });
    crate::search_results::diversify(fused, options.unit)
}

async fn finish_fused(
    backend: semantic::LoadedBackend,
    hits: Vec<SearchHit>,
    options: Options,
) -> Result<SearchOutcome, AppError> {
    crate::blocking(move || {
        // Returning a loaded backend to the cache can destroy the old model.
        drop(backend);
        Ok(SearchOutcome {
            hits: crate::search_ranking::finish_fusion(hits, options.fusion),
            context_error: None,
        })
    })
    .await
}

async fn measured_context_documents(
    config: &SharedConfig,
    query: &str,
    hits: &[SearchHit],
) -> Result<(HashMap<(String, String), String>, Option<String>), AppError> {
    let mut stage = crate::observability::retrieval::Guard::begin(
        crate::observability::retrieval::Stage::Context,
    );
    let result = context_documents(config, query, hits).await?;
    if result.1.is_none() {
        stage.complete(Some(hits.len()), Some(result.0.len()));
    }
    Ok(result)
}

pub(super) async fn request_candidates(
    config: &SharedConfig,
    input: &protocol::Search,
) -> Result<protocol::Candidates, AppError> {
    let mut measured = crate::observability::retrieval::Guard::begin(
        crate::observability::retrieval::Stage::SharedCandidates,
    );
    let candidates = post::<protocol::Candidates>(config, Endpoint::Search, input).await?;
    measured.complete(
        None,
        Some(
            candidates
                .lexical
                .len()
                .saturating_add(candidates.semantic.len()),
        ),
    );
    Ok(candidates)
}

pub(super) fn projected_documents(
    documents: Vec<protocol::Document>,
) -> HashMap<(String, String), String> {
    documents
        .into_iter()
        .map(|d| {
            (
                (d.node_id, d.id),
                crate::ingest::dialogue::visible(&crate::role::Role::User, &d.projection)
                    .into_owned(),
            )
        })
        .collect()
}

pub(super) fn apply_projections<'a>(
    hits: impl Iterator<Item = &'a mut SearchHit>,
    documents: &HashMap<(String, String), String>,
) {
    for hit in hits {
        if let Some(projection) =
            documents.get(&(hit.node_id.clone().unwrap_or_default(), hit.id.clone()))
        {
            hit.content.clone_from(projection);
        }
    }
}

pub async fn context_documents(
    config: &SharedConfig,
    query: &str,
    hits: &[SearchHit],
) -> Result<(HashMap<(String, String), String>, Option<String>), AppError> {
    let anchors = hits
        .iter()
        .filter_map(|hit| hit.node_id.clone().map(|node| (node, hit.id.clone())))
        .collect::<Vec<_>>();
    let (remote, mut error) = super::client::context_batch(config, anchors).await;
    let mut contexts = HashMap::new();
    for (key, result) in remote {
        match result {
            Ok(messages) => {
                contexts.insert(key, messages);
            }
            Err(failure) => {
                error.get_or_insert(failure.error.message);
            }
        }
    }
    let documents = hits
        .iter()
        .filter_map(|hit| {
            let key = (hit.node_id.clone().unwrap_or_default(), hit.id.clone());
            contexts.get(&key).map(|messages| {
                (
                    key,
                    crate::search_results::contextual_document(hit, query, messages),
                )
            })
        })
        .collect();
    Ok((documents, error))
}

#[tracing::instrument(name = "rerank", skip_all)]
fn rerank_combined(
    query: &str,
    selection: crate::search_ranking::Selection,
    documents: &HashMap<(String, String), String>,
    options: Options,
) -> Result<crate::search_ranking::Pending, AppError> {
    let Options { unit, fusion, .. } = options;
    let selected = selection.hits[..selection.count]
        .iter()
        .map(|hit| {
            documents
                .get(&(hit.node_id.clone().unwrap_or_default(), hit.id.clone()))
                .cloned()
                .ok_or_else(|| AppError::shared("shared candidate has no search projection"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    crate::search_ranking::Pending::new(query, selection, &selected, unit, fusion)
}
