//! A plan written by the configured model when the caller brings none: the
//! question, the scope, the builder's catalogue and how far notes cover the
//! scope go in; a plan comes back, checked like any other, with one
//! correction. The model writes data, never SQL.
use super::plan::{Method, Plan};
use super::run::Run;
use crate::AppError;
use crate::analytics::builder;
use std::collections::BTreeMap;

pub(super) const INSTRUCTIONS: &str = r"You plan how Mash answers a person's question about their own history of work with AI coding agents.
Split the question into the pieces of evidence it needs and get each piece from the cheapest rung that can supply it, listing steps cheapest first:
0 memory: saved decisions, preferences and notes.
1 measure: a number from the builder catalogue given below (grains, measures, fields); facts: claims stored annotations make, each citing a message (facet goal, outcome, friction, choice or topic; a choice's value is design, technology or process); notes: chapter notes (summary sentences, friction, choices); summaries: whole-chat summaries; topics: topics and how many chats each covers.
2 group: similar phrases an earlier step found, grouped; sequence: steps that recur in order across chats an earlier notes or facts step found, before whatever matches the anchor words.
3 read: a model reads what earlier steps found, for a question that needs judgement over them.
4 read_chats: a model reads chats themselves. Costly and asks the person first: use it only when notes do not cover the scope (see coverage) or cannot hold the answer, and read few chats.
5 unrecorded: something the question needs that history does not record, such as what happened outside the agents' chats.
Rules: words are a few lowercase words or stems a matching row would contain, synonyms included; leave words empty to take every row. When a measure stands in for what was asked (time running test commands for time spent on tests), say so in proxy. Counting questions need a measure; tendency and pattern questions need facts or notes, grouped, and a read step. Never plan to score, rank or compare people. Step ids are short lowercase names.";

/// The plan the model wrote, checked; and its tokens.
pub(super) struct Planned {
    pub plan: Result<Plan, String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub requests: u32,
}

pub(super) async fn plan(
    run: &mut Run<'_>,
    endpoint: &crate::model::Endpoint<'_>,
    question: &str,
) -> Result<Planned, AppError> {
    let coverage = coverage(run).await.unwrap_or_default();
    let catalog = builder::catalog();
    let input = serde_json::json!({
        "question": question,
        "scope": run.scope,
        "coverage": coverage,
        "measures": catalog.measures.iter().map(|m| (m.name.as_str(), m.grain.name(), m.description.as_str())).collect::<Vec<_>>(),
        "fields": catalog.fields.iter().map(|f| (f.name.as_str(), f.grains.iter().map(|g| g.name()).collect::<Vec<_>>())).collect::<Vec<_>>(),
        "examples": super::examples::plans(),
    });
    let limits = crate::model::Limits {
        max_tokens: 4_000,
        timeout: std::time::Duration::from_secs(90),
        max_request: 512 * 1024,
        max_response: 1024 * 1024,
    };
    let nodes = run.nodes.clone();
    let scope = run.scope.clone();
    let zone = run.time_zone.clone();
    let written = crate::model::exchange(
        endpoint,
        limits,
        (INSTRUCTIONS, crate::model::schema::strict_for::<Plan>()),
        input.to_string(),
        |plan: Plan| checked(plan, nodes.as_deref(), &scope, &zone),
    )
    .await?;
    Ok(Planned {
        plan: written.outcome,
        input_tokens: written.input_tokens.unwrap_or(0),
        output_tokens: written.output_tokens.unwrap_or(0),
        requests: written.requests,
    })
}

/// The plan, if it passes the ladder's checks and every measure compiles.
pub(super) fn checked(
    plan: Plan,
    nodes: Option<&[String]>,
    scope: &crate::analytics::QueryScope,
    time_zone: &str,
) -> Result<Plan, String> {
    plan.validate().map_err(|error| error.error.message)?;
    for step in &plan.steps {
        if let Method::Measure(measure) = &step.method {
            super::measure::request(measure, nodes.map(<[String]>::to_vec), scope, time_zone)
                .map_err(|problem| format!("steps[{}].method: {problem}", step.id))?;
        }
    }
    Ok(plan)
}

/// How many of the scope's chats have notes, by state.
pub(super) async fn coverage(
    run: &Run<'_>,
) -> Result<BTreeMap<String, BTreeMap<String, f64>>, AppError> {
    let sql = super::statements::COVERAGE;
    let result = run
        .query(sql.into(), BTreeMap::new(), Some(run.scope.clone()), 50)
        .await?;
    let mut found: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    for row in &result.rows {
        let (Some(field), Some(state), Some(chats)) = (
            super::lookups::text(&result, row, "field"),
            super::lookups::text(&result, row, "state"),
            super::lookups::number(&result, row, "chats"),
        ) else {
            continue;
        };
        found.entry(field).or_default().insert(state, chats);
    }
    Ok(found)
}
