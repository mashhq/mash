use super::usage::{Asking, Read};
use super::{ApiError, App, Identity};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};
use mash_history::history::analytics;
use mash_history::history::usage::Operation;

pub(super) fn nodes(app: &App, identity: &Identity) -> Vec<String> {
    app.nodes
        .current()
        .tokens
        .values()
        .filter(|node| node.group_id == identity.group_id)
        .map(|node| node.node_id.clone())
        .collect()
}

/// A read of analytics: its kind, measures or relations and window, never
/// its text, so the log shows which questions are slow.
fn analytics_read(operation: Operation, parameters: serde_json::Value) -> Read {
    let mut read = Read::new(operation);
    read.parameters = parameters;
    read
}

pub(super) async fn source(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<super::window::Client>>,
    asking: Asking,
    Json(input): Json<analytics::SourceQuery>,
) -> Result<Json<analytics::Dataset>, ApiError> {
    source_data(&app, &identity, client.as_deref(), asking, &input)
        .await
        .map(Json)
}

/// The same authorized, fitted and usage-recorded source read for HTTP and
/// service-owned numerical work. Supplied datasets never grant read authority.
pub(super) async fn source_data(
    app: &App,
    identity: &Identity,
    client: Option<&super::window::Client>,
    asking: Asking,
    input: &analytics::SourceQuery,
) -> Result<analytics::Dataset, ApiError> {
    let read = analytics_read(
        Operation::AnalyticsSource,
        analytics::logged::source_parameters(input),
    );
    let answer = source_answer(app, identity, client, input).await;
    asking.answered(app, identity, read, &answer, |dataset| {
        (super::reads::count(dataset.chats.len()), Vec::new())
    });
    answer
}

async fn source_answer(
    app: &App,
    identity: &Identity,
    client: Option<&super::window::Client>,
    input: &analytics::SourceQuery,
) -> Result<analytics::Dataset, ApiError> {
    super::window::require_custom(
        client,
        input.selection.as_ref().is_some_and(|selection| {
            selection.exporters.is_some()
                || selection
                    .agents
                    .as_ref()
                    .is_some_and(|agents| agents.contains(&mash_model::provider::Provider::Custom))
        }),
    )?;
    super::window::require_grok(
        client,
        input
            .selection
            .as_ref()
            .and_then(|selection| selection.agents.as_ref())
            .is_some_and(|agents| agents.contains(&mash_model::provider::Provider::Grok)),
    )?;
    let mut result = app
        .store
        .history()
        .analytics_source(identity, &nodes(app, identity), input)
        .await?;
    super::window::require_custom(
        client,
        result
            .chats
            .iter()
            .any(|chat| chat.agent == mash_model::provider::Provider::Custom),
    )?;
    super::window::require_grok(
        client,
        result
            .chats
            .iter()
            .any(|chat| chat.agent == mash_model::provider::Provider::Grok),
    )?;
    super::window::fit_analytics_chats(client, &mut result.chats);
    Ok(result)
}

pub(super) async fn revision(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(input): Json<analytics::RevisionQuery>,
) -> Result<Json<analytics::Revision>, ApiError> {
    Ok(Json(
        app.store
            .history()
            .analytics_revision(&identity, &nodes(&app, &identity), &input)
            .await?,
    ))
}

pub(super) async fn catalog(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<super::window::Client>>,
    Json(input): Json<analytics::RevisionQuery>,
) -> Result<Json<analytics::Catalog>, ApiError> {
    let mut result = app
        .store
        .history()
        .analytics_catalog(&identity, &nodes(&app, &identity), &input)
        .await?;
    if let Some(readable) = super::window::readable_providers(client.as_deref()) {
        let before = result.chats.len();
        result.chats.retain(|chat| readable.contains(&chat.agent));
        result.truncated |= result.chats.len() != before;
    }
    super::window::fit_analytics_chats(client.as_ref().map(|client| &client.0), &mut result.chats);
    Ok(Json(result))
}

pub(super) async fn schema() -> Json<analytics::Schema> {
    Json(analytics::schema())
}

pub(super) async fn query(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<super::window::Client>>,
    asking: Asking,
    Json(input): Json<analytics::Query>,
) -> Result<Json<analytics::ResultSet>, ApiError> {
    query_data(&app, &identity, client.as_deref(), asking, &input)
        .await
        .map(Json)
}

/// Service-owned reflection queries use the same restricted reader, protocol
/// fitting and usage accounting as a request to the analytical query route.
pub(super) async fn query_data(
    app: &App,
    identity: &Identity,
    client: Option<&super::window::Client>,
    asking: Asking,
    input: &analytics::Query,
) -> Result<analytics::ResultSet, ApiError> {
    let read = analytics_read(
        Operation::AnalyticsQuery,
        analytics::logged::query_parameters(input),
    );
    let answer = app
        .store
        .history()
        .analyze(identity, &nodes(app, identity), input)
        .await
        .map(|mut result| {
            super::window::fit_result(client, &mut result);
            result
        })
        .map_err(ApiError::from);
    asking.answered(app, identity, read, &answer, |result| {
        (super::reads::count(result.rows.len()), Vec::new())
    });
    answer
}

