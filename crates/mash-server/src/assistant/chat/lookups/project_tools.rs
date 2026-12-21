//! Project reports use the same bounded queries as their MCP tools.
use super::{Context, MAX_RESULT, Reader, definitions::tool, lookup_error, parse, read_error};
use mash_llm::Tool;
use mash_model::redaction::Policy;
use mash_protocol::analytics::{
    Scalar,
    project_tools::{Comparison, Failures, FollowThrough, Period, Project, Request},
};
use serde::Deserialize;
use serde_json::json;

pub(super) fn tools() -> [Tool; 4] {
    let project = json!({"type":"string","description":"A project key, recorded folder, or exact display name."});
    let dates = json!({"type":"object","properties":{
        "from":{"type":"string","description":"First day, YYYY-MM-DD."},
        "to":{"type":"string","description":"Last day, included, YYYY-MM-DD."}
    },"required":["from","to"],"additionalProperties":false});
    [
        tool(
            "project_brief",
            "Catch up on a project in one lookup: recent chats by topic, saved decisions, recorded outcomes and failures, explicit handoffs and coverage. Default: last 14 days.",
            &json!({"project":project,"period":dates}),
            &["project"],
        ),
        tool(
            "decision_follow_through",
            "Follow a specific decision within a project. Gives rationale, recorded supersessions, later dialogue and related file, commit, issue and PR observations. Default: last 90 days. A mention does not establish a merge or release.",
            &json!({"project":project,"subject":{"type":"string","description":"A short literal phrase in the decision, such as DirectML."},"period":dates}),
            &["project", "subject"],
        ),
        tool(
            "recurring_failures",
            "Group recorded failures across chats by tool, program, status and exit code. Gives totals, a representative citation and any later success for that tool and program in the sample chat. Default: last 30 days.",
            &json!({"project":project,"tool":{"type":"string","description":"Exact tool or program name."},"period":dates}),
            &[],
        ),
        tool(
            "compare_periods",
            "Compare two periods in one lookup: chats, user messages, session activity and measured time, recorded failures, coverage and example chats. Give both periods; omit project for all projects.",
            &json!({"project":project,"baseline":dates,"current":dates}),
            &["baseline", "current"],
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Days {
    from: String,
    to: String,
}

impl Days {
    fn period(&self, reader: &Reader) -> Result<Period, String> {
        let period = reader.period(Some(&self.from), Some(&self.to))?;
        let (Some(after), Some(before)) = (period.after, period.before) else {
            return Err("Give both dates for the period.".to_owned());
        };
        Ok(Period {
            after_ms: after * 1000,
            before_ms: before * 1000,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    project: Option<String>,
    period: Option<Days>,
    subject: Option<String>,
    tool: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Compare {
    project: Option<String>,
    baseline: Days,
    current: Days,
}

pub(super) async fn run(
    context: &Context,
    reader: &mut Reader,
    name: &str,
    arguments: &str,
) -> Result<String, String> {
    let request = if name == "compare_periods" {
        let input: Compare = parse(arguments)?;
        Request::Comparison(Comparison {
            project: input.project,
            nodes: None,
            baseline: input.baseline.period(reader)?,
            current: input.current.period(reader)?,
        })
    } else {
        let input: Input = parse(arguments)?;
        let scope = Project {
            project: input.project,
            nodes: None,
            period: input.period.map(|days| days.period(reader)).transpose()?,
        };
        match name {
            "project_brief" => Request::Brief(scope),
            "decision_follow_through" => Request::FollowThrough(FollowThrough {
                scope,
                subject: input
                    .subject
                    .ok_or_else(|| "Give a subject for the decision.".to_owned())?,
            }),
            "recurring_failures" => Request::Failures(Failures {
                scope,
                tool: input.tool,
            }),
            _ => return Err("That project lookup is unavailable.".to_owned()),
        }
    };
    let plan = request
        .plan(jiff::Timestamp::now().as_millisecond())
        .map_err(lookup_error)?;
    let result = crate::analytics::query_data(
        &context.app,
        &context.identity,
        None,
        context.asking.clone(),
        &plan.query,
    )
    .await
    .map_err(read_error)?;
    let report = plan.report(result, Policy::ON);
    let report_periods: Vec<_> = report.periods.iter().map(|period| json!({
        "from": reader.time(period.after_ms), "through": reader.time(period.before_ms.saturating_sub(1)),
    })).collect();
    let header = json!({"periods": report_periods,"coverage":report.coverage,"excluded_undated_messages":report.excluded_undated_messages,
                        "truncated":report.truncated,"warnings":report.warnings,"caveats":report.caveats});
    let mut shown = format!("{header}\n");
    if report.rows.is_empty() {
        shown.push_str("No matching observations were found.\n");
    }
    for mut row in report.rows {
        let field = |key| match row.fields.get(key) {
            Some(Scalar::Text(value)) => Some(value.as_str()),
            _ => None,
        };
        let chat = field("chat_id").map(str::to_owned);
        for key in ["at", "starts", "ends", "last_failed_at", "later_success_at"] {
            if let Some(value) = row.fields.get_mut(key)
                && let Scalar::Text(text) = value
                && let Ok(timestamp) = text.parse::<jiff::Timestamp>()
            {
                *text = reader.time(timestamp.as_millisecond());
            }
        }
        let line = serde_json::to_string(&row)
            .map_err(|_| "Mash could not encode the project report.".to_owned())?;
        if shown.len() + line.len() + 100 > MAX_RESULT {
            shown.push_str("Some evidence rows were omitted from this answer.\n");
            break;
        }
        if let Some(chat) = chat {
            for citation in [row.lookup, row.later_success].into_iter().flatten() {
                reader.saw(&citation.view.shared, &chat, None, &citation.view.id);
            }
        }
        shown.push_str(&line);
        shown.push('\n');
    }
    Ok(shown)
}
