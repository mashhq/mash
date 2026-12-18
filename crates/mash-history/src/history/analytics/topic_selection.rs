//! One selected read of stored topics; never a second fitted model.
use super::{
    SCOPE, Source, SourceQuery, provenance, source,
    trace::{TracePhase, phase},
};
use crate::{
    AppError,
    history::{HistoryStore, database},
    shared::server::Identity,
};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, types::Json};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(any(test, feature = "test-support"))]
mod diagnostics;

const METADATA: &str = "SELECT row_to_json(x) FROM(SELECT DISTINCT d.ancestor_id AS topic_id,d.level,d.parent_id,l.title,'Dialogue about '||l.title||'.' AS description
    FROM mash_query_topic_members d LEFT JOIN mash_query_topic_labels l ON l.topic_id=d.ancestor_id
    ORDER BY d.level,d.ancestor_id LIMIT 5001) x";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TopicFreshness {
    Current,
    Stale,
    Missing,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SelectedDialogueMember {
    pub node: String,
    pub source_id: String,
    pub chat_id: String,
    pub turn_id: String,
    pub message_ids: Vec<String>,
    pub topic_id: Option<String>,
    pub title: String,
    pub timestamp: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SelectedDialogueTopic {
    pub id: String,
    pub level: u32,
    pub parent_id: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub chats: u64,
    pub turns: u64,
    pub centroid: Vec<f32>,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SelectedDialogueTopics {
    pub source_revision: String,
    pub sources: Vec<Source>,
    pub generation: i64,
    pub recipe: Option<String>,
    pub freshness: TopicFreshness,
    pub topics: Vec<SelectedDialogueTopic>,
    pub members: Vec<SelectedDialogueMember>,
    pub processed_turns: u64,
    pub selected_turns: u64,
}

#[derive(Deserialize)]
struct MemberRow {
    #[serde(flatten)]
    member: SelectedDialogueMember,
    vector: Vec<f32>,
}

#[derive(Deserialize)]
struct TopicRow {
    topic_id: String,
    level: u32,
    parent_id: Option<String>,
    title: Option<String>,
    description: Option<String>,
}

impl HistoryStore {
    /// Membership and names are intersected inside the restricted transaction.
    /// Global stored vectors are never returned or used to position a scope.
    /// Callers must certify `recipe` against their active preparation, masking
    /// and embedding recipe before exposing terms or vectors. The store cannot
    /// know the active service binary's model recipe.
    pub async fn selected_dialogue_topics(
        &self,
        identity: &Identity,
        allowed: &[String],
        request: &SourceQuery,
    ) -> Result<SelectedDialogueTopics, AppError> {
        if let Some(selection) = &request.selection {
            selection.validate()?;
        }
        let context = source::context(
            allowed,
            request.nodes.as_deref(),
            request.selection.as_ref(),
        )?;
        tokio::time::timeout(std::time::Duration::from_secs(30),async{
            let _permit=super::execution::CAPACITY.acquire().await.map_err(|_|AppError::internal("analytical service is closed"))?;
            let mut session=self.analytics_session(&identity.group_id,request.nodes.as_deref().unwrap_or(allowed),30_000).await?;
            let connection=session.connection();
            let revision=provenance::revision(connection,&identity.group_id,&context).await?;
            let sql=format!("{SCOPE} SELECT row_to_json(x) FROM(SELECT DISTINCT d.node_id AS node,d.source_id,d.chat_id,d.turn_id,d.message_ids,d.topic_id,d.vector,c.title,
                (SELECT min(m.created_at_ms) FROM mash_query_selected_messages m WHERE(m.node_id,m.chat_id,m.turn_id)=(d.node_id,d.chat_id,d.turn_id) AND m.id=ANY(d.message_ids)) AS timestamp
                FROM mash_query_dialogue_inputs d JOIN mash_query_candidate_chats c ON(c.source_id,c.id)=(d.source_id,d.chat_id)
                ORDER BY d.source_id,d.chat_id,d.turn_id LIMIT 20001) x");
            let members:Vec<Json<MemberRow>>=phase(TracePhase::TopicMembers, async {
                sqlx::query_scalar(AssertSqlSafe(sql)).bind(&identity.group_id).bind(Json(&context)).fetch_all(&mut *connection).await.map_err(database)
            }).await?;
            if members.len()>20_000 || members.iter().map(|member|member.vector.len()*4+member.member.title.len()+member.member.message_ids.iter().map(String::len).sum::<usize>()).sum::<usize>()>64*1024*1024 {
                return Err(AppError::usage("selected topics exceed the complete-result limit; select fewer chats or a shorter period"));
            }
            // Metadata comes from the same selected authorized ancestors as
            // membership. The legacy catalog also computes global labels and
            // chat counts, neither of which belongs in this selected result.
            let sql=format!("{SCOPE} {METADATA}");
            let topics:Vec<Json<TopicRow>>=phase(TracePhase::TopicMetadata, async {
                sqlx::query_scalar(AssertSqlSafe(sql)).bind(&identity.group_id).bind(Json(&context)).fetch_all(&mut *connection).await.map_err(database)
            }).await?;
            if topics.len()>5_000 { return Err(AppError::usage("selected topics exceed the 5000-topic map limit")); }
            // Generation and recipe are read through a scope-safe view in the
            // very same snapshot as the memberships, including an empty model.
            let (generation,recipe,canonical):(i64,Option<String>,Option<String>)=sqlx::query_as("SELECT coalesce(max(generation),0),max(recipe),max(canonical) FROM mash_analytics_v1.topic_state")
                .fetch_one(&mut *connection).await.map_err(database)?;
            let sql=format!("{SCOPE} SELECT count(DISTINCT(source_id,chat_id,turn_id)) FROM mash_query_selected_messages WHERE turn_id IS NOT NULL AND has_dialogue AND role IN('user','assistant') AND origin='person' AND ($2->'selection'->>'text' IS DISTINCT FROM 'user' OR role='user')");
            let selected:i64=phase(TracePhase::TopicCoverage, async {
                sqlx::query_scalar(AssertSqlSafe(sql)).bind(&identity.group_id).bind(Json(&context)).fetch_one(&mut *connection).await.map_err(database)
            }).await?;
            session.finish().await?;
            let mut result=crate::blocking(move||assemble(&topics,members)).await?;
            result.source_revision=revision.source_revision;
            result.sources=revision.sources;
            result.generation=generation;
            result.recipe=recipe;
            result.selected_turns=u64::try_from(selected).map_err(|_|AppError::database_data("negative turn count"))?;
            // Revalidate after the scoped read. A concurrent writer makes the
            // result stale rather than certifying an unrepeatable mixture.
            result.freshness=self.selected_topic_freshness(&identity.group_id,allowed,canonical.as_deref(),&result).await?;
            if serde_json::to_vec(&result).map_err(|_|AppError::internal("selected topics could not be encoded"))?.len()>16*1024*1024 {
                return Err(AppError::usage("selected topic output exceeds 16 MiB; select fewer chats or a shorter period"));
            }
            let actual=self.analytics_revision(identity,allowed,&super::RevisionQuery{nodes:request.nodes.clone()}).await?;
            if actual.source_revision!=result.source_revision {
                return Err(AppError::new(9,mash_model::ErrorKind::SourceChanged,"History changed while reading topics. Read topics again for current evidence.",false));
            }
            Ok(result)
        }).await.map_err(|_|AppError::usage("selected topic read exceeded its time limit"))?
    }

    async fn selected_topic_freshness(
        &self,
        group: &str,
        allowed: &[String],
        canonical: Option<&str>,
        result: &SelectedDialogueTopics,
    ) -> Result<TopicFreshness, AppError> {
        let Some(canonical) = canonical else {
            // The restricted snapshot has no certificate to compare. Counting
            // selected turns and rechecking the source revision still apply,
            // but hashing the whole group's payloads cannot make it current.
            return Ok(TopicFreshness::Missing);
        };
        phase(TracePhase::TopicCertificate, async {
            let actual = self
                .dialogue_topics_certificate(group, allowed, result.recipe.as_deref().unwrap_or(""))
                .await?;
            let stored = self.stored_dialogue_certificate(group).await?;
            Ok(
                if canonical == actual.canonical
                    && result.generation == actual.generation
                    && stored.as_ref().is_some_and(|stored| {
                        stored.sources == actual.sources && stored.recipe == actual.recipe
                    })
                {
                    TopicFreshness::Current
                } else {
                    TopicFreshness::Stale
                },
            )
        })
        .await
    }

    /// Development-only EXPLAIN of the exact selected metadata statement.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn selected_dialogue_topics_plan(
        &self,
        identity: &Identity,
        allowed: &[String],
        request: &SourceQuery,
    ) -> Result<serde_json::Value, AppError> {
        self.selected_dialogue_topics_explain(identity, allowed, request, true)
            .await
    }

    /// Retain the estimated plan even when a bounded diagnostic execution fails.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn selected_dialogue_topics_estimate(
        &self,
        identity: &Identity,
        allowed: &[String],
        request: &SourceQuery,
    ) -> Result<serde_json::Value, AppError> {
        self.selected_dialogue_topics_explain(identity, allowed, request, false)
            .await
    }

    #[cfg(any(test, feature = "test-support"))]
    async fn selected_dialogue_topics_explain(
        &self,
        identity: &Identity,
        allowed: &[String],
        request: &SourceQuery,
        analyze: bool,
    ) -> Result<serde_json::Value, AppError> {
        if let Some(selection) = &request.selection {
            selection.validate()?;
        }
        let context = source::context(
            allowed,
            request.nodes.as_deref(),
            request.selection.as_ref(),
        )?;
        let mut session = self
            .analytics_session(
                &identity.group_id,
                request.nodes.as_deref().unwrap_or(allowed),
                10_000,
            )
            .await?;
        let options = if analyze {
            "ANALYZE,BUFFERS,VERBOSE,FORMAT JSON"
        } else {
            "VERBOSE,FORMAT JSON"
        };
        let result: Result<Json<serde_json::Value>, AppError> = sqlx::query_scalar(AssertSqlSafe(
            format!("EXPLAIN({options}) {SCOPE} {METADATA}"),
        ))
        .bind(&identity.group_id)
        .bind(Json(&context))
        .fetch_one(session.connection())
        .await
        .map_err(database);
        session.finish().await?;
        result.map(|value| value.0)
    }
}

