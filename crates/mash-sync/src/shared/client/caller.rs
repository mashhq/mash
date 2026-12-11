//! Who this process reads history for, as every request tells the service
//! for its usage log (see `mash_model::caller`). Each program says so once,
//! when it knows: the command line as it starts, the MCP server when its
//! client has introduced itself, the dashboard as it starts. Nothing is sent
//! until one does.
use mash_model::caller::Caller;
use std::sync::{LazyLock, RwLock};

static CALLER: LazyLock<RwLock<Caller>> = LazyLock::new(RwLock::default);

/// Name this process's caller for every later request.
pub fn set(caller: Caller) {
    if let Ok(mut current) = CALLER.write() {
        *current = caller;
    }
}

/// Add the caller's headers to a request's.
pub(super) fn insert(headers: &mut reqwest::header::HeaderMap) {
    let Ok(caller) = CALLER.read() else {
        return;
    };
    for (name, value) in caller.headers() {
        if let Ok(value) = reqwest::header::HeaderValue::from_str(&value) {
            headers.insert(name, value);
        }
    }
}
