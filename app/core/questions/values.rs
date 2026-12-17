//! Slots resolved in code against the history's own values before anyone
//! is asked: a project as the person named it becomes the projects chats
//! record that match it, an agent becomes its provider, a machine its id,
//! and days become the period in the person's time zone. A name that
//! matches nothing is not guessed: the answer says so and offers the
//! nearest names.
use super::lookups::text;
use super::plan::Slots;
use super::run::Run;
use crate::AppError;
use crate::analytics::QueryScope;
use std::collections::BTreeMap;

/// Values read to resolve names against.
const VALUES: u32 = 2_000;

/// The history's own names, for the planner and for resolving slots.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub(super) struct Values {
    /// (recorded project, its display name)
    pub projects: Vec<(String, String)>,
    pub agents: Vec<String>,
    pub machines: Vec<String>,
}

pub(super) async fn read(run: &Run<'_>) -> Result<Values, AppError> {
    let sql = "SELECT project, project_name, agent, node, count(*) AS chats FROM chats \
               WHERE project IS NOT NULL GROUP BY project, project_name, agent, node \
               ORDER BY chats DESC";
    let result = run
        .query(sql.into(), BTreeMap::new(), Some(run.scope.clone()), VALUES)
        .await?;
    let mut values = Values::default();
    for row in &result.rows {
        let field = |name: &str| text(&result, row, name);
        if let Some(project) = field("project") {
            let name = field("project_name").unwrap_or_else(|| project.clone());
            if !values.projects.iter().any(|(known, _)| *known == project) {
                values.projects.push((project, name));
            }
        }
        for (list, name) in [
            (&mut values.agents, "agent"),
            (&mut values.machines, "node"),
        ] {
            if let Some(value) = field(name)
                && !list.contains(&value)
            {
                list.push(value);
            }
        }
    }
    values.projects.truncate(200);
    Ok(values)
}

/// What resolving slots came to: the scope narrowed, or the names that
/// match nothing with the nearest that exist.
pub(super) enum Resolved {
    Scope(Box<QueryScope>, Option<Vec<String>>),
    Unknown(Vec<String>),
}

pub(super) fn resolve(
    slots: &Slots,
    values: &Values,
    scope: &QueryScope,
    nodes: Option<&Vec<String>>,
    time_zone: &str,
) -> Resolved {
    let mut scope = scope.clone();
    let mut nodes = nodes.cloned();
    let mut unknown = Vec::new();
    let near = |name: &str| name.to_lowercase().replace(['-', '_', '.'], " ");
    if !slots.projects.is_empty() {
        let mut found = Vec::new();
        for name in &slots.projects {
            let wanted = near(name);
            let matched: Vec<String> = values
                .projects
                .iter()
                .filter(|(project, display)| {
                    near(display) == wanted
                        || near(project).contains(&wanted)
                        || near(display).contains(&wanted)
                })
                .map(|(project, _)| project.clone())
                .collect();
            if matched.is_empty() {
                let nearest: Vec<&str> = values
                    .projects
                    .iter()
                    .map(|(_, display)| display.as_str())
                    .take(3)
                    .collect();
                unknown.push(format!(
                    "no project named \"{name}\" (nearest: {})",
                    nearest.join(", ")
                ));
            }
            found.extend(matched);
        }
        scope.projects = Some(narrowed(scope.projects.take(), found));
    }
    if !slots.agents.is_empty() {
        let mut found = Vec::new();
        for name in &slots.agents {
            let wanted = near(name);
            let matched = mash_model::provider::Provider::ALL
                .iter()
                .copied()
                .filter(|provider| {
                    let known = near(provider.as_str());
                    known.contains(&wanted) || wanted.contains(&known)
                })
                .collect::<Vec<_>>();
            if matched.is_empty() {
                unknown.push(format!("no agent named \"{name}\""));
            }
            found.extend(matched);
        }
        scope.agents = Some(match scope.agents.take() {
            Some(within) => found
                .into_iter()
                .filter(|agent| within.contains(agent))
                .collect(),
            None => found,
        });
    }
    if !slots.machines.is_empty() {
        let found: Vec<String> = values
            .machines
            .iter()
            .filter(|machine| {
                slots
                    .machines
                    .iter()
                    .any(|name| near(machine).contains(&near(name)))
            })
            .cloned()
            .collect();
        if found.is_empty() {
            unknown.push(format!("no machine named {}", slots.machines.join(", ")));
        }
        nodes = Some(narrowed(nodes, found));
    }
    for (day, end) in [(&slots.since, false), (&slots.until, true)] {
        let Some(day) = day else { continue };
        match day_bound(day, time_zone, end) {
            Some(at) if end => scope.end = Some(scope.end.map_or(at, |held| held.min(at))),
            Some(at) => scope.start = Some(scope.start.map_or(at, |held| held.max(at))),
            None => unknown.push(format!("no day {day}")),
        }
    }
    if let (Some(start), Some(end)) = (scope.start, scope.end)
        && start >= end
    {
        unknown.push(format!(
            "the days asked for ({} to {}) lie outside the period being read",
            slots.since.as_deref().unwrap_or("its start"),
            slots.until.as_deref().unwrap_or("its end")
        ));
    }
    if unknown.is_empty() {
        Resolved::Scope(Box::new(scope), nodes)
    } else {
        Resolved::Unknown(unknown)
    }
}

