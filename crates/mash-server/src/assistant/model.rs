//! Rig speaks the configured provider wire through the same admission and
//! accounting as older gateway clients. This transport never opens a socket.
use super::{Service, forward};
use crate::{App, Identity};
use axum::http::StatusCode;
use rig_http::http_client::{
    BoxedStream, Bytes, Error, HttpClientExt, LazyBody, MultipartForm, Request, Response,
    StreamingResponse,
};
use std::future::Future;

#[derive(Clone)]
pub(crate) struct Transport {
    pub(crate) app: App,
    pub(crate) identity: Identity,
    pub(crate) service: Service,
    pub(crate) max_request: usize,
    pub(crate) session_id: Option<String>,
}

const MAX_REPLY: usize = 2 * 1024 * 1024;

fn refused(status: StatusCode) -> Error {
    Error::non_success_with_details(status, axum::http::HeaderMap::new(), String::new())
}

fn exceeds_request_limit() -> Error {
    Error::permanent(std::io::Error::other(
        "model request exceeded its size limit",
    ))
}

fn provider_error<T>(response: &Response<T>) -> Error {
    Error::non_success_with_details(response.status(), response.headers().clone(), String::new())
}

impl HttpClientExt for Transport {
    fn send(
        &self,
        request: Request<Bytes>,
    ) -> impl Future<Output = Result<Response<LazyBody>, Error>> + Send + 'static {
        let transport = self.clone();
        async move {
            let body = request.into_body();
            if body.len() > transport.max_request {
                return Err(exceeds_request_limit());
            }
            let response =
                super::buffered(transport.app, transport.identity, transport.service, &body)
                    .await
                    .map_err(|error| refused(error.0))?;
            if !response.status().is_success() {
                return Err(provider_error(&response));
            }
            let (parts, body) = response.into_parts();
            let body: LazyBody = Box::pin(async move { Ok(body) });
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
    ) -> impl Future<Output = Result<Response<LazyBody>, Error>> + Send + 'static {
        async {
            Err(Error::permanent(std::io::Error::other(
                "multipart model requests are not supported",
            )))
        }
    }

    async fn send_streaming(&self, request: Request<Bytes>) -> Result<StreamingResponse, Error> {
        use futures_util::StreamExt as _;
        let body = request.into_body();
        if body.len() > self.max_request {
            return Err(exceeds_request_limit());
        }
        let permit = forward::admit(&self.app.assistant).map_err(|error| refused(error.0))?;
        let response = forward::send_checked(
            self.app.clone(),
            self.identity.clone(),
            self.service.clone(),
            permit,
            &body,
            true,
            self.session_id.as_deref(),
        )
        .await
        .map_err(|error| refused(error.0))?;
        if !response.status().is_success() {
            return Err(provider_error(&response));
        }
        let (parts, body) = response.into_parts();
        let chunks: BoxedStream =
            Box::pin(body.into_data_stream().scan(Some(0usize), |used, chunk| {
                let result = match (*used, chunk) {
                    (Some(size), Ok(chunk)) if chunk.len() <= MAX_REPLY.saturating_sub(size) => {
                        *used = Some(size + chunk.len());
                        Some(Ok(chunk))
                    }
                    (Some(_), Ok(_)) => {
                        *used = None;
                        Some(Err(Error::permanent(std::io::Error::other(
                            "model response exceeded its size limit",
                        ))))
                    }
                    (Some(_), Err(error)) => {
                        *used = None;
                        Some(Err(Error::transient(error)))
                    }
                    (None, _) => None,
                };
                std::future::ready(result)
            }));
        Ok(Response::from_parts(parts, chunks))
    }
}
