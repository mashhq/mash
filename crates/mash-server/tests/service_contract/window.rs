//! The protocol window through the production process: the service names
//! its protocol on every answer, serves the window and refuses the rest
//! before reading the request.
use super::fixture::{FIRST, Service};
use mash_model::service_protocol::{
    OLDEST_CLIENT, OLDEST_HEADER, PROTOCOL, PROTOCOL_HEADER, VERSION_HEADER,
};
use reqwest::StatusCode;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant and the current server binary"]
async fn the_service_serves_its_protocol_window_and_names_it_on_every_answer() {
    let service = Service::start();
    let status = |protocol: Option<u32>| {
        let mut request = reqwest::Client::new()
            .get(format!("{}/v1/status", service.url()))
            .bearer_auth(FIRST);
        if let Some(protocol) = protocol {
            request = request
                .header(PROTOCOL_HEADER, protocol)
                .header(VERSION_HEADER, "0.0.1");
        }
        request.send()
    };
    let named = |response: &reqwest::Response| {
        let header = |name| response.headers()[name].to_str().unwrap().to_owned();
        assert_eq!(header(PROTOCOL_HEADER), PROTOCOL.to_string());
        assert_eq!(header(OLDEST_HEADER), OLDEST_CLIENT.to_string());
        assert_eq!(header(VERSION_HEADER), env!("CARGO_PKG_VERSION"));
    };
    // A client from before protocol versions is protocol 0.
    let mut served = vec![Some(PROTOCOL), Some(OLDEST_CLIENT)];
    if OLDEST_CLIENT == 0 {
        served.push(None);
    }
    for protocol in served {
        let response = status(protocol).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{protocol:?}");
        named(&response);
    }
    let newer = status(Some(PROTOCOL + 1)).await.unwrap();
    assert_eq!(newer.status(), StatusCode::BAD_REQUEST);
    named(&newer);
    let error: mash_model::AppError = newer.json().await.unwrap();
    assert_eq!(error.error.kind, mash_model::ErrorKind::SchemaIncompatible);
    assert!(error.error.message.contains("upgrade the service first"));
    // The readiness probe answers health checks that name no protocol.
    let probe = reqwest::Client::new()
        .get(format!("{}/v1/freshness", service.url()))
        .bearer_auth(FIRST)
        .send()
        .await
        .unwrap();
    assert_eq!(probe.status(), StatusCode::OK);
    named(&probe);
    // A refused credential's answer names the protocol too.
    let refused = service
        .request(
            reqwest::Method::GET,
            "freshness",
            "not-a-token-of-this-service",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    named(&refused);
    service.cleanup().await;
}
