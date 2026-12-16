//! Running a checked plan without asking the model between steps: the
//! lookups and classical operators first (rungs 0 to 2), then the model
//! work priced from what they found and reserved against its ceiling
//! (rungs 3 and 4). A step that fails says why and the rest still run;
//! one failed model request stops the model work with what it has.
use super::answer::{AnnotateOffer, Budget, Item, StepResult, StepState};
use super::estimate::{self, Tokens};
use super::lookups::{self, Found};
use super::patterns::{self, Kind};
use super::plan::{Keep, Method, Plan, Step};
use super::purse::Purse;
use super::run::{Run, chats, distinct_chats, merge};
use crate::AppError;
use crate::analytics::{ChatRef, FieldCoverage};
use std::collections::BTreeSet;
use std::time::Instant;

/// What the steps came to, before the answer is written.
pub(super) struct Ran {
    pub steps: Vec<StepResult>,
    pub coverage: Vec<FieldCoverage>,
    pub revision: Option<String>,
    pub unrecorded: Vec<String>,
    /// Reading chats waits for the person to approve this budget.
    pub pending: Option<Budget>,
    pub annotate: Option<AnnotateOffer>,
    /// What the model work was estimated to take: Mash's model's, or the
    /// calling agent's when it reads the findings itself.
    pub estimate: Option<super::answer::Estimate>,
}

/// What the run needs to decide on model work.
pub(super) struct Ask<'b> {
    pub question: &'b str,
    pub plan: &'b Plan,
    /// The token of the budget the person approved.
    pub approved: Option<&'b str>,
    pub pricing: Option<crate::model::pricing::Pricing>,
    /// What planning spent, which the estimate includes.
    pub planning: Tokens,
}

#[expect(
    clippy::too_many_lines,
    reason = "the cheap steps, then pricing and approval, then the model work, in order"
)]
pub(super) async fn run(run: &mut Run<'_>, ask: &Ask<'_>) -> Ran {
    let mut ran = Ran {
        steps: Vec::new(),
        coverage: Vec::new(),
        revision: None,
        unrecorded: Vec::new(),
        pending: None,
        annotate: None,
        estimate: None,
    };
    let steps = &ask.plan.steps;
    for step in steps
        .iter()
        .filter(|step| step.method.rung() <= 2 || step.method.rung() == 5)
    {
        let started = Instant::now();
        let mut result = begun(step);
        if let Err(error) = cheap(run, step, &mut ran, &mut result).await {
            result.state = StepState::Failed;
            result.reason = Some(error.error.message);
        }
        finish(&mut result, started);
        ran.steps.push(result);
    }
    let costly: Vec<&Step> = steps
        .iter()
        .filter(|step| matches!(step.method.rung(), 3 | 4))
        .collect();
    // Price the model work from what the cheap steps found, and settle
    // reading chats against the person's approval before anything is sent.
    let extracts: Vec<Vec<Item>> = costly
        .iter()
        .filter(|step| step.method.rung() == 3)
        .map(|step| inputs(&ran.steps, &step.method))
        .collect();
    let mut ceiling = extracts
        .iter()
        .map(|items| super::extract::price(items))
        .sum::<u64>()
        + super::compose::price(&ran.steps);
    let estimated = |ran: &mut Ran, run: &Run<'_>, reading: Option<&Budget>| {
        let planned = estimate::planned(
            run.calibration,
            ask.pricing,
            ask.planning,
            &extracts,
            &ran.steps,
            reading,
        );
        ran.estimate = Some(planned.estimate);
        (planned.cap, planned.held)
    };
    if costly.is_empty() {
        let (cap, held) = estimated(&mut ran, run, None);
        run.purse = Purse::priced(ceiling).capped(cap, held);
        order(&mut ran.steps, steps);
        return ran;
    }
    if let Some(step) = costly.iter().find(|step| step.method.rung() == 4) {
        match super::search::budget(run, ask, step, &ran.steps).await {
            Ok(budget) if ask.approved == Some(budget.token.as_str()) => {
                estimated(&mut ran, run, Some(&budget));
                ceiling += budget.max_tokens;
                run.purse = Purse::phased(ceiling);
            }
            Ok(budget) => {
                estimated(&mut ran, run, Some(&budget));
                ran.pending = Some(budget);
                for step in &costly {
                    let mut result = begun(step);
                    result.state = StepState::Waiting;
                    result.reason = Some(
                        "Waits for the person to approve the budget for reading chats.".into(),
                    );
                    ran.steps.push(result);
                }
                order(&mut ran.steps, steps);
                return ran;
            }
            Err(error) => {
                let mut result = begun(step);
                result.state = StepState::Failed;
                result.reason = Some(error.error.message);
                ran.steps.push(result);
            }
        }
    } else {
        let (cap, held) = estimated(&mut ran, run, None);
        run.purse = Purse::priced(ceiling).capped(cap, held);
    }
    let mut stopped = false;
    for step in costly {
        if ran.steps.iter().any(|done| done.id == step.id) {
            continue;
        }
        let started = Instant::now();
        let mut result = begun(step);
        if stopped {
            result.state = StepState::Skipped;
            result.reason = Some("An earlier model request failed; nothing was retried.".into());
        } else if let Err(error) = costly_step(run, ask, step, &mut ran, &mut result).await {
            result.state = StepState::Failed;
            result.reason = Some(error.error.message);
            stopped = run.model.is_some();
        }
        finish(&mut result, started);
        ran.steps.push(result);
    }
    order(&mut ran.steps, steps);
    ran
}

