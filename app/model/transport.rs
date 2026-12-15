//! Rig's provider wires on Mash's bounded, single-attempt HTTP client.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use rig_http::http_client::{
    BoxedStream, Bytes, Error, HttpClientExt, LazyBody, MultipartForm, Request, Response,
    StreamingResponse,
};

#[derive(Clone)]
pub(super) struct Transport {
    pub(super) client: reqwest::Client,
    pub(super) timeout: Duration,
    pub(super) max_request: usize,
    pub(super) max_response: usize,
    /// What the service said the exchange cost, read from its reply.
    pub(super) accounting: Arc<Mutex<Option<Accounting>>>,
}

/// What a service reports of an exchange beyond Rig's token counts: the
/// amount it charged (`usage.cost`, which `OpenRouter` returns in its
/// dollar-denominated credits on every reply) and the reasoning tokens
/// among the completion tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Accounting {
    pub charged_usd: Option<f64>,
    pub reasoning_tokens: Option<u64>,
}

#[derive(serde::Deserialize)]
struct Body {
    usage: Option<Usage>,
}

#[derive(serde::Deserialize)]
struct Usage {
    cost: Option<f64>,
    completion_tokens_details: Option<Details>,
}

#[derive(serde::Deserialize)]
struct Details {
    reasoning_tokens: Option<u64>,
}

/// The accounting in a reply's body, when it has any.
fn accounting(body: &[u8]) -> Option<Accounting> {
    let usage = serde_json::from_slice::<Body>(body).ok()?.usage?;
    Some(Accounting {
        charged_usd: usage.cost.filter(|cost| cost.is_finite() && *cost >= 0.0),
        reasoning_tokens: usage
            .completion_tokens_details
            .and_then(|details| details.reasoning_tokens),
    })
}

fn too_large() -> Error {
    Error::permanent(std::io::Error::other(
        "model response exceeded its size limit",
    ))
}

impl HttpClientExt for Transport {
    fn send(
        &self,
        request: Request<Bytes>,
    ) -> impl std::future::Future<Output = Result<Response<LazyBody>, Error>> + Send + 'static {
        let transport = self.clone();
        async move {
            let response = transport.send_streaming(request).await?;
            let (parts, mut stream) = response.into_parts();
            let kept = transport.accounting.clone();
            let body: LazyBody = Box::pin(async move {
                let mut bytes = Vec::new();
                while let Some(chunk) = stream.next().await {
                    bytes.extend_from_slice(&chunk?);
                }
                if let Ok(mut kept) = kept.lock() {
                    *kept = accounting(&bytes);
                }
                Ok(Bytes::from(bytes))
            });
            Ok(Response::from_parts(parts, body))
        }
    }

    #[expect(
        clippy::manual_async_fn,
        reason = "Rig requires a future independent of the client borrow"
    )]
    fn send_multipart(
        &self,
        _: Request<MultipartForm>,
    ) -> impl std::future::Future<Output = Result<Response<LazyBody>, Error>> + Send + 'static {
        async {
            Err(Error::permanent(std::io::Error::other(
                "multipart model requests are not supported",
            )))
        }
    }

    async fn send_streaming(&self, request: Request<Bytes>) -> Result<StreamingResponse, Error> {
        let (parts, body) = request.into_parts();
        if body.len() > self.max_request {
            return Err(Error::permanent(std::io::Error::other(
                "model request exceeded its size limit",
            )));
        }
        let mut response = self
            .client
            .request(parts.method, parts.uri.to_string())
            .headers(parts.headers)
            .timeout(self.timeout)
            .body(body)
            .send()
            .await
            .map_err(Error::transient)?;
        if !response.status().is_success() {
            return Err(Error::non_success_with_details(
                response.status(),
                response.headers().clone(),
                String::new(),
            ));
        }
        let mut builder = Response::builder()
            .status(response.status())
            .version(response.version());
        if let Some(headers) = builder.headers_mut() {
            *headers = std::mem::take(response.headers_mut());
        }
        let limit = self.max_response;
        let stream = response
            .bytes_stream()
            .scan(Some(0usize), move |size, chunk| {
                let result = match (*size, chunk) {
                    (Some(used), Ok(bytes)) if bytes.len() <= limit.saturating_sub(used) => {
                        *size = Some(used + bytes.len());
                        Some(Ok(bytes))
                    }
                    (Some(_), Ok(_)) => {
                        *size = None;
                        Some(Err(too_large()))
                    }
                    (Some(_), Err(error)) => {
                        *size = None;
                        Some(Err(Error::transient(error)))
                    }
                    (None, _) => None,
                };
                std::future::ready(result)
            });
        let stream: BoxedStream = Box::pin(stream);
        builder.body(stream).map_err(Error::Protocol)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_charged_cost_and_reasoning_are_read_where_the_service_reports_them() {
        let body = br#"{"usage":{"prompt_tokens":194,"completion_tokens":40,"cost":0.0012,"completion_tokens_details":{"reasoning_tokens":30}}}"#;
        assert_eq!(
            accounting(body),
            Some(Accounting {
                charged_usd: Some(0.0012),
                reasoning_tokens: Some(30)
            })
        );
        assert_eq!(
            accounting(br#"{"usage":{"prompt_tokens":1,"cost":-1}}"#),
            Some(Accounting::default())
        );
        assert_eq!(accounting(br#"{"choices":[]}"#), None);
        assert_eq!(accounting(b"not json"), None);
    }

    #[tokio::test]
    async fn oversized_replies_are_stopped_and_never_resent() {
        let calls = Arc::new(AtomicUsize::new(0));
        let recorded = calls.clone();
        let app = axum::Router::new().route(
            "/",
            axum::routing::post(move || {
                recorded.fetch_add(1, Ordering::SeqCst);
                async { "a response larger than the allowed body" }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let transport = Transport {
            client: reqwest::Client::builder()
                .retry(reqwest::retry::never())
                .build()
                .unwrap(),
            timeout: Duration::from_secs(5),
            max_request: 128,
            max_response: 8,
            accounting: Arc::default(),
        };
        let request = Request::post(format!("http://{address}/"))
            .body(Bytes::new())
            .unwrap();
        let response = transport.send(request).await.unwrap();
        assert!(response.into_body().await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        server.abort();
    }
}
