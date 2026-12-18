//! The body scope must describe the Dataset claim, never replace its authority.
use super::super::{context_size::Size, period::Resolved, store::Scope};
use super::{Input, Operation, Result, Work, invalid, parsed, parsed_fields};
use mash_protocol::{analytics::Dataset, insights::reflection::InterruptedChat};
use serde_json::value::RawValue;

pub(super) fn nodes(
    nodes: &mut Option<Vec<String>>,
    scope: Option<&Scope>,
    work: &Work<'_>,
) -> Result<()> {
    if let Some(nodes) = nodes {
        if nodes.len() > 1024 {
            return Err(invalid());
        }
        for _ in nodes.iter() {
            work.check()?;
        }
        nodes.sort();
        if scope.is_some() {
            nodes.dedup();
        }
    }
    if scope.is_some_and(|scope| scope.nodes != *nodes) {
        return Err(invalid());
    }
    Ok(())
}
fn canonical<'a>(values: Option<&'a Vec<String>>, work: &Work<'_>) -> Result<Option<Vec<&'a str>>> {
    values
        .map(|values| {
            let mut output = Vec::new();
            output
                .try_reserve_exact(values.len())
                .map_err(|_| super::super::topics::Error::Budget)?;
            for value in values {
                work.check()?;
                output.push(value.as_str());
            }
            output.sort_unstable();
            output.dedup();
            Ok(output)
        })
        .transpose()
}

pub(in crate::insights::reflection) fn matches(
    data: &Dataset,
    period: &Resolved,
    scope: Option<&Scope>,
    nodes: Option<&[String]>,
    work: &Work<'_>,
) -> Result<()> {
    if let Some(nodes) = nodes {
        let mut named = std::collections::BTreeSet::new();
        for source in &data.sources {
            work.check()?;
            named.insert(source.node.as_str());
        }
        let mut selected = std::collections::BTreeSet::new();
        for node in nodes {
            work.check()?;
            selected.insert(node.as_str());
        }
        if !named.is_subset(&selected) {
            return Err(invalid());
        }
    }
    let Some(actual) = &data.scope else {
        // Previous clients sent complete Dataset records without a projection.
        // A richer report scope cannot be inferred from that legacy claim.
        if scope.is_some_and(|scope| {
            scope.projects.is_some()
                || scope.agents.is_some()
                || scope.exporters.is_some()
                || scope.sources.is_some()
                || scope.topics.is_some()
                || scope.subjects.is_some()
        }) {
            return Err(invalid());
        }
        return Ok(());
    };
    if actual.chats.is_some() || actual.turns.is_some()
        || actual.start!=Some(period.bounds_ms.0) || actual.end!=Some(period.bounds_ms.1)
        // The current app's unscoped reflection source projection keeps
        // subagents; PeriodHistory performs that exclusion itself.
        || actual.exclude_subagents!=scope.is_some_and(|scope|scope.exclude_subagents)
    {
        return Err(invalid());
    }
    for (actual, expected) in [
        (
            &actual.projects,
            scope.and_then(|scope| scope.projects.as_ref()),
        ),
        (
            &actual.exporters,
            scope.and_then(|scope| scope.exporters.as_ref()),
        ),
        (
            &actual.sources,
            scope.and_then(|scope| scope.sources.as_ref()),
        ),
        (
            &actual.topics,
            scope.and_then(|scope| scope.topics.as_ref()),
        ),
        (
            &actual.subjects,
            scope.and_then(|scope| scope.subjects.as_ref()),
        ),
    ] {
        if canonical(actual.as_ref(), work)? != canonical(expected, work)? {
            return Err(invalid());
        }
    }
    let agents = actual
        .agents
        .as_ref()
        .map(|agents| {
            let mut names = std::collections::BTreeSet::new();
            for agent in agents {
                work.check()?;
                names.insert(agent.as_str());
            }
            Ok::<_, super::super::Error>(names)
        })
        .transpose()?;
    let expected = scope
        .and_then(|scope| scope.agents.as_ref())
        .map(|agents| {
            let mut names = std::collections::BTreeSet::new();
            for agent in agents {
                work.check()?;
                names.insert(agent.as_str());
            }
            Ok::<_, super::super::Error>(names)
        })
        .transpose()?;
    if agents != expected {
        return Err(invalid());
    }
    actual.validate().map_err(|_| invalid())?;
    Ok(())
}

pub(in crate::insights::reflection) fn interruptions(
    raw: &RawValue,
    work: &Work<'_>,
) -> Result<()> {
    let rows: Vec<&RawValue> = parsed(raw)?;
    for raw in rows {
        work.check()?;
        parsed_fields(raw)?;
        let row: InterruptedChat = parsed(raw)?;
        if row.count == 0 {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn retained(value: &Input, work: &Work<'_>) -> Result<usize> {
    let mut size = Size::new(size_of::<Input>(), work)?;
    for text in [
        &value.period.original.start,
        &value.period.original.end,
        &value.period.original.time_zone,
    ] {
        size.string(text)?;
    }
    for text in &value.period.identity {
        size.string(text)?;
    }
    if let Some(nodes) = &value.nodes {
        size.strings(nodes)?;
    }
    if let Some(scope) = &value.scope {
        for names in [
            &scope.nodes,
            &scope.projects,
            &scope.agents,
            &scope.exporters,
            &scope.sources,
            &scope.topics,
            &scope.subjects,
        ]
        .into_iter()
        .flatten()
        {
            size.strings(names)?;
        }
    }
    match &value.operation {
        Operation::Reflection {
            writeup,
            fingerprint,
            pushback,
        } => {
            size.optional(fingerprint.as_ref())?;
            if let Some(writeup) = writeup {
                size.add(super::super::checks::writeup_bytes(writeup, work)?)?;
            }
            if let Some(scores) = pushback {
                size.add(super::super::friction::input_bytes(scores, work)?)?;
            }
        }
        Operation::Prompts { scorer, .. } => size.optional(scorer.as_ref())?,
        Operation::Facts { fingerprint } => size.string(fingerprint)?,
    }
    if let Some(claim) = &value.claim {
        // Claim is inline in Input; its header is already in size_of::<Input>().
        size.add(
            claim
                .retained_bytes(work)?
                .checked_sub(size_of::<super::Claim>())
                .ok_or(super::super::topics::Error::Budget)?,
        )?;
    }
    Ok(size.bytes)
}
