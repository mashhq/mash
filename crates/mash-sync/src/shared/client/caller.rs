//! Who this process reads history for, as every request tells the service
//! for its usage log (see `mash_model::caller`). Each program says so once,
//! when it knows: the command line as it starts, the MCP server when its
//! client has introduced itself, the dashboard as it starts. A local usage
//! call's ID is carried separately, scoped to the work serving that call.
use mash_model::caller::Caller;
use std::sync::{LazyLock, RwLock};

static CALLER: LazyLock<RwLock<Caller>> = LazyLock::new(RwLock::default);

tokio::task_local! { static CALL: Option<String>; }

/// Carry a local usage call through asynchronous service requests.
pub async fn scope<F: std::future::Future>(id: Option<String>, work: F) -> F::Output {
    CALL.scope(id, work).await
}

/// Carry a local usage call through blocking work and the runtime it drives.
pub fn sync_scope<T>(id: Option<String>, work: impl FnOnce() -> T) -> T {
    CALL.sync_scope(id, work)
}

/// Name this process's caller for every later request.
pub fn set(caller: Caller) {
    if let Ok(mut current) = CALLER.write() {
        *current = caller;
    }
}

/// Add the caller's headers to a request's.
pub(super) fn insert(headers: &mut reqwest::header::HeaderMap) {
    let Ok(mut caller) = CALLER.read().map(|caller| caller.clone()) else {
        return;
    };
    // Per-call identity never comes from the process-wide caller: MCP and
    // dashboard reads can overlap, and the HTTP client is shared by all of them.
    caller.call_id = CALL.try_with(Clone::clone).ok().flatten();
    for (name, value) in caller.headers() {
        if let Ok(value) = reqwest::header::HeaderValue::from_str(&value) {
            headers.insert(name, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call_header() -> Option<String> {
        let mut headers = reqwest::header::HeaderMap::new();
        insert(&mut headers);
        headers
            .get(mash_model::caller::CALL_HEADER)
            .map(|value| value.to_str().unwrap().to_owned())
    }

    #[tokio::test]
    async fn concurrent_call_headers_are_scoped_and_do_not_leak() {
        let barrier = tokio::sync::Barrier::new(2);
        let read = |id: &str| {
            scope(Some(id.into()), async {
                barrier.wait().await;
                call_header()
            })
        };
        let (first, second) = tokio::join!(read("first"), read("second"));
        assert_eq!(first.as_deref(), Some("first"));
        assert_eq!(second.as_deref(), Some("second"));
        assert_eq!(call_header(), None);
        sync_scope(Some("blocking".into()), || {
            assert_eq!(call_header().as_deref(), Some("blocking"));
            sync_scope(None, || assert_eq!(call_header(), None));
            assert_eq!(call_header().as_deref(), Some("blocking"));
        });
        assert_eq!(call_header(), None);
    }
}
