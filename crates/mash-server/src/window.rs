//! The protocol window at the service's door: every answer names the
//! service's protocol, the oldest client protocol it serves and its release,
//! and a request from a client outside that window is refused before any
//! route reads it, with guidance naming both sides.
//!
//! A request without a protocol header is protocol 0, a Mash from before
//! protocol versions. Handlers that must answer an older client differently
//! read the client's [`Client`] from the request's extensions.
//!
//! The one exception is the readiness probe, `GET /v1/freshness`: health
//! checks, supervisors and `curl` call it without naming a protocol, so it is
//! served to any client. It only reads, and its answer still names the
//! service's protocol, so a client learns from it whether it is served.
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use mash_model::service_protocol::{
    OLDEST_CLIENT, OLDEST_HEADER, PROTOCOL, PROTOCOL_HEADER, VERSION_HEADER, parse, release,
    service_refusal,
};
mod custom;
mod grok;
mod names;
pub(crate) use custom::require_custom;
pub(crate) use grok::{
    fit_builder_catalog, fit_freshness, fit_search, readable_providers, require_grok,
};
pub(crate) use names::Named;

/// This service's release, as its answers name it.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The readiness route probes call, served outside the window.
const PROBE: &str = "/v1/freshness";

/// The protocol and release a request's client named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    pub protocol: u32,
    pub version: Option<String>,
}

/// The first protocol whose clients read a record body's `icon`. An older
/// client refuses a body field it does not know, so it is sent none.
const RECORD_ICONS: u32 = 2;

/// Leave a record's topic icon out of an answer to a client too old to read
/// it. A request that named no client is served as this build's own.
pub(crate) fn fit_records<'a>(
    client: Option<&Client>,
    bodies: impl IntoIterator<Item = &'a mut mash_storage::records::Body>,
) {
    if client.is_some_and(|client| client.protocol < RECORD_ICONS) {
        for body in bodies {
            body.icon = None;
        }
    }
}

/// The first protocol whose clients read a chat's resolved project. An
/// older client refuses a catalogue row with a field it does not know.
const CHAT_PROJECTS: u32 = 2;

/// Leave chats' resolved projects and typed references out of an answer to
/// a client too old to read them.
pub(crate) fn fit_chats<'a>(
    client: Option<&Client>,
    chats: impl IntoIterator<Item = &'a mut mash_storage::chat_catalog::Chat>,
) {
    for chat in chats {
        if client.is_some_and(|client| client.protocol < 5) {
            chat.metadata.delivery = None;
        }
        if client.is_some_and(|client| client.protocol < CHAT_PROJECTS) {
            chat.metadata.project_key = None;
            chat.metadata.project_name = None;
            chat.references.clear();
        }
    }
}

pub(crate) fn fit_messages(
    client: Option<&Client>,
    messages: &mut [mash_storage::storage::Message],
) {
    if client.is_some_and(|client| client.protocol < 5) {
        for message in messages {
            message.source = None;
        }
    }
}

pub(crate) fn fit_candidates(
    client: Option<&Client>,
    candidates: &mut mash_protocol::shared::protocol::Candidates,
) {
    if client.is_some_and(|client| client.protocol < 5) {
        for hit in candidates
            .lexical
            .iter_mut()
            .chain(&mut candidates.semantic)
        {
            hit.metadata.delivery = None;
        }
    }
}

pub(crate) async fn negotiate(mut request: Request, next: Next) -> Response {
    let headers = request.headers();
    let protocol = headers
        .get(PROTOCOL_HEADER)
        .map(|value| parse(value.as_bytes()));
    let version = headers
        .get(VERSION_HEADER)
        .and_then(|value| release(value.as_bytes()));
    let probe = request.method() == Method::GET && request.uri().path() == PROBE;
    let refusal = match protocol.unwrap_or(Some(0)) {
        None if probe => Ok(0),
        Some(protocol) if probe => Ok(protocol),
        None => Err(mash_model::AppError::usage(
            "invalid x-mash-protocol header",
        )),
        Some(protocol) => {
            service_refusal(protocol, version.as_deref(), VERSION).map_or(Ok(protocol), Err)
        }
    };
    let mut response = match refusal {
        Err(refusal) => super::ApiError(StatusCode::BAD_REQUEST, refusal).into_response(),
        Ok(protocol) => {
            request
                .extensions_mut()
                .insert(Client { protocol, version });
            next.run(request).await
        }
    };
    let headers = response.headers_mut();
    headers.insert(PROTOCOL_HEADER, HeaderValue::from(PROTOCOL));
    headers.insert(OLDEST_HEADER, HeaderValue::from(OLDEST_CLIENT));
    headers.insert(VERSION_HEADER, HeaderValue::from_static(VERSION));
    response
}

