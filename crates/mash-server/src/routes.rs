//! The server's route table, and the contract derived from it.
use super::chats::{catalog, list_chats};
use super::reads::{chat_page, get_record, list_records, view};
use super::{
    App, admin, attachments, contexts, events, fingerprints, freshness, group_status, ingestion,
    join, presence, query, search,
};
use axum::Router;

/// Every route, and the `OpenAPI` document `aide` derives from the handlers'
/// own request and answer types.
#[expect(
    clippy::too_many_lines,
    reason = "one table of every route keeps the service's surface in one place"
)]
pub(crate) fn api() -> (Router<App>, aide::openapi::OpenApi) {
    use aide::axum::routing::{get, post, post_with};
    use axum::Json;
    use mash_protocol::shared::protocol;
    use mash_storage::records;
    let mut document = aide::openapi::OpenApi {
        info: aide::openapi::Info {
            title: "mash-server".into(),
            description: Some(
                "The Mash service API. Every history request carries a machine's bearer token. Requests name the client's protocol in `x-mash-protocol` and release in `x-mash-version`; answers name the service's protocol, the oldest client protocol it serves (`x-mash-oldest-protocol`) and its release. Generated from the server's routes."
                    .into(),
            ),
            version: mash_model::service_protocol::PROTOCOL.to_string(),
            ..Default::default()
        },
        ..Default::default()
    };
    let router = aide::axum::ApiRouter::new()
        .api_route("/v1/freshness", get(freshness))
        .api_route("/v1/coverage", post(super::coverage::read))
        .api_route("/v1/search", post(search::search))
        .api_route("/v1/search/typing", post(search::typing))
        .api_route("/v1/chats", post(list_chats))
        .api_route("/v1/records", post(list_records))
        .api_route("/v1/record", post(get_record))
        .api_route(
            "/v1/records/mutate",
            post_with(super::memory::mutate, |operation| {
                operation.input::<Json<records::Mutation>>()
            }),
        )
        .api_route("/v1/records/capture", post(super::memory::capture))
        .api_route("/v1/records/matches", post(super::memory::matches))
        .api_route("/v1/records/extraction", post(super::memory::extraction))
        .api_route(
            "/v1/records/extract",
            post_with(super::memory::extract, |operation| {
                operation.input::<Json<records::extraction::Request>>()
            }),
        )
        .api_route("/v1/records/recall", post(super::memory::recall))
        .api_route("/v1/records/queue", post(super::memory::queue))
        .api_route(
            "/v1/records/review",
            post_with(super::memory::review, |operation| {
                operation.input::<Json<records::review::Request>>()
            }),
        )
        .merge(super::projects::routes())
        .api_route("/v1/usage/clear", post(super::usage::clear))
        .api_route("/v1/usage/fence", get(super::usage::client::fence))
        .api_route(
            "/v1/usage/observations",
            post_with(super::usage::client::upload, |operation| {
                operation.input::<Json<mash_protocol::usage::Upload>>()
            }),
        )
        .api_route(
            "/v1/usage/question",
            post_with(super::questions::log, |operation| {
                operation.input::<Json<mash_protocol::shared::protocol::questions::QuestionLog>>()
            }),
        )
        .api_route(
            "/v1/usage/question/feedback",
            post_with(super::questions::feedback, |operation| {
                operation.input::<Json<mash_protocol::shared::protocol::questions::Feedback>>()
            }),
        )
        .api_route(
            "/v1/forget",
            post_with(super::mutations::forget, |operation| {
                operation.input::<Json<protocol::Forget>>()
            }),
        )
        .api_route("/v1/catalog", get(catalog))
        .api_route("/v1/chat", post(chat_page))
        // What is read beside a chat: its chapters and its typed references.
        .merge(super::chapters::routes().merge(super::references::routes()))
        .merge(super::annotations::routes())
        .merge(super::topics::routes())
        .merge(super::graph::routes())
        // The model gateway: what it offers this machine's group, and the
        // model service's listing and completions, sent on with its key.
        .api_route("/v1/assistant", get(super::assistant::status))
        .api_route(
            "/v1/assistant/ask",
            post_with(super::assistant::chat::ask, |operation| {
                operation.input::<Json<mash_protocol::shared::protocol::assistant::Question>>()
            })
            .layer(axum::extract::DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
        .api_route(
            "/v1/assistant/ask-with-tools",
            post_with(super::assistant::chat::ask_with_tools, |operation| {
                operation.input::<Json<mash_protocol::shared::protocol::assistant::ToolQuestion>>()
            })
            .layer(axum::extract::DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
        .api_route(
            "/v1/assistant/{dialect}/models",
            get(super::assistant::models),
        )
        .api_route(
            "/v1/assistant/{dialect}/chat/completions",
            post(super::assistant::completions),
        )
        .api_route("/v1/view", post(view))
        .api_route("/v1/contexts", post(contexts::read))
        .api_route("/v1/query", post(query))
        .api_route("/v1/analytics/source", post(super::analytics::source))
        .api_route("/v1/analytics/revision", post(super::analytics::revision))
        .api_route("/v1/analytics/catalog", post(super::analytics::catalog))
        .api_route("/v1/analytics/schema", get(super::analytics::schema))
        .api_route("/v1/analytics/query", post(super::analytics::query))
        .api_route(
            "/v1/analytics/interpret",
            post_with(super::insights::interpret, |operation| {
                operation.input::<Json<mash_protocol::insights::interpret::Request>>()
            }),
        )
        .api_route("/v1/analytics/topics", post(super::stored_topics::read))
        .api_route("/v1/analytics/runtime", post(super::insights::run))
        .api_route(
            "/v1/analytics/builder/catalog",
            get(super::analytics::builder_catalog),
        )
        .api_route(
            "/v1/analytics/builder/inspect",
            post_with(super::analytics::builder_inspect, |operation| {
                operation.input::<Json<mash_history::history::analytics::builder::Request>>()
            }),
        )
        .api_route(
            "/v1/analytics/builder/query",
            post_with(super::analytics::builder_query, |operation| {
                operation.input::<Json<mash_history::history::analytics::builder::Request>>()
            }),
        )
        .api_route(
            "/v1/analytics/report-writing",
            post_with(super::insights::report_writing, |operation| {
                operation.input::<Json<mash_protocol::insights::report_writing::Action>>()
            }),
        )
        .api_route("/v1/fingerprints", get(fingerprints))
        .api_route("/v1/attachments", post(attachments::list))
        .api_route("/v1/attachment", post(attachments::get))
        .api_route("/v1/ingestion", post(ingestion::receive))
        .api_route("/v1/ingestion/batch", post(ingestion::receive_batch))
        .api_route("/v1/archive", get(super::archive::export))
        .api_route("/v1/archive/import", post(super::archive::import))
        .api_route("/v1/events", get(events::listen))
        .api_route("/v1/join/check", post(join::check))
        .api_route("/v1/join", post(join::redeem))
        .merge(super::connection::routes())
        .api_route("/v1/status", get(group_status::read))
        .api_route("/v1/heartbeat", post(presence::heartbeat))
        .api_route("/v1/admin/machines", get(admin::overview))
        .api_route("/v1/admin/add", post(admin::add))
        .api_route("/v1/admin/replace", post(admin::replace))
        .api_route("/v1/admin/remove", post(admin::remove))
        .api_route("/v1/admin/delete", post(admin::delete))
        .finish_api(&mut document);
    (router, document)
}

/// The served application: every route behind node authorization, with the
/// answers for methods and routes the server does not have.
pub(crate) fn router(app: App) -> Router {
    let router = api().0;
    router
        .method_not_allowed_fallback(|| async {
            super::ApiError(
                axum::http::StatusCode::METHOD_NOT_ALLOWED,
                mash_model::AppError::usage("unsupported API method"),
            )
        })
        .fallback(|| async {
            super::ApiError(
                axum::http::StatusCode::NOT_FOUND,
                mash_model::AppError::usage("unknown API route"),
            )
        })
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024))
        .layer(
            tower_http::compression::CompressionLayer::new()
                .quality(tower_http::CompressionLevel::Fastest),
        )
        .layer(axum::middleware::from_fn_with_state(
            app.clone(),
            super::authorize,
        ))
        // Outermost, so every answer names the service's protocol, even a
        // refused credential's.
        .layer(axum::middleware::from_fn(super::window::negotiate))
        .with_state(app)
}

/// The contract as JSON, with each schema under a name of its own.
#[cfg(test)]
pub(crate) fn document() -> serde_json::Value {
    let mut document = serde_json::to_value(api().1).unwrap_or_default();
    crate::openapi::settle(
        &mut document,
        "Request",
        &[
            ("direction", "ChatListRequest"),
            ("group_by", "QueryRequest"),
            ("attachment_id", "AttachmentRequest"),
        ],
    );
    crate::openapi::settle(&mut document, "Filter", &[("chat", "QueryFilter")]);
    crate::openapi::settle(&mut document, "Scope", &[("after", "CoverageScope")]);
    crate::openapi::sorted(document)
}
