//! Authenticated selected hierarchy reads. No fitting or inference on this path.
use crate::usage::{Asking, Read};
use crate::{ApiError, App, Identity};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};
use mash_history::history::analytics::{self, TopicFreshness};
use mash_protocol::insights::stored_topics::{
    self, Coverage, Embeddings, Freshness, Kind, Member, Methods, Topic,
};

#[cfg(all(test, feature = "test-support"))]
pub(crate) mod tests;
#[cfg(any(test, feature = "test-support"))]
mod timing;
#[cfg(any(test, feature = "test-support"))]
use timing::{Scope, Stage, Timer};

pub(super) async fn read(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    asking: Asking,
    query: Result<Json<stored_topics::Query>, JsonRejection>,
) -> Result<Json<stored_topics::Result>, ApiError> {
    #[cfg(any(test, feature = "test-support"))]
    let mut timing = Timer::new(Scope::Route);
    let query = crate::json(query)?;
    let mut read = Read::new(mash_history::history::usage::Operation::AnalyticsSource);
    let mut selection = query.selection.selection();
    selection.text = Some(analytics::Text::Dialogue);
    read.parameters = analytics::logged::source_parameters(&analytics::SourceQuery {
        nodes: query.nodes.clone(),
        selection: Some(selection),
    });
    let answer = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        answer(&app, &identity, query),
    )
    .await
    .map_err(|_| {
        ApiError::from(mash_model::AppError::query_timeout(
            std::time::Duration::from_secs(30),
        ))
    })
    .and_then(std::convert::identity);
    #[cfg(any(test, feature = "test-support"))]
    timing.mark(Stage::AnswerInclusive);
    asking.answered(&app, &identity, read, &answer, |result| {
        let references = result
            .members
            .iter()
            .map(|member| (&member.node, &member.chat_id))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|(node, chat)| mash_history::history::usage::Reference {
                node: node.clone(),
                chat: Some(chat.clone()),
                ..Default::default()
            })
            .collect();
        (Some(result.coverage.processed_turns), references)
    });
    #[cfg(any(test, feature = "test-support"))]
    {
        timing.mark(Stage::Usage);
        timing.finish(); // Axum's final Json encoding happens after this return.
    }
    answer.map(Json)
}

async fn answer(
    app: &App,
    identity: &Identity,
    query: stored_topics::Query,
) -> Result<stored_topics::Result, ApiError> {
    #[cfg(any(test, feature = "test-support"))]
    let mut timing = Timer::new(Scope::Answer);
    query.validate()?;
    // Include empty authorized sources, and keep actual live roster replacement
    // fenced until this bounded read has checked its canonical certificate.
    let _roster = app.nodes.publication.read().await;
    #[cfg(any(test, feature = "test-support"))]
    timing.mark(Stage::RosterWait);
    let mut allowed = crate::analytics::nodes(app, identity);
    allowed.sort();
    allowed.dedup();
    let mut selection = query.selection.selection();
    selection.text = Some(analytics::Text::Dialogue);
    let mut selected = app
        .store
        .history()
        .selected_dialogue_topics(
            identity,
            &allowed,
            &analytics::SourceQuery {
                nodes: query.nodes.clone(),
                selection: Some(selection),
            },
        )
        .await?;
    #[cfg(any(test, feature = "test-support"))]
    timing.mark(Stage::StoreInclusive);
    let recipe = crate::topics::maintenance::recipe();
    // Unknown preparation or masking recipes cannot establish safe vectors or
    // terms. Keep the truthful certificate/coverage state, never expose them.
    if selected.recipe.as_deref() != Some(recipe.as_str()) {
        selected.topics.clear();
        selected.members.clear();
        selected.processed_turns = 0;
    }
    let freshness = match selected.freshness {
        TopicFreshness::Missing => Freshness::Missing,
        TopicFreshness::Current if selected.recipe.as_deref() == Some(recipe.as_str()) => {
            Freshness::Current
        }
        TopicFreshness::Current | TopicFreshness::Stale => Freshness::Stale,
    };
    let embeddings = match crate::topics::maintenance::embedder(app) {
        Ok(_) => Embeddings::Installed,
        Err(message) => Embeddings::Unavailable { message },
    };
    #[cfg(any(test, feature = "test-support"))]
    timing.mark(Stage::Availability);
    let result = representation(
        selected,
        query.selection,
        freshness,
        embeddings,
        app.store.responses(),
    )?;
    #[cfg(any(test, feature = "test-support"))]
    timing.mark(Stage::RepresentationInclusive);
    #[cfg(test)]
    if let Some(pause) = &app.prepare_pause {
        pause.arrived.notify_one();
        pause.resume.notified().await;
    }
    current(
        app,
        identity,
        &allowed,
        query.nodes,
        &result.source_revision,
    )
    .await?;
    #[cfg(any(test, feature = "test-support"))]
    {
        timing.mark(Stage::FinalRevision);
        timing.finish();
    }
    Ok(result)
}

