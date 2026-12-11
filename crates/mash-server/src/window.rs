//! The protocol window at the service's door: every answer names the
//! service's protocol, the oldest client protocol it serves and its release,
//! and a request from a client outside that window is refused before any
//! route reads it, with guidance naming both sides.
//!
//! A request without a protocol header is protocol 0, a Mash from before
//! protocol versions. Handlers that must answer an older client differently
//! read the client's [`Client`] from the request's extensions.
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use mash_model::service_protocol::{
    OLDEST_CLIENT, OLDEST_HEADER, PROTOCOL, PROTOCOL_HEADER, VERSION_HEADER, parse, release,
    service_refusal,
};

/// This service's release, as its answers name it.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The protocol and release a request's client named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    pub protocol: u32,
    pub version: Option<String>,
}

pub(crate) async fn negotiate(mut request: Request, next: Next) -> Response {
    let headers = request.headers();
    let protocol = headers
        .get(PROTOCOL_HEADER)
        .map(|value| parse(value.as_bytes()));
    let version = headers
        .get(VERSION_HEADER)
        .and_then(|value| release(value.as_bytes()));
    let refusal = match protocol.unwrap_or(Some(0)) {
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

#[cfg(test)]
mod tests {
    use super::{Client, VERSION, negotiate};
    use axum::Extension;
    use mash_model::service_protocol::{
        OLDEST_CLIENT, OLDEST_HEADER, PROTOCOL, PROTOCOL_HEADER, VERSION_HEADER,
    };

    async fn serve() -> String {
        let router = axum::Router::new()
            .route(
                "/v1/echo",
                axum::routing::get(|Extension(client): Extension<Client>| async move {
                    client.protocol.to_string()
                }),
            )
            .layer(axum::middleware::from_fn(negotiate));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1/echo", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }

    async fn call(url: &str, protocol: Option<&str>) -> reqwest::Response {
        let mut request = reqwest::Client::new()
            .get(url)
            .header(VERSION_HEADER, "0.0.1");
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
}
