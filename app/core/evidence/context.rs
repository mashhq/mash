//! Scope, masking and evidence handles for direct read-only lookups.
use super::{Figure, Item, lookups};
use crate::analytics::{ChatRef, QueryScope, ResultSet, Scalar};
use crate::{AppError, config::ResolvedConfig};
use std::collections::BTreeMap;

const ITEM_TEXT: usize = 600;
const ITEM_QUOTE: usize = 300;

pub(crate) struct Context<'a> {
    pub configuration: &'a ResolvedConfig,
    pub nodes: Option<Vec<String>>,
    pub scope: QueryScope,
    pub time_zone: String,
    items: u32,
    figures: u32,
    pub(crate) output: crate::redaction::Policy,
}

impl<'a> Context<'a> {
    pub(crate) fn new(
        configuration: &'a ResolvedConfig,
        nodes: Option<Vec<String>>,
        scope: QueryScope,
        time_zone: String,
    ) -> Self {
        Self {
            configuration,
            nodes,
            scope,
            time_zone,
            items: 0,
            figures: 0,
            output: configuration.redaction.output(),
        }
    }

    /// The item with its handle, its text masked and cut short.
    pub(crate) fn item(&mut self, mut item: Item) -> Item {
        self.items += 1;
        item.handle = format!("e{}", self.items);
        item.text = clip(&self.output.text(&item.text), ITEM_TEXT);
        item.quote = item
            .quote
            .map(|quote| clip(&self.output.text(&quote), ITEM_QUOTE));
        item.value = item.value.map(|value| self.output.text(&value));
        item
    }

    pub(crate) fn figure(&mut self, label: &str, value: f64, unit: &str) -> Figure {
        self.figures += 1;
        Figure {
            handle: format!("f{}", self.figures),
            label: clip(&self.output.text(label), 300),
            value,
            unit: unit.to_owned(),
        }
    }

    /// Intersect requested chats with the existing scope without widening it.
    pub(crate) fn narrowed(&self, chats: Option<Vec<ChatRef>>) -> QueryScope {
        let mut scope = self.scope.clone();
        if let Some(chats) = chats {
            scope.chats = Some(match &self.scope.chats {
                Some(within) => chats
                    .into_iter()
                    .filter(|chat| within.contains(chat))
                    .collect(),
                None => chats,
            });
        }
        scope
    }

    pub(crate) async fn query(
        &self,
        sql: String,
        parameters: BTreeMap<String, Scalar>,
        selection: Option<QueryScope>,
        max_rows: u32,
    ) -> Result<ResultSet, AppError> {
        let query = lookups::query_of(self.nodes.clone(), sql, parameters, selection, max_rows);
        crate::shared::client::analytics::query(
            crate::core::required_shared(self.configuration)?,
            &query,
        )
        .await
    }
}

pub(crate) fn clip(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(most.saturating_sub(1)).collect();
    clipped.push('…');
    clipped
}
