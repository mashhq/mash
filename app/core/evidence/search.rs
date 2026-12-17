//! Hybrid search candidates checked against the complete canonical scope before release.
use super::{Evidence, context::Context, lookups};
use crate::{
    AppError,
    analytics::{ChatRef, QueryScope, Scalar},
    config::ResolvedConfig,
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

pub async fn run(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    scope: QueryScope,
    query: &str,
) -> Result<Evidence, AppError> {
    scope.validate()?;
    if query.trim().is_empty() || query.len() > 2_000 {
        return Err(AppError::usage(
            "Search with between one and 2,000 bytes of text.",
        ));
    }
    let mut context = Context::new(configuration, nodes.clone(), scope.clone(), "UTC".into());
    let sources = context
        .query(
            super::statements::SOURCES.into(),
            BTreeMap::new(),
            None,
            1024,
        )
        .await?;
    if sources.truncated {
        return Err(AppError::usage(
            "The source list exceeds the search lookup limit.",
        ));
    }
    let found = Box::pin(crate::core::search::run(
        configuration,
        &crate::core::default_models_path(),
        crate::core::search::Input {
            query: query.into(),
            intent: Some(crate::views::exact::Intent::RelatedDiscussion),
            limit: Some(20),
            offset: 0,
            unit: Some(crate::search_results::SearchUnit::Chats),
            fusion: crate::views::config::FusionOverrides::default(),
            ranking: None,
            vector_search: None,
            diagnostics: false,
            filters: crate::search_filter::Selection {
                after: scope.start.map(|ms| ms / 1000),
                before: scope.end.map(|ms| ms / 1000),
                project: scope.projects.clone().unwrap_or_default(),
                provider: scope.agents.clone().unwrap_or_default(),
                node: nodes.unwrap_or_default(),
                ..Default::default()
            },
        },
    ))
    .await?;
    let crate::search_results::Results::Chats(hits) = found.results else {
        return Err(AppError::internal("Expected chat search results."));
    };
    let candidates = candidates(hits, &sources);
    checked(&mut context, candidates).await
}

/// A search projection never supplies evidence until canonical scope admits its message.
async fn checked(
    context: &mut Context<'_>,
    candidates: Vec<Candidate>,
) -> Result<Evidence, AppError> {
    if candidates.is_empty() {
        return Ok(Evidence {
            truncated: true,
            ..Evidence::default()
        });
    }
    let chats = candidates
        .iter()
        .map(|(source, chat, _, _)| ChatRef {
            source_id: source.clone(),
            chat_id: chat.clone(),
        })
        .collect();
    let selection = context.narrowed(Some(chats));
    let parameters: BTreeMap<String, Scalar> = candidates
        .iter()
        .enumerate()
        .map(|(index, (_, _, _, matched))| {
            (
                format!("message{index}"),
                Scalar::Text(matched.message_id.clone()),
            )
        })
        .collect();
    let names = parameters
        .keys()
        .map(|name| format!("${name}"))
        .collect::<Vec<_>>()
        .join(", ");
    let checked = context.query(format!(
        "SELECT source_id, chat_id, id, ordinal FROM messages WHERE has_dialogue AND id IN ({names})"
    ), parameters, Some(selection), 100).await?;
    let allowed: BTreeSet<_> = checked
        .rows
        .iter()
        .filter_map(|row| {
            Some((
                lookups::text(&checked, row, "source_id")?,
                lookups::text(&checked, row, "chat_id")?,
                lookups::text(&checked, row, "id")?,
            ))
        })
        .collect();
    let mut evidence = lookups::found(&checked);
    // Search is always a ranked sample, never an exhaustive count of matching history.
    evidence.truncated = true;
    for (source, chat, node, matched) in candidates {
        if !allowed.contains(&(source.clone(), chat.clone(), matched.message_id.clone())) {
            continue;
        }
        evidence.items.push(context.item(super::Item {
            kind: "search_excerpt".into(),
            text: matched.snippet,
            source_id: source,
            node: Some(node),
            chat_id: Some(chat),
            message_id: Some(matched.message_id),
            ..lookups::blank()
        }));
    }
    Ok(evidence)
}

type Candidate = (String, String, String, crate::search_results::ChatMatch);

fn candidates(
    hits: Vec<crate::search_results::ChatHit>,
    sources: &crate::analytics::ResultSet,
) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    for hit in hits {
        let Some(node) = &hit.node_id else { continue };
        let matching: Vec<_> = sources
            .rows
            .iter()
            .filter(|row| lookups::text(sources, row, "node").as_ref() == Some(node))
            .collect();
        // Ambiguous source mappings cannot safely supply canonical citations.
        if matching.len() != 1 {
            continue;
        }
        let Some(source) = lookups::text(sources, matching[0], "id") else {
            continue;
        };
        for matched in hit.matches {
            candidates.push((source.clone(), hit.chat_id.clone(), node.clone(), matched));
        }
    }
    candidates
}
