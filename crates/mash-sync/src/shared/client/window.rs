//! This machine's side of the protocol window: every request names this
//! build's protocol and release, and every answer's service is checked
//! against them (see `mash_model::service_protocol`).
//!
//! An answer without a protocol header comes from a service from before
//! protocol versions, or from something in front of the service. It is not
//! refused: nothing in it says which side to upgrade.
use crate::AppError;
use mash_model::service_protocol::{
    OLDEST_HEADER, PROTOCOL, PROTOCOL_HEADER, Service, VERSION_HEADER, parse, release,
};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// This build's release, such as `0.5.0`, as requests name it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The service at each origin as its latest answer to this process said.
static OBSERVED: LazyLock<Mutex<HashMap<String, Service>>> = LazyLock::new(Mutex::default);

/// Names this build's protocol and release on a request.
pub fn stamp(request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    request
        .header(PROTOCOL_HEADER, PROTOCOL)
        .header(VERSION_HEADER, VERSION)
}

/// The same, for a request or client whose headers are assembled first.
pub fn insert(headers: &mut reqwest::header::HeaderMap) {
    headers.insert(PROTOCOL_HEADER, PROTOCOL.into());
    headers.insert(
        VERSION_HEADER,
        reqwest::header::HeaderValue::from_static(VERSION),
    );
}

/// Refuses an answer from a service that does not serve this build, with
/// guidance naming both releases and which one to upgrade.
pub(crate) fn check(response: &reqwest::Response) -> Result<(), AppError> {
    let url = response.url();
    let service = described(response.headers());
    let refusal = service
        .as_ref()
        .and_then(|service| service.refusal(&host(url), VERSION));
    if let Ok(mut observed) = OBSERVED.lock() {
        let origin = url.origin().ascii_serialization();
        match service {
            Some(service) => observed.insert(origin, service),
            None => observed.remove(&origin),
        };
    }
    refusal.map_or(Ok(()), |message| Err(AppError::schema(message)))
}

/// The service at `api_url` as the latest answer this process had from it
/// described it; `None` before any answer, or when its answers do not say.
pub fn observed(api_url: &str) -> Option<Service> {
    let origin = reqwest::Url::parse(api_url)
        .ok()?
        .origin()
        .ascii_serialization();
    OBSERVED.lock().ok()?.get(&origin).cloned()
}

/// The service at `api_url` as `answer`, a request just made to it, found
/// it: `None` when that request reached no service, so that an earlier
/// answer is not repeated as this one.
pub fn answered<T>(api_url: &str, answer: &Result<T, AppError>) -> Option<Service> {
    let arrived = answer.as_ref().map_or_else(
        |error| error.error.kind == crate::ErrorKind::SchemaIncompatible,
        |_| true,
    );
    arrived.then(|| observed(api_url)).flatten()
}

fn described(headers: &reqwest::header::HeaderMap) -> Option<Service> {
    let read = |name: &str| {
        headers
            .get(name)
            .map(reqwest::header::HeaderValue::as_bytes)
    };
    let protocol = parse(read(PROTOCOL_HEADER)?)?;
    // A service that names its protocol but not the oldest it serves is
    // taken to serve only its own.
    let oldest = read(OLDEST_HEADER).and_then(parse).unwrap_or(protocol);
    Some(Service::observed(
        read(VERSION_HEADER).and_then(release),
        protocol,
        oldest,
    ))
}

fn host(url: &reqwest::Url) -> String {
    match (url.host_str(), url.port_or_known_default()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_owned(),
        _ => "its configured address".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{check, observed};
    use mash_model::service_protocol::{
        Compatibility, OLDEST_HEADER, PROTOCOL, PROTOCOL_HEADER, VERSION_HEADER, WINDOW,
    };

    /// A service that answers every request with the given headers.
    async fn service(headers: Vec<(&'static str, String)>) -> String {
        let router = axum::Router::new().fallback(move || {
            let headers = headers.clone();
            async move {
                let mut response = axum::response::Response::new(axum::body::Body::from("{}"));
                for (name, value) in headers {
                    response.headers_mut().insert(name, value.parse().unwrap());
                }
                response
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }

    fn at(protocol: u32, oldest: u32, version: &str) -> Vec<(&'static str, String)> {
        vec![
            (PROTOCOL_HEADER, protocol.to_string()),
            (OLDEST_HEADER, oldest.to_string()),
            (VERSION_HEADER, version.to_owned()),
        ]
    }

    async fn answer(url: &str) -> reqwest::Response {
        super::stamp(reqwest::Client::new().get(format!("{url}/v1/freshness")))
            .send()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn this_machine_works_with_its_own_protocol_and_one_service_protocol_ahead() {
        for (protocol, version) in [(PROTOCOL, "0.5.0"), (PROTOCOL + 1, "9.0.0")] {
            let url = service(at(protocol, protocol - WINDOW, version)).await;
            assert!(check(&answer(&url).await).is_ok(), "protocol {protocol}");
            let seen = observed(&url).unwrap();
            assert_eq!(seen.protocol, protocol);
            assert_eq!(seen.version.as_deref(), Some(version));
            assert_eq!(seen.compatibility, Compatibility::Compatible);
        }
    }

    #[tokio::test]
    async fn an_older_service_is_refused_and_named_as_the_one_to_upgrade() {
        let url = service(at(PROTOCOL - 1, 0, "0.4.9")).await;
        let error = check(&answer(&url).await).unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
        let message = &error.error.message;
        let host = url.trim_start_matches("http://");
        assert!(
            message.contains(&format!("the service at {host} runs")),
            "{message}"
        );
        assert!(
            message.contains(&format!("Upgrade the service at {host} first")),
            "{message}"
        );
        assert_eq!(
            observed(&url).unwrap().compatibility,
            Compatibility::UpgradeService
        );
    }

    #[tokio::test]
    async fn a_service_that_no_longer_serves_this_protocol_names_this_machine() {
        let url = service(at(PROTOCOL + 2, PROTOCOL + 1, "9.9.0")).await;
        let error = check(&answer(&url).await).unwrap_err();
        let message = &error.error.message;
        assert!(message.contains("Mash 9.9.0"), "{message}");
        assert!(
            message.contains("Upgrade Mash on this machine to 9.9.0 or later"),
            "{message}"
        );
    }

    #[tokio::test]
    async fn an_answer_that_names_no_protocol_is_not_refused() {
        let url = service(Vec::new()).await;
        assert!(check(&answer(&url).await).is_ok());
        assert!(observed(&url).is_none());
    }
}
