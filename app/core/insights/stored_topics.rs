//! Read the service-owned hierarchy; never invoke the numerical runtime.
use crate::{AppError, config::ResolvedConfig};
pub use mash_protocol::insights::stored_topics::*;

pub async fn run(
    configuration: &ResolvedConfig,
    query: Query,
) -> std::result::Result<Result, AppError> {
    query.validate()?;
    let result = crate::shared::client::analytics::stored_topics(
        super::super::required_shared(configuration)?,
        &query,
    )
    .await?;
    if result.format_version != 1 || result.generation < 0 || result.scope != query.selection {
        return Err(AppError::schema(
            "Mash returned an unsupported stored-topic result; upgrade the service and client together.",
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stored_topics_use_the_service_without_a_local_runtime_or_model() {
        use axum::{Json, Router, routing::post};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("node.toml");
        std::fs::write(&path, format!("version=1\nproviders={{}}\n[server]\napi_url=\"http://{address}\"\ngroup_id=\"personal\"\nnode_id=\"desktop\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n")).unwrap();
        let configuration = crate::config::load(Some(&path)).unwrap();
        let app = Router::new().route("/v1/analytics/topics", post(|Json(query): Json<Query>| async move {
            assert_eq!(query.nodes, Some(vec!["laptop".into()]));
            Json(serde_json::json!({"kind":"stored_topics","format_version":1,"scope":query.selection,"source_revision":"r","sources":[],"generation":0,"recipe":null,"freshness":"missing","embeddings":{"state":"unavailable","message":"not installed"},"methods":{"grouping":null,"preparation":null,"keywords":"scoped","embedding":null},"topics":[],"members":[],"coverage":{"selected_turns":0,"processed_turns":0,"classified_turns":0,"outlier_turns":0},"warnings":[]}))
        }));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let answer = super::super::run(
            &configuration,
            super::super::Request::StoredTopics(Box::new(Query {
                nodes: Some(vec!["laptop".into()]),
                selection: mash_protocol::analytics::QueryScope::default(),
            })),
        )
        .await
        .unwrap();
        let super::super::Response::StoredTopics(result) = answer else {
            panic!("stored hierarchy response")
        };
        assert_eq!(result.freshness, Freshness::Missing);
        assert!(matches!(result.embeddings, Embeddings::Unavailable { .. }));
        server.abort();
    }
}