pub(super) async fn builder_catalog(
    client: Option<Extension<super::window::Client>>,
) -> Json<analytics::builder::Catalog> {
    let mut catalog = analytics::builder::catalog();
    super::window::fit_builder_catalog(client.as_deref(), &mut catalog);
    Json(catalog)
}

/// A request that is JSON but not a builder request is the caller's mistake
/// like any other the builder rejects: answer 400 and pass on what the reader
/// found, which names the unknown key or operator and the valid ones.
fn builder_request(
    input: Result<Json<analytics::builder::Request>, JsonRejection>,
) -> Result<analytics::builder::Request, ApiError> {
    match input {
        Err(JsonRejection::JsonDataError(error)) => {
            let detail = std::error::Error::source(&error)
                .map_or_else(|| "unreadable fields".to_owned(), ToString::to_string);
            Err(mash_model::AppError::usage(format!("invalid builder request: {detail}")).into())
        }
        input => super::json(input),
    }
}

pub(super) async fn builder_inspect(
    input: Result<Json<analytics::builder::Request>, JsonRejection>,
) -> Result<Json<analytics::builder::Inspection>, ApiError> {
    let input = builder_request(input)?;
    Ok(Json(
        mash_search::blocking(move || analytics::builder::compile(&input)).await?,
    ))
}

pub(super) async fn builder_query(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<super::window::Client>>,
    asking: Asking,
    input: Result<Json<analytics::builder::Request>, JsonRejection>,
) -> Result<Json<analytics::BuilderResponse>, ApiError> {
    let input = builder_request(input)?;
    let read = analytics_read(
        Operation::AnalyticsMeasures,
        analytics::logged::builder_parameters(&input),
    );
    let answer = app
        .store
        .history()
        .analyze_builder(&identity, &nodes(&app, &identity), input)
        .await
        .map(|mut response| {
            super::window::fit_result(client.as_deref(), &mut response.result);
            Json(response)
        })
        .map_err(ApiError::from);
    asking.answered(&app, &identity, read, &answer, |response| {
        (super::reads::count(response.result.rows.len()), Vec::new())
    });
    answer
}

#[cfg(test)]
mod tests {
    use axum::{
        Json, body::Body, extract::FromRequest, http::Request, http::StatusCode,
        response::IntoResponse,
    };
    use serde_json::{Value, json};

    /// The inspect route as served: the body is read as the route reads it.
    async fn inspect(body: String) -> (StatusCode, Value) {
        let request = Request::post("/v1/analytics/builder/inspect")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let response = super::builder_inspect(Json::from_request(request, &()).await)
            .await
            .into_response();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    #[tokio::test]
    async fn analytics_builder_mistakes_answer_400_and_name_the_valid_choices() {
        for (request, expected) in [
            (
                json!({"version":1,"measures":[{"name":"prompts"}],"colour":"red"}),
                vec!["colour", "group_by", "order_by"],
            ),
            (
                json!({"version":1,"measures":[{"name":"prompts"}],
                    "filter":{"op":"like","field":"agent","value":"c%"}}),
                vec!["like", "eq", "not_in", "contains"],
            ),
            (
                json!({"version":1,"measures":[{"name":"prompts"}],
                    "group_by":[{"kind":"time","field":"created_at","bucket":"hour","timezone":"UTC","alias":"hour"}]}),
                vec!["hour", "day", "week", "month"],
            ),
            (
                json!({"version":1,"measures":[{"name":"prompts"}],
                    "group_by":[{"kind":"time","field":"created_at","bucket":"day","timezone":"Mars/Olympus","alias":"day"}]}),
                vec!["unknown time zone \"Mars/Olympus\""],
            ),
            (
                json!({"version":1,"measures":[{"name":"prompts"},{"name":"turns"}]}),
                vec!["prompts (messages grain); turns (turns grain)"],
            ),
        ] {
            let (status, body) = inspect(request.to_string()).await;
            let message = body["error"]["message"].as_str().unwrap();
            assert_eq!(status, StatusCode::BAD_REQUEST, "{message}");
            assert_eq!(body["error"]["kind"], "usage");
            for part in expected {
                assert!(message.contains(part), "{message}");
            }
            assert!(
                !message.contains("Some(") && !message.contains("enum"),
                "{message}"
            );
        }
    }

    #[tokio::test]
    async fn analytics_builder_malformed_json_keeps_its_plain_answer() {
        let (status, body) = inspect("{".into()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["message"], "invalid JSON request");
    }
}
