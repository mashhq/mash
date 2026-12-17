//! Execute a direct read-only lookup and record its timing without its content.
use super::{Dash, Function, Reader, lookups};

pub(super) async fn run(state: &Dash, reader: &mut Reader, call: &Function) -> String {
    let started = std::time::Instant::now();
    let name = lookups::NAMES
        .iter()
        .copied()
        .find(|name| *name == call.name)
        .unwrap_or("unknown");
    let result = lookups::run(state, reader, call).await;
    tracing::info!(
        name,
        result_chars = result.chars().count(),
        elapsed_ms = crate::progress::milliseconds(started),
        "assistant_lookup"
    );
    result
}