fn assemble(
    topics: &[Json<TopicRow>],
    members: Vec<Json<MemberRow>>,
) -> Result<SelectedDialogueTopics, AppError> {
    let parents: BTreeMap<&str, Option<&str>> = topics
        .iter()
        .map(|topic| (topic.topic_id.as_str(), topic.parent_id.as_deref()))
        .collect();
    let mut vectors = BTreeMap::<String, Vec<f32>>::new();
    let mut chats = BTreeMap::<String, BTreeSet<(String, String)>>::new();
    let mut turns = BTreeMap::<String, u64>::new();
    for member in &members {
        let mut current = member.member.topic_id.as_deref();
        for _ in 0..3 {
            let Some(id) = current else {
                break;
            };
            let sum = vectors
                .entry(id.into())
                .or_insert_with(|| vec![0.0; member.vector.len()]);
            if sum.len() != member.vector.len()
                || member.vector.iter().any(|value| !value.is_finite())
            {
                return Err(AppError::database_data(
                    "stored topic vectors are incompatible",
                ));
            }
            for (sum, value) in sum.iter_mut().zip(&member.vector) {
                *sum += value;
            }
            chats.entry(id.into()).or_default().insert((
                member.member.source_id.clone(),
                member.member.chat_id.clone(),
            ));
            *turns.entry(id.into()).or_default() += 1;
            current = parents.get(id).copied().flatten();
        }
    }
    let mut selected = Vec::new();
    for topic in topics {
        let Some(mut centroid) = vectors.remove(&topic.topic_id) else {
            continue;
        };
        let norm = centroid
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt();
        if !norm.is_finite() || norm <= f32::EPSILON {
            return Err(AppError::database_data(
                "selected topic centroid is undefined",
            ));
        }
        for value in &mut centroid {
            *value /= norm;
        }
        selected.push(SelectedDialogueTopic {
            id: topic.topic_id.clone(),
            level: topic.level,
            parent_id: topic.parent_id.clone(),
            title: topic.title.clone(),
            description: topic.description.clone(),
            chats: u64::try_from(chats.get(&topic.topic_id).map_or(0, BTreeSet::len))
                .map_err(|_| AppError::internal("topic chat count overflow"))?,
            turns: turns[&topic.topic_id],
            centroid,
        });
    }
    let members: Vec<_> = members.into_iter().map(|member| member.0.member).collect();
    Ok(SelectedDialogueTopics {
        source_revision: String::new(),
        sources: Vec::new(),
        generation: 0,
        recipe: None,
        freshness: TopicFreshness::Missing,
        processed_turns: u64::try_from(members.len())
            .map_err(|_| AppError::internal("topic member count overflow"))?,
        selected_turns: 0,
        topics: selected,
        members,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing::instrument::WithSubscriber;

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
    async fn postgres_missing_stored_topics_counts_coverage_without_hashing_history() {
        let (store, identity) = super::super::tests::fixture().await;
        let nodes = [identity.node_id.clone()];
        let query = SourceQuery {
            nodes: None,
            selection: None,
        };
        let (bytes, subscriber) = mash_search::observability::test_support::capture();
        let selected = store
            .selected_dialogue_topics(&identity, &nodes, &query)
            .with_subscriber(subscriber)
            .await
            .unwrap();
        assert_eq!(selected.freshness, TopicFreshness::Missing);
        assert!(selected.selected_turns > 0);
        assert_eq!(selected.processed_turns, 0);
        assert!(selected.members.is_empty() && selected.topics.is_empty());
        assert_ne!(selected.source_revision, "");
        {
            let output = bytes.lock().unwrap();
            let output = std::str::from_utf8(&output).unwrap();
            assert!(output.contains("\"phase\":\"topic_coverage\""));
            assert!(!output.contains("\"phase\":\"topic_certificate\""));
        }
        store.retire(&identity).await.unwrap();
    }
}
