//! Each agent's current interpretation version, as queries compare a stored
//! source's version with its agent's (`mash_ingest::certificate`).
use crate::provider::Provider;
use mash_ingest::certificate::interpretation_version;

/// Every agent and its current version, side by side, bound as a `text[]`
/// and a `bigint[]` and read with `unnest(agents, versions)`. A source or
/// scan is current when its agent and version are a pair of them.
pub(crate) fn current() -> (Vec<&'static str>, Vec<i64>) {
    Provider::ALL
        .iter()
        .map(|&provider| {
            (
                provider.as_str(),
                i64::from(interpretation_version(provider)),
            )
        })
        .unzip()
}
