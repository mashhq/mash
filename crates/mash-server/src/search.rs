use super::usage::{Asking, Read};
use super::{ApiError, App, Identity, json};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};
use mash_history::history::usage::{Operation, Reference, Via};
use mash_protocol::shared::{self, protocol};

pub(super) async fn search(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<super::window::Client>>,
    asking: Asking,
    input: Result<Json<protocol::Search>, JsonRejection>,
) -> Result<Json<protocol::Candidates>, ApiError> {
    let mut input = json(input)?;
    super::window::fit_search(client.as_deref(), &mut input);
    let read = Read::of(
        Operation::Search,
        &input,
        &["query"],
        &["vector", "generation"],
    );
    let answer = app.store.search(&identity, input).await.map_err(Into::into);
    asking.answered(&app, &identity, read, &answer, returned);
    let mut candidates = answer?;
    super::window::fit_candidates(client.as_deref(), &mut candidates);
    shared::prepare_candidates(&mut candidates, app.store.responses());
    Ok(Json(candidates))
}

/// The distinct messages both candidate lists returned, each where it
/// first appears: the lexical list, then what only the semantic one found.
/// The client fuses and reranks them; what it showed is in its own log.
/// Each reference names the machine the hit says holds it; a hit that names
/// none is counted but not referenced.
fn returned(candidates: &protocol::Candidates) -> (Option<u64>, Vec<Reference>) {
    let mut seen = std::collections::HashSet::new();
    let mut references = Vec::new();
    for (via, hits) in [
        (Via::Lexical, &candidates.lexical),
        (Via::Semantic, &candidates.semantic),
    ] {
        for (rank, hit) in hits.iter().enumerate() {
            let node = hit.node_id.as_deref();
            if !seen.insert((node, hit.chat_id.as_str(), hit.id.as_str())) {
                continue;
            }
            if let Some(node) = node {
                references.push(Reference {
                    node: node.to_owned(),
                    chat: Some(hit.chat_id.clone()),
                    message: Some(hit.id.clone()),
                    rank: u32::try_from(rank).ok(),
                    via: Some(via),
                    ..Reference::default()
                });
            }
        }
    }
    (u64::try_from(seen.len()).ok(), references)
}

pub(super) async fn typing(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<super::window::Client>>,
    input: Result<Json<protocol::Search>, JsonRejection>,
) -> Result<Json<protocol::Candidates>, ApiError> {
    let mut input = json(input)?;
    super::window::fit_search(client.as_deref(), &mut input);
    let mut candidates = app.store.search_typing(&identity, input).await?;
    super::window::fit_candidates(client.as_deref(), &mut candidates);
    shared::prepare_candidates(&mut candidates, app.store.responses());
    Ok(Json(candidates))
}