/// Analytical chat rows also deny unknown fields in protocol 1.
pub(crate) fn fit_analytics_chats(
    client: Option<&Client>,
    chats: &mut [mash_history::history::analytics::Chat],
) {
    if client.is_some_and(|client| client.protocol < CHAT_PROJECTS) {
        for chat in chats {
            chat.project_key = None;
            chat.project_name = None;
        }
    }
}

/// A result's coverage of derived fields is new in protocol 5; older
/// clients deny the unknown field.
pub(crate) fn fit_result(
    client: Option<&Client>,
    result: &mut mash_history::history::analytics::ResultSet,
) {
    if client.is_some_and(|client| client.protocol < 5) {
        result.provenance.coverage.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::{Client, VERSION, negotiate};
    use axum::Extension;
    use mash_model::service_protocol::{
        OLDEST_CLIENT, OLDEST_HEADER, PROTOCOL, PROTOCOL_HEADER, VERSION_HEADER,
    };

    #[test]
    fn older_clients_do_not_receive_result_coverage() {
        let value = serde_json::json!({"columns":[], "rows":[], "truncated":false, "warnings":[],
            "provenance":{"source_revision":"r", "sources":[], "sql":"", "parameters":{},
                "executed_at":"", "scope":null, "excluded_undated_messages":0,
                "coverage":[{"field":"sessions", "chats":2, "current":1, "missing":1}]}});
        for (protocol, kept) in [(4, false), (5, true)] {
            let mut result: mash_history::history::analytics::ResultSet =
                serde_json::from_value(value.clone()).unwrap();
            let client = Client {
                protocol,
                version: None,
            };
            super::fit_result(Some(&client), &mut result);
            let sent = serde_json::to_value(&result).unwrap();
            assert_eq!(sent["provenance"].get("coverage").is_some(), kept);
        }
    }

    #[test]
    fn older_clients_do_not_receive_message_source_fields() {
        let value = serde_json::json!({"id":"m", "ordinal":0, "role":"user", "content":"hello",
            "created_at":null, "source":{"source_message_id":"M1"}});
        let message: mash_storage::storage::Message = serde_json::from_value(value).unwrap();
        let old = Client {
            protocol: 4,
            version: None,
        };
        let mut messages = vec![message];
        super::fit_messages(Some(&old), &mut messages);
        assert!(
            serde_json::to_value(&messages[0])
                .unwrap()
                .get("source")
                .is_none()
        );
    }

    #[test]
    fn chat_references_are_only_sent_to_clients_that_read_them() {
        use mash_model::references::{Kind, Reference, Relation};
        let chat = mash_storage::chat_catalog::Chat {
            chat_id: "chat".into(),
            first_message_id: None,
            subagents: 0,
            provider: mash_model::provider::Provider::Codex,
            node_id: "node".into(),
            metadata: mash_storage::search_results::ChatMetadata::default(),
            references: vec![Reference {
                message_id: "message".into(),
                kind: Kind::Commit,
                repository: "github.com/example/atlas".into(),
                key: "abc1234".into(),
                relation: Relation::Made,
            }],
        };
        for protocol in [1, 2] {
            let mut rows = [chat.clone()];
            super::fit_chats(
                Some(&Client {
                    protocol,
                    version: None,
                }),
                &mut rows,
            );
            let sent = serde_json::to_value(&rows[0]).unwrap();
            assert_eq!(sent.get("references").is_some(), protocol >= 2);
            assert_eq!(rows[0].chat_id, chat.chat_id);
        }
    }

    #[test]
    fn analytical_project_fields_are_only_sent_to_clients_that_read_them() {
        let chat: mash_history::history::analytics::Chat =
            serde_json::from_value(serde_json::json!({
                "source_id": "node", "id": "chat", "agent": "codex", "title": null,
                "project": "/src/project", "repository": "owner/project",
                "project_key": "github.com/owner/project", "project_name": "Project",
                "started_at": null, "updated_at": null
            }))
            .unwrap();
        for protocol in [1, 2] {
            let mut rows = [chat.clone()];
            super::fit_analytics_chats(
                Some(&Client {
                    protocol,
                    version: None,
                }),
                &mut rows,
            );
            let sent = serde_json::to_value(&rows[0]).unwrap();
            assert_eq!(sent.get("project_key").is_some(), protocol >= 2);
            assert_eq!(sent.get("project_name").is_some(), protocol >= 2);
            assert_eq!(rows[0].repository, chat.repository);
            assert_eq!(rows[0].project, chat.project);
        }
    }

    #[test]
    fn a_records_icon_is_left_out_for_clients_that_would_refuse_it() {
        let body = || -> mash_storage::records::Body {
            serde_json::from_value(serde_json::json!({
                "statement": "Deploy from main", "review": "established",
                "details": {"kind": "note", "state": "active"}, "effective_at": null,
                "recorded_by": "agent", "icon": "rocket"
            }))
            .unwrap()
        };
        let sent = |client: Option<u32>| {
            let client = client.map(|protocol| Client {
                protocol,
                version: None,
            });
            let mut bodies = [body()];
            super::fit_records(client.as_ref(), &mut bodies);
            bodies[0].icon
        };
        assert_eq!(sent(Some(1)), None);
        assert!(sent(Some(2)).is_some());
        assert!(sent(None).is_some());
        // Everything else of the body is sent as it is.
        let mut old = [body()];
        let client = Client {
            protocol: 1,
            version: None,
        };
        super::fit_records(Some(&client), &mut old);
        assert_eq!(
            mash_storage::records::Body {
                icon: body().icon,
                ..old[0].clone()
            },
            body()
        );
    }

    async fn serve() -> String {
        let router = axum::Router::new()
            .route("/v1/echo", axum::routing::get(echo).post(echo))
            .route(super::PROBE, axum::routing::get(echo).post(echo))
            .layer(axum::middleware::from_fn(negotiate));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }

    async fn echo(Extension(client): Extension<Client>) -> String {
        client.protocol.to_string()
    }

    async fn call(url: &str, protocol: Option<&str>) -> reqwest::Response {
        send(
            reqwest::Client::new().get(format!("{url}/v1/echo")),
            protocol,
        )
        .await
    }

    async fn send(request: reqwest::RequestBuilder, protocol: Option<&str>) -> reqwest::Response {
        let mut request = request.header(VERSION_HEADER, "0.0.1");
        if let Some(protocol) = protocol {
            request = request.header(PROTOCOL_HEADER, protocol);
        }
        request.send().await.unwrap()
    }

    fn header(response: &reqwest::Response, name: &str) -> String {
        response.headers()[name].to_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn the_service_serves_its_window_and_refuses_the_rest_with_guidance() {
        let url = serve().await;
        // The service's own protocol, the one behind it, and a client from
        // before protocol versions (protocol 0) while the window reaches it.
        let mut served = vec![Some(PROTOCOL.to_string()), Some(OLDEST_CLIENT.to_string())];
        if OLDEST_CLIENT == 0 {
            served.push(None);
        }
        for protocol in served {
            let response = call(&url, protocol.as_deref()).await;
            assert_eq!(response.status(), 200, "{protocol:?}");
            assert_eq!(header(&response, PROTOCOL_HEADER), PROTOCOL.to_string());
            assert_eq!(header(&response, OLDEST_HEADER), OLDEST_CLIENT.to_string());
            assert_eq!(header(&response, VERSION_HEADER), VERSION);
            let echoed = response.text().await.unwrap();
            assert_eq!(echoed, protocol.unwrap_or_else(|| "0".into()));
        }
        // A client newer than the service, and one two protocols behind it.
        let mut refused = vec![(PROTOCOL + 1, "upgrade the service first")];
        if let Some(behind) = OLDEST_CLIENT.checked_sub(1) {
            refused.push((behind, "upgrade Mash on this machine"));
        }
        for (protocol, guidance) in refused {
            let response = call(&url, Some(&protocol.to_string())).await;
            assert_eq!(response.status(), 400);
            assert_eq!(header(&response, PROTOCOL_HEADER), PROTOCOL.to_string());
            let error: mash_model::AppError = response.json().await.unwrap();
            assert_eq!(error.error.kind, mash_model::ErrorKind::SchemaIncompatible);
            assert!(
                error.error.message.contains(guidance),
                "{}",
                error.error.message
            );
            // A client at protocol 0 is named as from before protocol versions.
            let named = if protocol == 0 {
                "before protocol versions"
            } else {
                "Mash 0.0.1"
            };
            assert!(
                error.error.message.contains(named),
                "{}",
                error.error.message
            );
        }
        let response = call(&url, Some("one")).await;
        assert_eq!(response.status(), 400);
        assert_eq!(header(&response, PROTOCOL_HEADER), PROTOCOL.to_string());
    }

    #[tokio::test]
    async fn the_readiness_probe_is_served_to_any_client_and_nothing_else_is() {
        let url = serve().await;
        let probe = format!("{url}{}", super::PROBE);
        // Health checks and supervisors name no protocol, or an odd one.
        for protocol in [
            None,
            Some("0"),
            Some("one"),
            Some(&*(PROTOCOL + 1).to_string()),
        ] {
            let response = send(reqwest::Client::new().get(&probe), protocol).await;
            assert_eq!(response.status(), 200, "{protocol:?}");
            assert_eq!(header(&response, PROTOCOL_HEADER), PROTOCOL.to_string());
            assert_eq!(header(&response, OLDEST_HEADER), OLDEST_CLIENT.to_string());
        }
        // Only the probe's GET: other methods and routes stay in the window.
        if OLDEST_CLIENT > 0 {
            let response = send(reqwest::Client::new().post(&probe), None).await;
            assert_eq!(response.status(), 400);
            let response = call(&url, None).await;
            assert_eq!(response.status(), 400);
        }
    }
}
