//! Canonical reads preserve the released period, machine and memory selectors.
use super::{Error, Result, Work, input::Input, period::Resolved, store::Scope};
use mash_protocol::analytics::{QueryScope, SourceQuery, Text};

pub(super) struct Reading {
    pub period: QueryScope,
    pub memory: Option<QueryScope>,
    pub exclude_subagents: bool,
}
impl Reading {
    pub(super) fn of(input: &Input, work: &Work<'_>) -> Result<Self> {
        Self::selected(
            &input.period,
            input.scope.as_ref(),
            input.retained_bytes(work)?,
            work,
        )
    }

    /// Written documents use the same canonical period and memory selectors.
    pub(super) fn selected(
        resolved: &Resolved,
        scope: Option<&Scope>,
        retained: usize,
        work: &Work<'_>,
    ) -> Result<Self> {
        // The two owned scopes and subsequent source-query clones coexist with
        // the request; charge actual retained capacities before copying them.
        work.allocation(retained.saturating_mul(4))?;
        let agents = scope
            .and_then(|scope| scope.agents.as_ref())
            .map(|agents| {
                let mut selected = Vec::new();
                selected
                    .try_reserve_exact(agents.len())
                    .map_err(|_| super::topics::Error::Budget)?;
                for name in agents {
                    work.check()?;
                    selected.push(
                        name.parse()
                            .map_err(|_| Error::InvalidDataset("unsupported reflection agent"))?,
                    );
                }
                Ok::<_, Error>(selected)
            })
            .transpose()?;
        let period = QueryScope {
            start: Some(resolved.bounds_ms.0),
            end: Some(resolved.bounds_ms.1),
            projects: scope.and_then(|scope| scope.projects.clone()),
            agents,
            exporters: scope.and_then(|scope| scope.exporters.clone()),
            sources: scope.and_then(|scope| scope.sources.clone()),
            topics: scope.and_then(|scope| scope.topics.clone()),
            subjects: scope.and_then(|scope| scope.subjects.clone()),
            // Unscoped source/fingerprint reads historically keep subagents.
            // PeriodHistory then excludes them from facts independently.
            exclude_subagents: scope.is_some_and(|scope| scope.exclude_subagents),
            ..QueryScope::default()
        };
        period
            .validate()
            .map_err(|_| Error::InvalidDataset("invalid reflection selection"))?;
        let memory = if period.projects.is_some()
            || period.agents.is_some()
            || period.exporters.is_some()
            || period.sources.is_some()
            || period.topics.is_some()
            || period.subjects.is_some()
        {
            let mut memory = period.clone();
            // Memory's own saved/changed dates decide the month. Its saving
            // chat need not have dialogue in the selected month.
            memory.start = None;
            memory.end = None;
            Some(memory)
        } else {
            None
        };
        Ok(Self {
            period,
            memory,
            exclude_subagents: scope.is_none_or(|scope| scope.exclude_subagents),
        })
    }

    pub(super) fn first_source(&self, input: &Input, work: &Work<'_>) -> Result<SourceQuery> {
        work.allocation(input.retained_bytes(work)?.saturating_mul(4))?;
        let mut query = input.claim.as_ref().map_or_else(
            || {
                let mut selection = self.period.selection();
                selection.text = Some(Text::Dialogue);
                SourceQuery {
                    nodes: None,
                    selection: Some(selection),
                }
            },
            super::super::source::Claim::query,
        );
        // A selected machine may have no contributed Sources. The claim's
        // source roster must not narrow the actual requested/authorized roster.
        query.nodes.clone_from(&input.nodes);
        Ok(query)
    }

    pub(super) fn projected_source(input: &Input, work: &Work<'_>) -> Result<Option<SourceQuery>> {
        work.allocation(input.retained_bytes(work)?.saturating_mul(4))?;
        Ok(input
            .claim
            .as_ref()
            .and_then(|claim| claim.projected(Text::Dialogue))
            .map(|mut query| {
                query.nodes.clone_from(&input.nodes);
                query
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        input::{self, Operation},
        period,
        store::Scope,
    };
    use super::*;
    use mash_protocol::insights::reflection::Period;
    use std::{
        sync::atomic::AtomicBool,
        time::{Duration, Instant},
    };

    #[test]
    fn reflection_reads_separate_month_dialogue_from_memory_saved_in_quiet_chats() {
        let signal = AtomicBool::new(false);
        let work = Work {
            deadline: Instant::now() + Duration::from_secs(30),
            cancelled: &signal,
            max_bytes: 32 * 1024 * 1024,
        };
        let mut input = Input {
            operation: Operation::Facts {
                fingerprint: "untrusted input".into(),
            },
            period: period::resolve(
                &Period {
                    start: "2026-11-01T00:00:00Z".into(),
                    end: "2026-12-01T00:00:00Z".into(),
                    time_zone: "UTC".into(),
                },
                &work,
            )
            .unwrap(),
            scope: None,
            nodes: Some(Vec::new()),
            claim: None,
        };
        let reading = Reading::of(&input, &work).unwrap();
        assert!(reading.memory.is_none());
        assert!(!reading.period.exclude_subagents);
        assert!(reading.exclude_subagents);
        assert_eq!(
            reading.first_source(&input, &work).unwrap().nodes,
            Some(Vec::new())
        );
        assert!(Reading::projected_source(&input, &work).unwrap().is_none());
        input.nodes = None;
        input.scope = Some(Scope {
            projects: Some(vec!["repository".into()]),
            ..Scope::default()
        });
        let reading = Reading::of(&input, &work).unwrap();
        assert!(reading.period.exclude_subagents);
        assert!(reading.period.start.is_some());
        let memory = reading.memory.as_ref().unwrap();
        assert!(memory.start.is_none() && memory.end.is_none());
        assert_eq!(
            memory.projects.as_deref(),
            Some(["repository".to_owned()].as_slice())
        );
        let source = reading.first_source(&input, &work).unwrap();
        assert!(source.nodes.is_none());
        assert!(matches!(
            source.selection.unwrap().text,
            Some(Text::Dialogue)
        ));
        assert!(
            Reading::of(
                &input,
                &Work {
                    max_bytes: 0,
                    ..work
                }
            )
            .is_err()
        );
        // The decoder still distinguishes a real facts request from other tags.
        assert!(
            input::decode(br#"{"operation":"unknown"}"#, &work)
                .unwrap()
                .is_none()
        );
    }
}
