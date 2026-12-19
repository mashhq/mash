//! Group search: which nodes a query may read, and hydrating their hits from
//! canonical history. A node whose dense views are not yet certified, such as one in the
//! middle of its first publication, fails a related-discussion search only
//! when the query could read its documents.
use super::match_chapters::Placed;
use super::{Identity, Store, fan_out};
use crate::AppError;
use crate::history;
use crate::projects::chats as projects;
use crate::shared::protocol;
use crate::views::qdrant as qdrant_index;
use mash_ingest::certificate::Completeness;
use std::collections::{BTreeMap, BTreeSet};

/// The nodes a search reads, and whether any node has views at all.
struct Searchable {
    nodes: BTreeSet<String>,
    initialized: bool,
}

impl Store {
    pub async fn search_typing(
        &self,
        identity: &Identity,
        input: protocol::Search,
    ) -> Result<protocol::Candidates, AppError> {
        qdrant_index::validate_search(&input, identity)?;
        let input = self.resolve_projects(identity, input).await?;
        self.views.views_configuration(identity).await?;
        let searchable = self.searchable_nodes(identity, &input, false).await?;
        if !searchable.initialized && !input.exclude_self {
            return Err(AppError::shared(
                "search index has not been initialized; run mash index",
            ));
        }
        let mut candidates = self
            .views
            .search_typing(identity, &input, &searchable.nodes)
            .await?;
        self.hydrate(identity, &mut candidates).await?;
        Ok(candidates)
    }

    /// Searchable nodes. Lexical documents survive recipe and model changes;
    /// related-discussion search fails closed while any searched node's dense
    /// views are incompatible, instead of silently omitting that node. A node
    /// the query's filter rules out is not searched, so its views cannot make
    /// the search stale: another machine's publication must not interrupt a
    /// search of this one.
    async fn searchable_nodes(
        &self,
        identity: &Identity,
        input: &protocol::Search,
        dense: bool,
    ) -> Result<Searchable, AppError> {
        // Replay can create empty views for configured nodes that have never
        // published. Only committed publication heads establish searchable
        // membership; Qdrant metadata alone must not add a node to the group.
        let nodes = self
            .heads(&identity.group_id)
            .await?
            .into_iter()
            .filter(|(node_id, _)| !(input.exclude_self && node_id == &identity.node_id))
            .collect::<Vec<_>>();
        // A compatible collection can answer an empty canonical history before
        // this group has committed its first source.
        let empty_history = nodes.is_empty();
        let checked = fan_out(nodes, |(node_id, head)| {
            let node = Identity {
                node_id: node_id.clone(),
                ..identity.clone()
            };
            let searched = input
                .filter
                .as_ref()
                .is_none_or(|filter| filter.admits_node(&node_id));
            let pending = head
                .source_coverage
                .is_some_and(|source| source.completeness == Completeness::Pending);
            async move {
                let Some(views) = self.views.node_views(&node).await? else {
                    return Ok(None);
                };
                // Scan bookkeeping can leave the prior projection in place.
                if dense && searched && (pending || !views.searchable(&self.views, &node)) {
                    return Err(AppError::shared(protocol::SEARCH_INDEX_STALE));
                }
                Ok(Some((node_id, searched)))
            }
        })
        .await?;
        let initialized = empty_history || checked.iter().any(Option::is_some);
        Ok(Searchable {
            nodes: checked
                .into_iter()
                .flatten()
                .filter_map(|(node_id, searched)| searched.then_some(node_id))
                .collect(),
            initialized,
        })
    }

    pub async fn search(
        &self,
        identity: &Identity,
        input: protocol::Search,
    ) -> Result<protocol::Candidates, AppError> {
        qdrant_index::validate_search(&input, identity)?;
        let input = self.resolve_projects(identity, input).await?;
        self.views.views_configuration(identity).await?;
        let exact = !input.intent.semantic();
        let searchable = self.searchable_nodes(identity, &input, !exact).await?;
        if !searchable.initialized && exact && !input.exclude_self {
            return Err(AppError::shared(
                "the word-search index has not been initialized; run mash index",
            ));
        }
        let mut candidates = self
            .views
            .search(identity, input, &searchable.nodes)
            .await?;
        self.hydrate(identity, &mut candidates).await?;
        Ok(candidates)
    }