async fn current(
    app: &App,
    identity: &Identity,
    allowed: &[String],
    nodes: Option<Vec<String>>,
    expected: &str,
) -> Result<(), ApiError> {
    let actual = app
        .store
        .history()
        .analytics_revision(identity, allowed, &analytics::RevisionQuery { nodes })
        .await?;
    if actual.source_revision != expected {
        return Err(mash_model::AppError::new(
            9,
            mash_model::ErrorKind::SourceChanged,
            "History changed while reading topics. Read topics again for current evidence.",
            false,
        )
        .into());
    }
    Ok(())
}

fn topic(topic: analytics::SelectedDialogueTopic) -> Topic {
    Topic {
        id: topic.id,
        level: topic.level,
        parent_id: topic.parent_id,
        title: topic.title,
        description: topic.description,
        chats: topic.chats,
        turns: topic.turns,
        centroid: topic.centroid,
    }
}

fn member(
    member: analytics::SelectedDialogueMember,
    policy: mash_model::redaction::Policy,
) -> Member {
    Member {
        node: member.node,
        source_id: member.source_id,
        chat_id: member.chat_id,
        turn_id: member.turn_id,
        message_ids: member.message_ids,
        topic_id: member.topic_id,
        title: policy.text(&member.title),
        timestamp: member.timestamp,
    }
}

fn representation(
    selected: analytics::SelectedDialogueTopics,
    scope: analytics::QueryScope,
    freshness: Freshness,
    embeddings: Embeddings,
    policy: mash_model::redaction::Policy,
) -> Result<stored_topics::Result, ApiError> {
    #[cfg(any(test, feature = "test-support"))]
    let mut timing = Timer::new(Scope::Representation);
    let classified_turns = selected
        .members
        .iter()
        .filter(|member| member.topic_id.is_some())
        .count() as u64;
    let mut warnings = Vec::new();
    if freshness != Freshness::Current {
        warnings.push("The stored hierarchy is not current for the complete authorized history and recipe. Reading does not rebuild it.".into());
    }
    if selected.processed_turns < selected.selected_turns {
        warnings.push(
            "Some selected dialogue turns have no compatible stored topic evidence yet.".into(),
        );
    }
    let result = stored_topics::Result {
        kind: Kind::StoredTopics,
        format_version: 1,
        scope,
        source_revision: selected.source_revision,
        sources: selected.sources,
        generation: selected.generation,
        recipe: selected.recipe,
        freshness,
        embeddings,
        methods: Methods {
            grouping: (freshness == Freshness::Current)
                .then(|| mash_history::history::DIALOGUE_GROUPING.into()),
            preparation: (freshness == Freshness::Current)
                .then(|| mash_history::history::DIALOGUE_PREPARATION.into()),
            keywords: (freshness == Freshness::Current)
                .then(|| mash_history::history::DIALOGUE_KEYWORDS.into()),
            embedding: (freshness == Freshness::Current)
                .then(|| mash_search::semantic::SHARED_EMBEDDING_GENERATION.into()),
        },
        topics: selected.topics.into_iter().map(topic).collect(),
        members: selected
            .members
            .into_iter()
            .map(|row| member(row, policy))
            .collect(),
        coverage: Coverage {
            selected_turns: selected.selected_turns,
            processed_turns: selected.processed_turns,
            classified_turns,
            outlier_turns: selected.processed_turns - classified_turns,
        },
        warnings,
    };
    #[cfg(any(test, feature = "test-support"))]
    timing.mark(Stage::MapMask);
    if serde_json::to_vec(&result)
        .map_err(|_| mash_model::AppError::internal("topic result could not be encoded"))?
        .len()
        > 16 * 1024 * 1024
    {
        return Err(mash_model::AppError::usage(
            "selected topics exceed the response limit; select fewer chats or a shorter period",
        )
        .into());
    }
    #[cfg(any(test, feature = "test-support"))]
    {
        timing.mark(Stage::JsonBound);
        timing.finish();
    }
    Ok(result)
}
