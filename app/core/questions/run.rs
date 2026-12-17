//! One question's run: where it reads, within what scope, the handles it
//! has handed out, and the model and purse its model work goes through.
use super::answer::{Figure, Item};
use super::lookups;
use super::purse::Purse;
use crate::AppError;
use crate::analytics::{ChatRef, FieldCoverage, QueryScope, ResultSet, Scalar};
use crate::config::ResolvedConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

mod admission;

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
    /// The same capability for the planning/relevance model, which may differ.
    pub planning_reasons: Option<bool>,
    pub progress: super::progress::Progress,
    items: Arc<AtomicU32>,
    figures: Arc<AtomicU32>,
    model_work: Arc<admission::Work>,
    /// There is at most one chat-reading step in a validated plan. Its
    /// approval and execution use the same bounded candidate snapshot.
    pub(super) reading_pool: Arc<tokio::sync::OnceCell<super::search::pool::Pool>>,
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
            planning_reasons: None,
            progress: super::progress::Progress::default(),
            items: Arc::default(),
            figures: Arc::default(),
            model_work: Arc::default(),
            reading_pool: Arc::default(),
            output: configuration.redaction.output(),
        }
    }

    /// An independent step's context, sharing the question's evidence handles
    /// and spending limits. No fork gets a new budget.
    pub(super) fn fork(&self) -> Self {
        Self {
            configuration: self.configuration,
            nodes: self.nodes.clone(),
            scope: self.scope.clone(),
            time_zone: self.time_zone.clone(),
            model: self.model,
            purse: self.purse.clone(),
            planning: self.planning,
            calibration: self.calibration,
            reasons: self.reasons,
            planning_reasons: self.planning_reasons,
            progress: self.progress.clone(),
            items: Arc::clone(&self.items),
            figures: Arc::clone(&self.figures),
            model_work: Arc::clone(&self.model_work),
            reading_pool: Arc::clone(&self.reading_pool),
            output: self.configuration.redaction.output(),
        }
    }

    pub(super) async fn model_slot(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        self.model_work.admit().await
    }

    pub(super) fn stop_model(&self) {
        self.model_work.stop();
    }

    pub(super) fn model_stopped(&self) -> bool {
        self.model_work.stopped()
    }

    /// The item with its handle, its text masked and cut short.
    pub(super) fn item(&mut self, mut item: Item) -> Item {
        let next = self.items.fetch_add(1, Ordering::Relaxed) + 1;
        item.handle = format!("e{next}");
        item.text = clip(&self.output.text(&item.text), ITEM_TEXT);
        item.quote = item
            .quote
            .map(|quote| clip(&self.output.text(&quote), ITEM_QUOTE));
        item.value = item.value.map(|value| self.output.text(&value));
        item
    }

    pub(super) fn figure(&mut self, label: &str, value: f64, unit: &str) -> Figure {
        let next = self.figures.fetch_add(1, Ordering::Relaxed) + 1;
        Figure {
            handle: format!("f{next}"),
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
