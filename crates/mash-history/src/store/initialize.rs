use super::{Store, ownership};
use crate::{
    AppError,
    history::HistoryStore,
    shared::server::{
        Identity,
        configuration::{Configuration, env_name, required_endpoint},
    },
    views::qdrant as qdrant_index,
};
use std::{collections::HashSet, sync::Arc};

/// Bound on one Qdrant response; documents are read a page at a time.
const RESPONSE_BYTES: usize = 64 * 1024 * 1024;

/// Open the store for configured and enrolled machines, including pending joins.
pub async fn initialize(
    config: &Configuration,
    members: &[Identity],
    activate_views: bool,
    activate_query: bool,
    activate_memory: bool,
) -> Result<Store, AppError> {
    with_history(
        config,
        members,
        activate_views,
        activate_query,
        activate_memory,
        None,
    )
    .await
}

/// A real service fixture whose canonical history belongs only to this test.
#[cfg(any(test, feature = "test-support"))]
pub async fn initialize_for_test(
    config: &Configuration,
    members: &[Identity],
) -> Result<Store, AppError> {
    let history = HistoryStore::for_test_with_analytics().await?;
    with_history(config, members, false, false, false, Some(history)).await
}

async fn with_history(
    config: &Configuration,
    members: &[Identity],
    activate_views: bool,
    activate_query: bool,
    activate_memory: bool,
    fixture_history: Option<HistoryStore>,
) -> Result<Store, AppError> {
    let groups: HashSet<_> = members.iter().map(|id| id.group_id.clone()).collect();
    let groups = groups.into_iter().collect::<Vec<_>>();
    let url = required_endpoint(config.qdrant_url_env.as_ref(), "qdrant_url_env", "HTTP")?;
    let grpc = config.qdrant_grpc_url_env.as_ref();
    let grpc_url = required_endpoint(grpc, "qdrant_grpc_url_env", "gRPC")?;
    let key = config
        .qdrant_api_key_env
        .as_ref()
        .map(|name| {
            env_name(name)?;
            std::env::var(name)
                .map_err(|_| AppError::configuration(format!("set {name} to the Qdrant API key")))
        })
        .transpose()?;
    let root = config.data_dir()?;
    let owner = crate::blocking(move || ownership::claim(&root)).await?;
    let history = match fixture_history {
        Some(history) => history,
        None => {
            HistoryStore::open_for_service(
                &config.database_url()?,
                &config.analytics_database_url()?,
                config.diagnostics.explain_analytics_over_ms,
            )
            .await?
        }
    };
    for identity in members {
        history.admit(identity).await?;
    }
    // Renamed repositories that chats stored before projects show.
    history.detect_renames().await?;
    // Sessions, spans and program fields for chats stored before their
    // rules, or under older ones: in the background, so the service answers
    // meanwhile and its coverage says what is still missing.
    let deriving = history.clone();
    tokio::spawn(async move {
        match deriving.backfill_activity().await {
            Ok(0) => {}
            Ok(derived) => tracing::info!(derived, "derived activity for stored chats"),
            Err(error) => {
                tracing::warn!(message = %error.error.message, "could not derive activity for stored chats");
            }
        }
    });
    let views = qdrant_index::Store::connect(
        (&url, &grpc_url),
        key.as_deref(),
        &groups,
        384,
        RESPONSE_BYTES,
        config.views.query.vector_search,
        qdrant_index::MemoryPolicy {
            tier: config.qdrant_memory,
            activate: activate_memory,
        },
    )
    .await?
    .with_build(config.views.build.clone());
    ownership::mark(&views, &groups, activate_views).await?;
    let mut selected = HashSet::new();
    for identity in members {
        if selected.insert(&identity.group_id) {
            let group_store = views.clone().with_query(
                config
                    .views
                    .query
                    .groups
                    .get(&identity.group_id)
                    .copied()
                    .unwrap_or(config.views.query.vector_search),
            );
            group_store.select_views(identity, activate_views).await?;
            group_store.select_query(identity, activate_query).await?;
        }
    }
    let mut store = Store::new(history, views, config.max_upload_bytes()?, members);
    store.owner = Some(Arc::new(owner));
    Ok(store.with_embeddings(config.embeddings.clone()))
}
