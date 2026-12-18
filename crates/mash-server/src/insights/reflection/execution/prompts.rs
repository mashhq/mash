//! Reuse only standing scores by the requested scorer; never prune on a read.
use super::{Measured, Result, Work, context_size, facts, friction, history, remaining, store};
use mash_protocol::insights::reflection::{CandidatePrompt, Candidates, PromptsKind};
use std::collections::BTreeSet;

impl Measured {
    pub(in super::super) fn prompts(
        self,
        limit: u32,
        scorer: Option<&str>,
        work: &Work<'_>,
    ) -> Result<Candidates> {
        let foreign = self.held(work)?.saturating_add(scorer.map_or(0, str::len));
        let history = history::read(
            &self.dataset,
            &self.period,
            self.exclude_subagents,
            &remaining(work, foreign)?,
        )?;
        let core = facts::prepare(&history, &remaining(work, foreign)?)?;
        let found = friction::candidates(&history, &core, &remaining(work, foreign)?)?;
        let retained = foreign
            .saturating_add(found.ancestors(work)?)
            .saturating_add(found.retained_bytes(work)?);
        let kept = match (&self.store, scorer) {
            (Some(store), Some(_)) => match store.scores(
                self.nodes.as_deref(),
                &self.period,
                &remaining(work, retained)?,
            ) {
                Err(store::Error::InvalidReflection(_)) => None,
                other => other?,
            },
            _ => None,
        };
        let held = kept.as_ref().map_or(0, |value| value.pushback.scores.len());
        let standing = match kept
            .as_ref()
            .filter(|value| Some(value.pushback.scorer.as_str()) == scorer)
        {
            Some(value) => {
                let extra = foreign.saturating_add(
                    value
                        .retained_bytes(work)?
                        .saturating_sub(friction::input_bytes(&value.pushback, work)?),
                );
                friction::standing(&found, &value.pushback, &remaining(work, extra)?)?
            }
            None => Vec::new(),
        };
        let retained = retained.saturating_add(
            kept.as_ref()
                .map_or(Ok(0), |value| value.retained_bytes(work))?,
        );
        let mut size =
            context_size::Size::new(retained.saturating_add(size_of::<Candidates>()), work)?;
        size.vector(&standing)?;
        for score in &standing {
            size.reference(&score.reference)?;
            size.optional(score.input.as_ref())?;
        }
        size.add(standing.len().saturating_mul(128))?;
        let mut judged = BTreeSet::new();
        for score in &standing {
            work.check()?;
            judged.insert((
                score.reference.source_id.as_str(),
                score.reference.chat_id.as_str(),
                score.reference.message_id.as_str(),
            ));
        }
        candidate_output(&found, &judged, held, limit, size.bytes, work)
    }
}

fn candidate_output(
    found: &friction::Found<'_, '_>,
    judged: &BTreeSet<(&str, &str, &str)>,
    held: usize,
    limit: u32,
    retained: usize,
    work: &Work<'_>,
) -> Result<Candidates> {
    let mut result = Candidates {
        kind: PromptsKind::ReflectionPromptsResult,
        prompts: found.items.len() as u64,
        candidates: Vec::new(),
        reused: judged.len() as u64,
        dropped: held.saturating_sub(judged.len()) as u64,
    };
    // The limit counts all candidates, including already-paid ones.
    if found.items.len() > limit as usize {
        return Ok(result);
    }
    let mut output = 0usize;
    for candidate in &found.items {
        work.check()?;
        let row = candidate.prompt.message.row;
        if judged.contains(&(
            row.source_id.as_str(),
            row.chat_id.as_str(),
            row.id.as_str(),
        )) {
            continue;
        }
        output = output
            .saturating_add(size_of::<CandidatePrompt>())
            .saturating_add(row.source_id.len())
            .saturating_add(row.chat_id.len())
            .saturating_add(row.id.len())
            .saturating_add(candidate.agent_said.len())
            .saturating_add(candidate.person_wrote.len())
            .saturating_add(candidate.input.capacity());
        work.allocation(retained.saturating_add(output.saturating_mul(2)))?;
    }
    result
        .candidates
        .try_reserve_exact(found.items.len().saturating_sub(judged.len()))
        .map_err(|_| super::super::topics::Error::Budget)?;
    for candidate in &found.items {
        work.check()?;
        let row = candidate.prompt.message.row;
        if judged.contains(&(
            row.source_id.as_str(),
            row.chat_id.as_str(),
            row.id.as_str(),
        )) {
            continue;
        }
        result.candidates.push(CandidatePrompt {
            reference: candidate.reference(),
            agent_said: candidate.agent_said.to_owned(),
            person_wrote: candidate.person_wrote.to_owned(),
            input: Some(candidate.input.clone()),
        });
    }
    Ok(result)
}
