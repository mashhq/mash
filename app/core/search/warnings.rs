//! Coverage of retained source history is separate from search-view readiness.
use crate::ingest::certificate::Completeness;
use crate::{config::ResolvedConfig, search_filter::Filter, shared};

pub(super) async fn read(configuration: &ResolvedConfig, filter: &Filter) -> Vec<String> {
    if !configuration.views.query.freshness_warnings {
        return Vec::new();
    }
    let Some(server) = configuration.shared.as_ref() else {
        return Vec::new();
    };
    let result =
        tokio::time::timeout(std::time::Duration::from_secs(1), shared::freshness(server)).await;
    match result {
        Ok(Ok(freshness)) => messages(&freshness, filter),
        _ => vec![
            "History coverage could not be checked. These results may omit unindexed history."
                .into(),
        ],
    }
}

fn messages(freshness: &shared::Freshness, filter: &Filter) -> Vec<String> {
    freshness
        .nodes
        .iter()
        .filter(|node| filter.admits_node(&node.node_id))
        .filter_map(warning)
        .collect()
}

fn warning(node: &shared::NodeFreshness) -> Option<String> {
    let repair = format!(
        "Run `mash index` on {} to check its histories.",
        node.node_id
    );
    match node.source_coverage.as_ref() {
        Some(certificate) if certificate.rejected_sources > 0 => Some(format!(
            "{} has {} rejected sources. Results cover its retained history. {repair}",
            node.node_id, certificate.rejected_sources,
        )),
        Some(certificate) if certificate.completeness == Completeness::Complete => None,
        Some(certificate) if certificate.completeness == Completeness::Pending => Some(format!(
            "History indexing is pending on {}. Results cover its retained history. {repair}",
            node.node_id,
        )),
        _ => Some(format!(
            "History coverage is incomplete or unverified on {}. {repair}",
            node.node_id,
        )),
    }
}

#[cfg(test)]
mod tests;
