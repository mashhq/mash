//! Per-request vector search parameters, including when a dense search asks
//! Qdrant for ACORN.
//!
//! Filterable HNSW builds extra graph edges per payload value, never for a set
//! of chat IDs, so a dense search narrowed to a few chats can lose neighbours
//! the graph never links: measured on a copy of a real 128k-message index
//! (mash-urwd), five chats kept 82% of exact search's top ten and fifty chats
//! 97%, while ACORN kept 99.5% at 8 and 35 ms median. Machine, project, time
//! and role filters already kept 97-100% without it, and ACORN made them five
//! to ten times slower for at most 0.6 points, so it stays off for them.
use crate::search_filter::Filter;
use serde::Serialize;

/// Qdrant applies ACORN only to segments where it estimates the filter keeps
/// less than this share of points; 0.4 is its default and what was measured.
const ACORN_MAX_SELECTIVITY: f64 = 0.4;

#[derive(Serialize)]
pub(in crate::views::qdrant) struct Params {
    pub exact: bool,
    pub hnsw_ef: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acorn: Option<Acorn>,
}

#[derive(Debug, PartialEq, Serialize)]
pub(in crate::views::qdrant) struct Acorn {
    enable: bool,
    max_selectivity: f64,
}

impl Params {
    /// Exact scoring of every point the filter keeps; no graph, so no ACORN.
    pub(in crate::views::qdrant) const fn exact() -> Self {
        Self {
            exact: true,
            hnsw_ef: 200,
            acorn: None,
        }
    }

    /// An HNSW search, with ACORN when `filter` narrows it to chosen chats.
    pub(in crate::views::qdrant) fn hnsw(ef: usize, filter: Option<&Filter>) -> Self {
        Self {
            exact: false,
            hnsw_ef: ef,
            acorn: filter.is_some_and(narrows_to_chats).then_some(Acorn {
                enable: true,
                max_selectivity: ACORN_MAX_SELECTIVITY,
            }),
        }
    }
}

/// Whether some branch of the filter keeps only named chats. A negated chat
/// list excludes chats instead and leaves the search broad.
fn narrows_to_chats(filter: &Filter) -> bool {
    match filter {
        Filter::Chat(_) => true,
        Filter::All(children) | Filter::Any(children) => children.iter().any(narrows_to_chats),
        Filter::Not(_)
        | Filter::Node(_)
        | Filter::Provider(_)
        | Filter::Exporter(_)
        | Filter::Role(_)
        | Filter::Project(_)
        | Filter::InProject(_)
        | Filter::Repository(_)
        | Filter::After(_)
        | Filter::Before(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Filter, Params};

    fn body(params: &Params) -> serde_json::Value {
        serde_json::to_value(params).unwrap()
    }

    #[test]
    fn chat_filters_ask_for_acorn_and_other_shapes_do_not() {
        let chats = Filter::All(vec![
            Filter::Node(vec!["desktop".into()]),
            Filter::Chat(vec!["a".into(), "b".into()]),
        ]);
        assert_eq!(
            body(&Params::hnsw(200, Some(&chats))),
            serde_json::json!({
                "exact": false,
                "hnsw_ef": 200,
                "acorn": {"enable": true, "max_selectivity": 0.4},
            })
        );
        let nested = Filter::Any(vec![
            Filter::Project(vec!["p".into()]),
            Filter::All(vec![Filter::Chat(vec!["a".into()])]),
        ]);
        assert!(Params::hnsw(64, Some(&nested)).acorn.is_some());

        for broad in [
            Filter::All(vec![
                Filter::Node(vec!["desktop".into()]),
                Filter::Project(vec!["p".into()]),
                Filter::After(1),
            ]),
            Filter::Not(Box::new(Filter::Chat(vec!["a".into()]))),
            Filter::Role(vec![]),
        ] {
            assert_eq!(
                body(&Params::hnsw(200, Some(&broad))),
                serde_json::json!({"exact": false, "hnsw_ef": 200})
            );
        }
        assert_eq!(
            body(&Params::hnsw(200, None)),
            serde_json::json!({"exact": false, "hnsw_ef": 200})
        );
        assert_eq!(
            body(&Params::exact()),
            serde_json::json!({"exact": true, "hnsw_ef": 200})
        );
    }
}
