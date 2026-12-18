//! Assemble one reflection context from already-authorized masked service rows.
use super::{
    Core, PeriodHistory, Result, Work, budgets, chats, numbers, prepare, projects, shares,
};
use crate::insights::{
    analysis::topics::Error,
    reflection::{friction, habits, history::ChatKey, memory, sample},
};
use mash_protocol::insights::reflection::{
    Context, ContextKind, Coverage, FrictionUnmeasured, InterruptedChat, Interruptions,
    LateSessions, MemoryRows, Pushback, Read,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(in super::super) struct Inputs<'a> {
    pub interruptions: Option<&'a Vec<InterruptedChat>>,
    pub scores: Option<&'a Pushback>,
    pub memory: Option<&'a MemoryRows>,
}

pub(in super::super) fn build(
    history: &PeriodHistory<'_>,
    input: &Inputs<'_>,
    work: &Work<'_>,
) -> Result<Context> {
    let input_bytes = budgets::inputs(input, work)?;
    let core = prepare(history, &budgets::minus(work, input_bytes)?)?;
    let ancestors = budgets::ancestry(history, &core, work)?;
    let auxiliary = history
        .chats
        .len()
        .checked_mul(512)
        .and_then(|n| n.checked_add(input.interruptions.map_or(0, Vec::len).checked_mul(256)?))
        .ok_or(Error::Budget)?;
    let external = input_bytes.checked_add(auxiliary).ok_or(Error::Budget)?;
    let initial = budgets::minus(work, ancestors.checked_add(external).ok_or(Error::Budget)?)?;
    budgets::workspace(history, &initial)?;
    let interrupted = interruption_counts(history, input, &initial)?;
    let mut context = empty(history, &core, work)?;
    let mut pushed = None;
    if let Some(scores) = input.scores.filter(|scores| scores.skipped.is_none()) {
        let retained = budgets::external(&context, external, work)?;
        let found = friction::candidates(history, &core, &budgets::minus(work, retained)?)?;
        // The scoring phase charges the supplied score buffer itself.
        let retained = retained
            .checked_sub(friction::input_bytes(scores, work)?)
            .ok_or(Error::Budget)?;
        let (facts, counts) = friction::pushback(&found, scores, &budgets::minus(work, retained)?)?;
        context.friction = Some(facts);
        context.friction_unmeasured = None;
        pushed = Some(counts);
    }
    let retained = budgets::external(&context, external, work)?;
    let local = budgets::minus(work, retained.checked_add(ancestors).ok_or(Error::Budget)?)?;
    budgets::workspace(history, &local)?;
    let distribution = shares::build(history, &core, &local)?;
    context.read = distribution.read;
    context.repositories = distribution.repositories;
    context.agents = distribution.agents;
    context.machines = distribution.machines;
    let retained = budgets::external(&context, external, work)?;
    let local = budgets::minus(work, retained.checked_add(ancestors).ok_or(Error::Budget)?)?;
    budgets::workspace(history, &local)?;
    context.chats = chats::build(
        history,
        &core,
        interrupted.as_ref(),
        pushed.as_ref(),
        &local,
    )?;
    context.projects = projects::build(
        history,
        &core,
        interrupted.as_ref(),
        pushed.as_ref(),
        &local,
    )?;
    context.late_sessions = numbers::late_sessions(history, &core, &local)?;
    context.interruptions = interrupted
        .as_ref()
        .map(|counts| -> Result<_> {
            let mut count = 0_u64;
            for value in counts.values() {
                work.check()?;
                count = count.checked_add(*value).ok_or(Error::Budget)?;
            }
            Ok(Interruptions {
                count,
                chats: counts.len() as u64,
            })
        })
        .transpose()?;
    let retained = budgets::external(&context, external, work)?;
    context.sample = sample::build(history, &core, &budgets::minus(work, retained)?)?;
    context.coverage.sample_messages = context.sample.len() as u64;
    let retained = budgets::external(&context, external, work)?;
    (context.repeated_instructions, context.similar_instructions) =
        habits::build(history, &core, &budgets::minus(work, retained)?)?;
    if let Some(rows) = input.memory {
        let retained = budgets::external(&context, external, work)?
            .checked_sub(memory::input_bytes(rows, work)?)
            .and_then(|n| n.checked_add(ancestors))
            .ok_or(Error::Budget)?;
        context.memory =
            memory::facts(Some(rows), history.period, &budgets::minus(work, retained)?)?;
    }
    if input.scores.is_some() && context.friction.is_none() {
        context.friction_unmeasured = Some(FrictionUnmeasured::TooManyPrompts);
    }
    let retained = budgets::external(&context, external, work)?
        .checked_add(ancestors)
        .ok_or(Error::Budget)?;
    work.allocation(retained)?;
    Ok(context)
}

fn empty(history: &PeriodHistory<'_>, core: &Core<'_>, work: &Work<'_>) -> Result<Context> {
    Ok(Context {
        kind: ContextKind::ReflectionContext,
        format_version: 2,
        period: history.period.original.clone(),
        source_revision: history.dataset.source_revision.clone(),
        history_fingerprint: history.fingerprint(work)?,
        coverage: Coverage {
            sources: history.dataset.sources.clone(),
            warnings: history.dataset.warnings.clone(),
            chats_in_period: history.chats.len() as u64,
            chats_listed: core.listed.len() as u64,
            subagent_chats_excluded: history.subagent_chats_excluded as u64,
            undated_messages: history.undated_messages as u64,
            messages_read: history.messages.len() as u64,
            sample_messages: 0,
        },
        read: Read {
            chats: 0,
            agents: Vec::new(),
            machines: Vec::new(),
        },
        numbers: core.numbers.clone(),
        repositories: Vec::new(),
        agents: Vec::new(),
        machines: Vec::new(),
        chats: Vec::new(),
        repeated_instructions: Vec::new(),
        similar_instructions: Vec::new(),
        repeated_commands: Vec::new(),
        interruptions: None,
        friction: None,
        friction_unmeasured: Some(FrictionUnmeasured::NotScored),
        projects: Vec::new(),
        late_sessions: LateSessions {
            after_hour: 0,
            before_hour: 5,
            sessions: 0,
            top_repository: None,
        },
        sample: Vec::new(),
        memory: None,
    })
}

fn interruption_counts<'a>(
    history: &PeriodHistory<'a>,
    input: &Inputs<'a>,
    work: &Work<'_>,
) -> Result<Option<BTreeMap<ChatKey<'a>, u64>>> {
    let Some(rows) = input.interruptions else {
        return Ok(None);
    };
    let mut counts = BTreeMap::new();
    for row in rows {
        work.check()?;
        let key = (row.source_id.as_str(), row.chat_id.as_str());
        if history.chats.contains_key(&key) {
            let count = counts.entry(key).or_insert(0_u64);
            *count = count.checked_add(row.count).ok_or(Error::Budget)?;
        }
    }
    Ok(Some(counts))
}
