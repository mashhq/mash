//! Running a checked plan step by step, cheapest first. A step that fails
//! says why and the rest still run: an answer from what was found, with
//! the gap named, is better than none.
use super::answer::{Estimate, Figure, Item, StepResult, StepState};
use super::lookups::{self, Found};
use super::patterns::{self, Kind};
use super::plan::{Method, Plan, Step};
use super::reading;
use crate::AppError;
use crate::analytics::{ChatRef, FieldCoverage, QueryScope, ResultSet, Scalar};
use crate::config::ResolvedConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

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
    items: u32,
    figures: u32,
    output: crate::redaction::Policy,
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

/// What the steps came to, before any model reads it.
pub(super) struct Ran {
    pub steps: Vec<StepResult>,
    pub coverage: Vec<FieldCoverage>,
    pub revision: Option<String>,
    pub unrecorded: Vec<String>,
    /// Reading chats waits for approval of this.
    pub pending: Option<Estimate>,
}

/// How reading chats is decided: the approval token sent back, and the
/// prices to estimate with.
pub(super) struct Approval<'b> {
    pub question: &'b str,
    pub approved: Option<&'b str>,
    pub pricing: Option<crate::model::pricing::Pricing>,
}

pub(super) async fn steps(run: &mut Run<'_>, plan: &Plan, approval: &Approval<'_>) -> Ran {
    let mut ran = Ran {
        steps: Vec::new(),
        coverage: Vec::new(),
        revision: None,
        unrecorded: Vec::new(),
        pending: None,
    };
    for step in &plan.steps {
        let started = Instant::now();
        let mut result = begun(step);
        if let Err(error) = one(run, plan, step, &mut ran, &mut result, approval).await {
            result.state = StepState::Failed;
            result.reason = Some(error.error.message);
        }
        result.chats = distinct_chats(&result.items);
        result.elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        ran.steps.push(result);
    }
    ran
}

fn begun(step: &Step) -> StepResult {
    StepResult {
        id: step.id.clone(),
        method: step.method.name().into(),
        rung: step.method.rung(),
        state: StepState::Done,
        reason: None,
        proxy: step.proxy.clone(),
        items: Vec::new(),
        figures: Vec::new(),
        groups: Vec::new(),
        patterns: Vec::new(),
        truncated: false,
        chats: 0,
        elapsed_ms: 0,
        input_tokens: 0,
        output_tokens: 0,
    }
}

async fn one(
    run: &mut Run<'_>,
    plan: &Plan,
    step: &Step,
    ran: &mut Ran,
    result: &mut StepResult,
    approval: &Approval<'_>,
) -> Result<(), AppError> {
    let earlier = |id: &str| ran.steps.iter().find(|done| done.id == id);
    let chats_of = |id: &Option<String>| -> Option<Vec<ChatRef>> {
        id.as_deref()
            .and_then(earlier)
            .map(|done| chats(&done.items))
    };
    let found: Option<Found> = match &step.method {
        Method::Memory { words } => Some(lookups::memory(run, words).await?),
        Method::Facts {
            facet,
            value,
            words,
            chats_from,
        } => {
            let chats = chats_of(chats_from);
            Some(lookups::facts(run, *facet, value.as_deref(), words, chats).await?)
        }
        Method::Notes {
            note,
            words,
            chats_from,
        } => {
            let chats = chats_of(chats_from);
            Some(lookups::notes(run, *note, words, chats).await?)
        }
        Method::Summaries { words, chats_from } => {
            let chats = chats_of(chats_from);
            Some(lookups::summaries(run, words, chats).await?)
        }
        Method::Topics { words } => Some(lookups::topics(run, words).await?),
        Method::Measure(measure) => Some(super::measured::run(run, measure).await?),
        Method::Group { of } | Method::Sequence { of, .. } => {
            let items = earlier(of).map_or_else(Vec::new, |done| done.items.clone());
            grouped(run, &step.method, items, result).await?;
            None
        }
        Method::Read { .. } => {
            // Done by whoever writes the answer: the model, or the agent.
            None
        }
        Method::ReadChats { chats_from, chats } => {
            let chosen = chats_of(chats_from);
            ran.pending = chat_lines(run, plan, chosen, *chats, result, approval).await?;
            None
        }
        Method::Unrecorded { what } => {
            ran.unrecorded.push(what.clone());
            None
        }
    };
    if let Some(found) = found {
        result.items = found.items;
        result.figures.extend(found.figures);
        result.truncated |= found.truncated;
        merge(&mut ran.coverage, found.coverage);
        if ran.revision.is_none() {
            ran.revision = found.revision;
        }
    }
    Ok(())
}

/// Rung 2 over an earlier step's items; the items it names are kept so an
/// answer can cite them.
async fn grouped(
    run: &mut Run<'_>,
    method: &Method,
    items: Vec<Item>,
    result: &mut StepResult,
) -> Result<(), AppError> {
    let (kind, anchor) = match method {
        Method::Sequence { anchor, .. } => (Kind::Sequence, anchor.as_slice()),
        _ => (Kind::Group, [].as_slice()),
    };
    let found = patterns::run(run, kind, &items, anchor).await?;
    result.groups = found.groups;
    result.patterns = found.patterns;
    result.figures = found.figures;
    result.truncated = found.truncated;
    let cited: BTreeSet<&String> = result
        .groups
        .iter()
        .flat_map(|group| group.items.iter().take(5))
        .chain(result.patterns.iter().flat_map(|p| &p.example))
        .collect();
    result.items = items
        .into_iter()
        .filter(|item| cited.contains(&item.handle))
        .collect();
    Ok(())
}

/// Rung 4: the chats' lines when the person approved exactly them, else
/// the estimate to approve.
async fn chat_lines(
    run: &mut Run<'_>,
    plan: &Plan,
    chosen: Option<Vec<ChatRef>>,
    count: u32,
    result: &mut StepResult,
    approval: &Approval<'_>,
) -> Result<Option<Estimate>, AppError> {
    let chosen = match chosen {
        Some(found) => found.into_iter().take(count as usize).collect(),
        None => lookups::latest_chats(run, count).await?,
    };
    let lines = reading::excerpts(run, &chosen).await?;
    let estimate = reading::estimate(
        approval.question,
        plan,
        &run.scope,
        &lines,
        approval.pricing,
    );
    if approval.approved == Some(estimate.token.as_str()) {
        result.items = lines;
        return Ok(None);
    }
    result.state = StepState::Waiting;
    result.reason = Some(
        "Reading these chats with a model waits for the person to approve the estimate.".into(),
    );
    Ok(Some(estimate))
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

fn distinct_chats(items: &[Item]) -> u64 {
    items
        .iter()
        .filter_map(|item| Some((item.source_id.as_str(), item.chat_id.as_deref()?)))
        .collect::<BTreeSet<_>>()
        .len() as u64
}

/// Coverage of each field, the widest count seen kept.
fn merge(into: &mut Vec<FieldCoverage>, found: Vec<FieldCoverage>) {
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
