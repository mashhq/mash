//! One question's run: where it reads, within what scope, the handles it
//! has handed out, and the model and purse its model work goes through.
use super::answer::{Figure, Item};
use super::lookups;
use super::purse::Purse;
use crate::AppError;
use crate::analytics::{ChatRef, FieldCoverage, QueryScope, ResultSet, Scalar};
use crate::config::ResolvedConfig;
use std::collections::{BTreeMap, BTreeSet};

/// Characters of an item's text, and of its quote.
const ITEM_TEXT: usize = 600;
const ITEM_QUOTE: usize = 300;
/// Chats one step may hand on to a later one.
const MAX_CHATS: usize = 200;

/// One question's lookups as they run: where, within what, and the handles
/// handed out so far.
pub(crate) struct Run<'a> {
    pub configuration: &'a ResolvedConfig,
    pub nodes: Option<Vec<String>>,
    pub scope: QueryScope,
    pub time_zone: String,
    /// The configured model, when Mash reads; none when the caller does.
    pub model: Option<&'a super::Model>,
    pub purse: Purse,
    /// What planning spent, as the service reported it.
    pub planning: crate::model::spend::Spent,
    /// What estimates count on for the reading model, and the margin.
    pub calibration: super::estimate::Calibration,
    /// Whether the service lists the reading model as taking a reasoning
    /// parameter; unknown when it does not say.
    pub reasons: Option<bool>,
    items: u32,
    figures: u32,
    pub(super) output: crate::redaction::Policy,
}

impl<'a> Run<'a> {
    pub(super) fn new(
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
            model: None,
            purse: Purse::default(),
            planning: crate::model::spend::Spent::default(),
            calibration: super::estimate::Calibration::default(),
            reasons: None,
            items: 0,
            figures: 0,
            output: configuration.redaction.output(),
        }
    }

    /// The item with its handle, its text masked and cut short.
    pub(super) fn item(&mut self, mut item: Item) -> Item {
        self.items += 1;
        item.handle = format!("e{}", self.items);
        item.text = clip(&self.output.text(&item.text), ITEM_TEXT);
        item.quote = item
            .quote
            .map(|quote| clip(&self.output.text(&quote), ITEM_QUOTE));
        item.value = item.value.map(|value| self.output.text(&value));
        item
    }

    pub(super) fn figure(&mut self, label: &str, value: f64, unit: &str) -> Figure {
        self.figures += 1;
        Figure {
            handle: format!("f{}", self.figures),
            label: clip(&self.output.text(label), 300),
            value,
            unit: unit.to_owned(),
        }
    }

    /// The scope, narrowed to `chats` when an earlier step chose them.
    pub(super) fn narrowed(&self, chats: Option<Vec<ChatRef>>) -> QueryScope {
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

    pub(super) async fn query(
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

/// The distinct chats `items` come from, in order, at most [`MAX_CHATS`].
pub(super) fn chats(items: &[Item]) -> Vec<ChatRef> {
    let mut seen = BTreeSet::new();
    items
        .iter()
        .filter_map(|item| {
            let chat_id = item.chat_id.clone()?;
            seen.insert((item.source_id.clone(), chat_id.clone()))
                .then(|| ChatRef {
                    source_id: item.source_id.clone(),
                    chat_id,
                })
        })
        .take(MAX_CHATS)
        .collect()
}

pub(super) fn distinct_chats(items: &[Item]) -> u64 {
    items
        .iter()
        .filter_map(|item| Some((item.source_id.as_str(), item.chat_id.as_deref()?)))
        .collect::<BTreeSet<_>>()
        .len() as u64
}

/// Coverage of each field, the widest count seen kept.
pub(super) fn merge(into: &mut Vec<FieldCoverage>, found: Vec<FieldCoverage>) {
    for coverage in found {
        match into.iter_mut().find(|held| held.field == coverage.field) {
            Some(held) if coverage.chats > held.chats => *held = coverage,
            Some(_) => {}
            None => into.push(coverage),
        }
    }
}

pub(super) fn clip(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(most.saturating_sub(1)).collect();
    clipped.push('…');
    clipped
}
