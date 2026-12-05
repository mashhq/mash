use super::{Detail, Operation};
use rmcp::schemars;
use serde::Deserialize;

#[derive(Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Search {
    /// compact (default) returns bounded excerpts; extended includes full hits and scores.
    #[serde(default)]
    pub(super) detail: Detail,
    /// Words, a semantic question, or an exact-mention phrase/identifier; search never ingests.
    pub(super) query: String,
    /// exact-mention (by words) or related-discussion (by meaning); omitted uses the
    /// configured default, exact-mention unless changed.
    pub(super) intent: Option<crate::views::exact::Intent>,
    /// Results per page, from 1 to 200; omitted uses the configured default (20).
    #[schemars(range(min = 1, max = 200))]
    pub(super) limit: Option<usize>,
    /// The `next_offset` of the previous page of the same search.
    #[schemars(range(min = 0, max = 199))]
    pub(super) offset: Option<usize>,
    /// chats (default) or messages.
    pub(super) unit: Option<crate::search_results::SearchUnit>,
    /// Advanced related-discussion fusion overrides; omitted fields inherit TOML. Invalid for exact-mention.
    #[schemars(skip)]
    pub(super) fusion: Option<crate::views::config::FusionOverrides>,
    /// Advanced related-discussion ranking: fusion or contextual-rerank; omitted inherits TOML. Invalid for exact-mention.
    #[schemars(skip)]
    pub(super) ranking: Option<crate::views::config::Ranking>,
    /// Related-discussion vector retrieval for this request. Omitted uses the service default.
    #[schemars(skip)]
    #[serde(rename = "vector_search")]
    pub(super) vector_policy: Option<crate::views::vector::Search>,
    /// Include resolved retrieval policy, source outcomes and core timing.
    #[serde(default)]
    pub(super) diagnostics: bool,
    #[serde(flatten)]
    pub(super) filters: crate::search_filter::Selection,
}

impl Search {
    pub(super) fn operation(self) -> Operation {
        Operation::Search {
            query: self.query,
            intent: self.intent,
            limit: self.limit,
            offset: self.offset.unwrap_or_default(),
            unit: self.unit,
            fusion: self.fusion.unwrap_or_default(),
            ranking: self.ranking,
            vector_search: self.vector_policy,
            diagnostics: self.diagnostics,
            filters: Box::new(self.filters),
        }
    }
}