fn finish(result: &mut StepResult, started: Instant) {
    result.chats = distinct_chats(&result.items);
    result.elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
}

/// The results in the plan's order.
fn order(results: &mut [StepResult], steps: &[Step]) {
    results.sort_by_key(|result| steps.iter().position(|step| step.id == result.id));
}

pub(super) fn begun(step: &Step) -> StepResult {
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
        sql: None,
        search: None,
        truncated: false,
        chats: 0,
        elapsed_ms: 0,
        input_tokens: 0,
        output_tokens: 0,
    }
}

/// The items of the earlier steps a method reads.
pub(super) fn inputs(done: &[StepResult], method: &Method) -> Vec<Item> {
    method
        .reads()
        .into_iter()
        .filter_map(|id| done.iter().find(|step| step.id == id))
        .flat_map(|step| step.items.iter().cloned())
        .collect()
}

/// The chats an earlier step found.
pub(super) fn chats_of(done: &[StepResult], id: Option<&String>) -> Option<Vec<ChatRef>> {
    let id = id?;
    done.iter()
        .find(|step| &step.id == id)
        .map(|step| chats(&step.items))
}

async fn cheap(
    run: &mut Run<'_>,
    step: &Step,
    ran: &mut Ran,
    result: &mut StepResult,
) -> Result<(), AppError> {
    let found: Option<Found> = match &step.method {
        Method::Memory { words } => Some(lookups::memory(run, words).await?),
        Method::Facts {
            facet,
            value,
            words,
            chats_from,
        } => {
            let chats = chats_of(&ran.steps, chats_from.as_ref());
            Some(lookups::facts(run, *facet, value.as_deref(), words, chats).await?)
        }
        Method::Tally {
            facet,
            value,
            words,
        } => Some(super::tallies::facts(run, *facet, value.as_deref(), words).await?),
        Method::Notes {
            note,
            words,
            chats_from,
        } => {
            let chats = chats_of(&ran.steps, chats_from.as_ref());
            Some(lookups::notes(run, *note, words, chats).await?)
        }
        Method::Summaries { words, chats_from } => {
            let chats = chats_of(&ran.steps, chats_from.as_ref());
            Some(lookups::summaries(run, words, chats).await?)
        }
        Method::Topics { words } => Some(lookups::topics(run, words).await?),
        Method::References { reference, words } => {
            Some(super::tallies::references(run, reference.as_deref(), words).await?)
        }
        Method::Measure(measure) => Some(super::measured::run(run, measure).await?),
        Method::Sql { sql } => {
            result.sql = Some(sql.clone());
            Some(super::tallies::written(run, sql).await?)
        }
        Method::FilterChats { of, keep, limit } => {
            result.items = filtered(&ran.steps, of, *keep, *limit as usize);
            None
        }
        Method::GroupAndName { of } | Method::Sequence { of, .. } => {
            let items = inputs(&ran.steps, &step.method);
            let anchor = match &step.method {
                Method::Sequence { anchor, .. } => anchor.as_slice(),
                _ => &[],
            };
            let kind = if anchor.is_empty() {
                Kind::Group
            } else {
                Kind::Sequence
            };
            let _ = of;
            grouped(run, kind, items, anchor, result).await?;
            None
        }
        Method::Unrecorded { what } => {
            ran.unrecorded.push(what.clone());
            None
        }
        Method::Extract { .. } | Method::ReadChats { .. } | Method::ReadSearch { .. } => None,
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

async fn costly_step(
    run: &mut Run<'_>,
    ask: &Ask<'_>,
    step: &Step,
    ran: &mut Ran,
    result: &mut StepResult,
) -> Result<(), AppError> {
    match &step.method {
        Method::Extract { focus, .. } => {
            let items = inputs(&ran.steps, &step.method);
            let groups: Vec<_> = step
                .method
                .reads()
                .into_iter()
                .filter_map(|id| ran.steps.iter().find(|done| done.id == id))
                .flat_map(|done| done.groups.clone())
                .collect();
            if run.model.is_none() {
                // The calling agent extracts from what it is given.
                result.items = items;
                result.state = StepState::Yours;
                return Ok(());
            }
            let (claims, tokens) =
                super::extract::claims(run, ask.question, focus, &items, &groups).await?;
            result.items = claims;
            (result.input_tokens, result.output_tokens) = tokens;
        }
        Method::ReadChats { .. } | Method::ReadSearch { .. } => {
            let read = super::search::read(run, ask, step, &ran.steps).await?;
            result.items = read.items;
            result.figures = read.figures;
            result.search = Some(read.report);
            (result.input_tokens, result.output_tokens) = read.tokens;
            if run.model.is_none() {
                result.state = StepState::Yours;
            }
            ran.annotate = read.annotate;
            merge(&mut ran.coverage, read.coverage);
        }
        _ => {}
    }
    Ok(())
}

/// Rung 2: the chats of earlier steps, in all of them or in any.
type ChatSet = (Vec<Item>, BTreeSet<(String, String)>);

fn filtered(done: &[StepResult], of: &[String], keep: Keep, limit: usize) -> Vec<Item> {
    let sets: Vec<ChatSet> = of
        .iter()
        .filter_map(|id| done.iter().find(|step| &step.id == id))
        .map(|step| {
            let keys = step
                .items
                .iter()
                .filter_map(|item| Some((item.source_id.clone(), item.chat_id.clone()?)))
                .collect();
            (step.items.clone(), keys)
        })
        .collect();
    let wanted = |key: &(String, String)| match keep {
        Keep::All => sets.iter().all(|(_, keys)| keys.contains(key)),
        Keep::Any => true,
    };
    let mut kept = BTreeSet::new();
    let mut items = Vec::new();
    for (found, _) in &sets {
        for item in found {
            let Some(chat) = &item.chat_id else { continue };
            let key = (item.source_id.clone(), chat.clone());
            if wanted(&key) && (kept.contains(&key) || kept.len() < limit) {
                kept.insert(key);
                items.push(item.clone());
            }
        }
    }
    items
}

/// Rung 2 over an earlier step's items; the items it names are kept so an
/// answer can cite them.
async fn grouped(
    run: &mut Run<'_>,
    kind: Kind,
    items: Vec<Item>,
    anchor: &[String],
    result: &mut StepResult,
) -> Result<(), AppError> {
    let found = patterns::run(run, kind, &items, anchor).await?;
    result.groups = found.groups;
    result.patterns = found.patterns;
    result.figures = found.figures;
    result.truncated = found.truncated;
    let cited: BTreeSet<&String> = result
        .groups
        .iter()
        .flat_map(|group| group.items.iter().take(8))
        .chain(result.patterns.iter().flat_map(|p| &p.example))
        .collect();
    result.items = items
        .into_iter()
        .filter(|item| cited.contains(&item.handle))
        .collect();
    Ok(())
}
