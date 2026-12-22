//! Bounded, read-only project questions shared by MCP and Mashy.
use super::{
    FieldCoverage, Limits, Query, QueryScope, ResultSet, Scalar, Source,
    history_evidence::LookupView,
};
use mash_model::{AppError, redaction::Policy};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const DAY: i64 = 86_400_000;
const MAX_SPAN: i64 = 366 * DAY;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Period {
    /// Inclusive UTC epoch milliseconds.
    pub after_ms: i64,
    /// Exclusive UTC epoch milliseconds.
    pub before_ms: i64,
}

impl Period {
    fn validate(&self) -> Result<(), AppError> {
        if !(1..=MAX_SPAN).contains(&self.before_ms.saturating_sub(self.after_ms))
            || [self.after_ms, self.before_ms]
                .into_iter()
                .any(|time| jiff::Timestamp::from_millisecond(time).is_err())
        {
            return Err(AppError::usage(
                "choose a valid, increasing time window of up to 366 days",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// Project key, recorded folder, or exact display name. Omit only for an all-project comparison or failure report.
    pub project: Option<String>,
    /// Restrict to these authorized machines. Omit for all machines in the group.
    pub nodes: Option<Vec<String>>,
    /// The reporting period, or a recent window when omitted.
    pub period: Option<Period>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    /// Project key, recorded folder, or exact display name.
    pub project: String,
    /// Lookback in days from now. Omit for 30 days.
    #[schemars(range(min = 1, max = 90))]
    pub days: Option<u16>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FollowThrough {
    pub scope: Project,
    /// A specific literal phrase in the decision, rationale or subject.
    pub subject: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Failures {
    pub scope: Project,
    /// Optional exact name of the recorded tool or program, case insensitive.
    pub tool: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    /// Project key, recorded folder or exact display name. Omit for all projects.
    pub project: Option<String>,
    /// Restrict to these authorized machines. Omit for all machines in the group.
    pub nodes: Option<Vec<String>>,
    pub baseline: Period,
    pub current: Period,
}

#[derive(Debug, Clone)]
pub enum Request {
    Brief(Project),
    Timeline {
        input: Timeline,
        nodes: Option<Vec<String>>,
    },
    FollowThrough(FollowThrough),
    Failures(Failures),
    Comparison(Comparison),
}

pub struct Plan {
    pub query: Query,
    periods: Vec<Period>,
    caveats: &'static [&'static str],
    project_coverage_unavailable: bool,
}

impl Request {
    pub fn plan(self, now: i64) -> Result<Plan, AppError> {
        let mut parameters = BTreeMap::new();
        let (scope, periods, (sql, rows), caveats): (_, _, _, &[_]) = match self {
            Self::Brief(scope) => {
                required_project(&scope)?;
                let period = recent(&scope, 14, now);
                (
                    scope,
                    vec![period],
                    (include_str!("project_tools/brief.sql"), 28),
                    &[
                        "Recent chats and highlights are bounded. Topic notes are available only for chats with current annotations.",
                        "Tool failures are recorded outcomes. Missing evidence does not establish that work finished.",
                    ],
                )
            }
            Self::Timeline { input, nodes } => {
                return timeline_plan(&input, nodes, now);
            }
            Self::FollowThrough(input) => {
                required_project(&input.scope)?;
                let subject = bounded(&input.subject)?;
                parameters.insert("subject".into(), Scalar::Text(subject.into()));
                let period = recent(&input.scope, 90, now);
                (
                    input.scope,
                    vec![period],
                    (include_str!("project_tools/follow_through.sql"), 32),
                    &[
                        "A saved withdrawal or supersession is recorded evidence. Later dialogue and repository references are evidence to review.",
                        "Matching dialogue shows where the topic came up. Treat it as a decision only when the cited words establish one.",
                        "A reference does not establish a merge, shipment, causal relationship or current repository state.",
                    ],
                )
            }
            Self::Failures(input) => {
                let tool = input
                    .tool
                    .as_deref()
                    .map(bounded)
                    .transpose()?
                    .unwrap_or_default();
                parameters.insert("tool".into(), Scalar::Text(tool.to_lowercase()));
                let period = recent(&input.scope, 30, now);
                (
                    input.scope,
                    vec![period],
                    (include_str!("project_tools/failures.sql"), 12),
                    &[
                        "Counts cover explicitly failed calls, grouped by tool, program, status and exit code. Ambiguous pairings are excluded.",
                        "A later recorded success for the same tool and program in the same chat does not prove a fix.",
                    ],
                )
            }
            Self::Comparison(input) => {
                if input.baseline.before_ms > input.current.after_ms {
                    return Err(AppError::usage(
                        "the baseline must end before or at the start of the current period",
                    ));
                }
                for (prefix, period) in [("baseline", &input.baseline), ("current", &input.current)]
                {
                    parameters.insert(format!("{prefix}_start"), Scalar::Integer(period.after_ms));
                    parameters.insert(format!("{prefix}_end"), Scalar::Integer(period.before_ms));
                }
                parameters.insert(
                    "include_projects".into(),
                    Scalar::Boolean(input.project.is_none()),
                );
                (
                    Project {
                        project: input.project,
                        nodes: input.nodes,
                        period: None,
                    },
                    vec![input.baseline, input.current],
                    (include_str!("project_tools/comparison.sql"), 10),
                    &[
                        "Active and busy time come from measured sessions attributed by session start. They are not estimates of a person's hours worked.",
                        "A zero failure count means no matching failure was recorded. Compare period lengths and coverage before comparing totals.",
                        "All-project reports include overall totals and up to four project breakdowns, ordered by largest active-time change, then messages.",
                    ],
                )
            }
        };
        let (query, project_coverage_unavailable) =
            scoped_query(scope, &periods, sql, rows, parameters)?;
        Ok(Plan {
            query,
            periods,
            caveats,
            project_coverage_unavailable,
        })
    }
}

fn timeline_plan(input: &Timeline, nodes: Option<Vec<String>>, now: i64) -> Result<Plan, AppError> {
    let days = input.days.unwrap_or(30);
    if !(1..=90).contains(&days) {
        return Err(AppError::usage("choose a timeline of 1 to 90 days"));
    }
    let period = Period {
        after_ms: now.saturating_sub(i64::from(days) * DAY),
        before_ms: now,
    };
    period.validate()?;
    let project = bounded(&input.project)?;
    let key = project_key(project);
    let parameters = BTreeMap::from([
        ("key".into(), key.map_or(Scalar::Null, Scalar::Text)),
        ("name".into(), Scalar::Text(project.into())),
        ("after".into(), Scalar::Integer(period.after_ms)),
        ("before".into(), Scalar::Integer(period.before_ms)),
    ]);
    let query = Query {
        sql: include_str!("project_tools/timeline.sql")
            .lines()
            .map(str::trim)
            .collect::<Vec<_>>()
            .join("\n"),
        nodes,
        // The plan selects by indexed chat metadata, then reads notes from the
        // bounded set. A general time selection first scans messages for chat
        // membership and can turn this small report into a machine-wide read.
        selection: None,
        parameters,
        limits: Limits {
            max_rows: 32,
            max_bytes: 64_000,
            timeout_ms: 5_000,
        },
    };
    query.validate()?;
    Ok(Plan {
        query,
        periods: vec![period],
        caveats: &[
            "Spans show when the chat started and was last updated. It can start before the window, and the span can include idle time.",
            "A truncated result contains only the most recently updated matching chats.",
            "Topic and outcome notes come from current saved annotations. Consult their cited messages before calling work complete.",
        ],
        project_coverage_unavailable: true,
    })
}

fn project_key(project: &str) -> Option<String> {
    mash_model::project::folder(project)
        .or_else(|| mash_storage::projects::Key::of_label(project).map(|key| key.label()))
}

fn scoped_query(
    scope: Project,
    periods: &[Period],
    sql: &str,
    rows: u32,
    mut parameters: BTreeMap<String, Scalar>,
) -> Result<(Query, bool), AppError> {
    for period in periods {
        period.validate()?;
    }
    let first = &periods[0];
    let last = periods.last().unwrap_or(first);
    if last.before_ms.saturating_sub(first.after_ms) > MAX_SPAN {
        return Err(AppError::usage(
            "the combined reporting window can span at most 366 days",
        ));
    }
    let project = scope
        .project
        .as_deref()
        .map(bounded)
        .transpose()?
        .unwrap_or_default();
    // Repository keys and folders can narrow the date-scoped views directly.
    // Display names are matched through the same authorized chat relation.
    let project_key = project_key(project);
    let keyed = project_key.is_some();
    parameters.insert(
        "project".into(),
        Scalar::Text(if keyed { String::new() } else { project.into() }),
    );
    let query = Query {
        // These fixed templates contain no multiline literals. Indentation
        // should not consume the analytical reader's statement token limit.
        sql: sql.lines().map(str::trim).collect::<Vec<_>>().join("\n"),
        nodes: scope.nodes,
        selection: Some(QueryScope {
            start: Some(first.after_ms),
            end: Some(last.before_ms),
            projects: project_key.map(|key| vec![key]),
            exclude_subagents: true,
            ..QueryScope::default()
        }),
        parameters,
        limits: Limits {
            max_rows: rows,
            max_bytes: 64_000,
            timeout_ms: 5_000,
        },
    };
    query.validate()?;
    Ok((query, !keyed && !project.is_empty()))
}

fn recent(scope: &Project, days: i64, now: i64) -> Period {
    scope.period.clone().unwrap_or(Period {
        after_ms: now.saturating_sub(days * DAY),
        before_ms: now,
    })
}

fn required_project(scope: &Project) -> Result<(), AppError> {
    scope
        .project
        .as_deref()
        .ok_or_else(|| AppError::usage("choose a project"))
        .and_then(bounded)
        .map(|_| ())
}

fn invalid_text() -> AppError {
    AppError::usage("give a nonblank project, subject or tool name of at most 256 characters")
}

fn bounded(text: &str) -> Result<&str, AppError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 256 || text.contains('\0') {
        return Err(invalid_text());
    }
    Ok(text)
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub rows: Vec<Row>,
    pub periods: Vec<Period>,
    pub source_revision: String,
    pub sources: Vec<Source>,
    pub coverage: Vec<FieldCoverage>,
    pub excluded_undated_messages: u64,
    pub truncated: bool,
    pub warnings: Vec<String>,
    pub caveats: &'static [&'static str],
}

#[derive(Debug, Serialize)]
pub struct Row {
    #[serde(flatten)]
    pub fields: BTreeMap<String, Scalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lookup: Option<Citation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub later_success: Option<Citation>,
}

#[derive(Debug, Serialize)]
pub struct Citation {
    pub view: LookupView,
}

impl Plan {
    pub fn report(self, result: ResultSet, policy: Policy) -> Report {
        let mut warnings = result.warnings;
        let coverage = if self.project_coverage_unavailable {
            if !result.provenance.coverage.is_empty() {
                warnings.push(
                    "Service-wide derived coverage is omitted for this project report.".into(),
                );
            }
            Vec::new()
        } else {
            result.provenance.coverage
        };
        let rows = result
            .rows
            .into_iter()
            .map(|row| {
                let mut fields: BTreeMap<_, _> = result
                    .columns
                    .iter()
                    .zip(row)
                    .filter_map(|(column, mut value)| {
                        if value == Scalar::Null {
                            return None;
                        }
                        if let Scalar::Text(text) = &mut value
                            && !matches!(
                                column.name.as_str(),
                                "chat_id"
                                    | "node"
                                    | "message_id"
                                    | "later_success_id"
                                    | "topic_message_id"
                                    | "outcome_message_id"
                            )
                        {
                            *text = policy.text(text).chars().take(350).collect();
                        }
                        Some((column.name.clone(), value))
                    })
                    .collect();
                let make_citation = |id| match (fields.get(id), fields.get("node")) {
                    (Some(Scalar::Text(id)), Some(Scalar::Text(shared)))
                        if !id.is_empty() && !shared.is_empty() =>
                    {
                        Some(Citation {
                            view: LookupView {
                                id: id.clone(),
                                shared: shared.clone(),
                            },
                        })
                    }
                    _ => None,
                };
                let lookup = make_citation("message_id").or_else(|| make_citation("chat_id"));
                let later_success = make_citation("later_success_id");
                fields.remove("later_success_id");
                Row {
                    fields,
                    lookup,
                    later_success,
                }
            })
            .collect();
        Report {
            rows,
            periods: self.periods,
            source_revision: result.provenance.source_revision,
            sources: result.provenance.sources,
            coverage,
            excluded_undated_messages: result.provenance.excluded_undated_messages,
            truncated: result.truncated,
            warnings,
            caveats: self.caveats,
        }
    }
}