    /// A filter naming a project searches the addresses and folders the
    /// project is known by now: resolved from the group's aliases and stored
    /// chats for each search, so a change to the aliases needs no change to
    /// the search index.
    async fn resolve_projects(
        &self,
        identity: &Identity,
        mut input: protocol::Search,
    ) -> Result<protocol::Search, AppError> {
        let Some(filter) = input
            .filter
            .take_if(|filter| projects::names_project(filter))
        else {
            return Ok(input);
        };
        let group = &identity.group_id;
        let resolver = self.history.project_resolver(group).await?;
        let places = self.history.chat_places(group).await?;
        input.filter = Some(projects::expand(filter, &resolver, &places)?);
        Ok(input)
    }

    /// Derived turns and chat facts live only in canonical history and never trigger
    /// point rewrites. A hit's chapter comes only from chapters already held
    /// for its chat (`match_chapters`); search never finds them.
    async fn hydrate(
        &self,
        identity: &Identity,
        candidates: &mut protocol::Candidates,
    ) -> Result<(), AppError> {
        let mut wanted = BTreeMap::<String, BTreeSet<_>>::new();
        for hit in candidates.lexical.iter().chain(&candidates.semantic) {
            if let Some(node) = &hit.node_id {
                wanted.entry(node.clone()).or_default().insert((
                    hit.id.clone(),
                    hit.provider,
                    hit.chat_id.clone(),
                ));
            }
        }
        let mut found = fan_out(wanted, |(node, messages)| async move {
            let scope = history::node_identity(&identity.group_id, &node);
            let indexed = self.views.node_views(&scope).await?;
            let ids = messages
                .iter()
                .map(|(id, _, _)| id.clone())
                .collect::<Vec<_>>();
            let mut facts = self.history.search_facts(&scope, &ids).await?;
            let mut rows = BTreeMap::new();
            let mut placed = Vec::new();
            for (id, provider, chat) in messages {
                let Some(fact) = facts.remove(&id) else {
                    continue;
                };
                let current = indexed
                    .as_ref()
                    .and_then(|views| views.projections.get(&chat))
                    .is_some_and(|projection| projection.fingerprint == fact.fingerprint);
                if !current {
                    continue;
                }
                if fact.chat.provider != provider || fact.chat.chat_id != chat {
                    return Err(AppError::database_data(
                        "search identity disagrees with history",
                    ));
                }
                placed.push(Placed {
                    message: id.clone(),
                    chat,
                    ordinal: fact.ordinal,
                    fingerprint: fact.fingerprint,
                });
                rows.insert(id, (fact.turn_id, fact.chat.metadata, None));
            }
            let mut chapters = self
                .match_chapters(identity, &node, indexed.as_ref(), &placed)
                .await?;
            for (id, (_, _, chapter)) in &mut rows {
                *chapter = chapters.remove(id);
            }
            Ok::<_, AppError>((node, rows))
        })
        .await?
        .into_iter()
        .flat_map(|(node, rows)| {
            rows.into_iter()
                .map(move |(id, row)| ((node.clone(), id), row))
        })
        .collect::<BTreeMap<_, _>>();
        if !found.is_empty() {
            let resolver = self.history.project_resolver(&identity.group_id).await?;
            for ((node, _), (_, metadata, _)) in &mut found {
                resolver.stamp(node, metadata);
            }
        }
        for hits in [&mut candidates.lexical, &mut candidates.semantic] {
            hits.retain_mut(|hit| {
                let Some(node) = &hit.node_id else {
                    return false;
                };
                let Some((turn, facts, chapter)) = found.get(&(node.clone(), hit.id.clone()))
                else {
                    return false;
                };
                hit.turn_id.clone_from(turn);
                hit.metadata.clone_from(facts);
                hit.chapter.clone_from(chapter);
                true
            });
        }
        candidates.documents.retain(|document| {
            found.contains_key(&(document.node_id.clone(), document.id.clone()))
        });
        Ok(())
    }
}