fn narrowed(within: Option<Vec<String>>, found: Vec<String>) -> Vec<String> {
    match within {
        Some(within) => found
            .into_iter()
            .filter(|value| within.contains(value))
            .collect(),
        None => found,
    }
}

/// The start of `day` (or of the day after, for an end) in `time_zone`,
/// in Unix milliseconds.
fn day_bound(day: &str, time_zone: &str, end: bool) -> Option<i64> {
    let date = jiff::civil::Date::strptime("%Y-%m-%d", day).ok()?;
    let date = if end { date.tomorrow().ok()? } else { date };
    let zone = jiff::tz::db().get(time_zone).ok()?;
    Some(
        date.to_zoned_datetime(zone)
            .ok()?
            .timestamp()
            .as_millisecond(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> Values {
        Values {
            projects: vec![
                ("https://github.com/mashhq/mash.git".into(), "mash".into()),
                ("/home/james/scratch/gohawk".into(), "gohawk".into()),
            ],
            agents: vec!["codex".into()],
            machines: vec!["laptop".into(), "xenia".into()],
        }
    }

    #[test]
    fn names_resolve_against_the_history_or_are_reported_with_the_nearest() {
        let slots = Slots {
            since: Some("2026-12-01".into()),
            until: Some("2026-12-07".into()),
            projects: vec!["Mash".into()],
            agents: vec!["claude".into()],
            machines: vec!["Xenia".into()],
        };
        let Resolved::Scope(scope, nodes) = resolve(
            &slots,
            &values(),
            &QueryScope::default(),
            None,
            "Europe/Berlin",
        ) else {
            panic!("resolved");
        };
        assert_eq!(
            scope.projects,
            Some(vec!["https://github.com/mashhq/mash.git".to_owned()])
        );
        assert_eq!(
            scope.agents,
            Some(vec![mash_model::provider::Provider::ClaudeCode])
        );
        assert_eq!(nodes, Some(vec!["xenia".to_owned()]));
        // Midnight in Berlin, an hour before UTC's, to the end of the 7th.
        assert_eq!(scope.start, Some(1_796_079_600_000));
        assert_eq!(scope.end, Some(1_796_684_400_000));
        let unknown = Slots {
            projects: vec!["hermes".into()],
            ..Slots::default()
        };
        let Resolved::Unknown(found) =
            resolve(&unknown, &values(), &QueryScope::default(), None, "UTC")
        else {
            panic!("unknown");
        };
        assert!(
            found[0].contains("no project named \"hermes\" (nearest: mash, gohawk)"),
            "{found:?}"
        );
        // December asked of a November scope: nothing to read, said so.
        let november = QueryScope {
            start: Some(1_793_491_200_000),
            end: Some(1_796_083_200_000),
            ..QueryScope::default()
        };
        let december = Slots {
            since: Some("2026-12-01".into()),
            until: Some("2026-12-31".into()),
            ..Slots::default()
        };
        let Resolved::Unknown(found) = resolve(&december, &values(), &november, None, "UTC") else {
            panic!("outside");
        };
        assert!(
            found[0].contains("(2026-12-01 to 2026-12-31) lie outside the period"),
            "{found:?}"
        );
    }
}
