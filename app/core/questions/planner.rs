//! A plan written by the configured (cheap) model when the caller brings
//! none. It reads the question, the scope, the history's own names for
//! projects, agents and machines, how far notes cover the scope, the saved
//! questions, the glossary and the builder's catalogue, and returns a plan
//! checked like any other, with one correction. The model writes data:
//! steps from a fixed set, never SQL outside a labelled `sql` step.
use super::plan::{Method, Plan};
use super::run::Run;
use crate::AppError;
use crate::analytics::builder;
use std::collections::BTreeMap;

pub(super) const INSTRUCTIONS: &str = r"You plan how Mash answers a person's question about their own history of work with AI coding agents.
First write the interpretation: one sentence saying what will be counted or read. Then choose the outcome:
- answer: plan the steps for the stated interpretation. When the question has other reasonable readings, add up to three alternatives, each a whole plan of its own, which the person can re-ask with.
- clarify: only when the readings differ in which rung or how costly they are (for example counting stored notes against reading chats); put each reading in alternatives.
- unanswerable: when history cannot answer it (what happened outside the agents' chats, a profile of the person, comparing them with others): say why in reason and give up to three nearest questions Mash can answer, saved ones first.
When the question is one of the saved questions with only its period, projects, agents or machines changed, set saved to its id and leave steps empty. A question that changes a saved one's measure, grouping or steps is not that saved question.
Put the dates, projects, agents and machines the question names in slots, as the person said them; Mash resolves them against the names given.
Split the question into the evidence it needs and get each piece from the cheapest step that can supply it, cheapest first; every number comes from a count. For tendencies, count first (tally, topics, measure), then extract claims from the largest groups. To read chats, use read_chats: up to 12 chats, those an earlier step found (chats_from) or else search's first for the question and subqueries. Use read_search, a budgeted search over many chapters, only when the answer may lie outside the chats search finds first; never use read_chats or read_search for how often. When no step expresses a piece, name it in not_modelled; a sql step is a last resort and is shown to the person. Write up to five short subqueries that rephrase the question for search.
Words are a few lowercase words or stems a matching row would contain, synonyms included; leave words empty to take every row. When a measure stands in for what was asked, say so in proxy. Never plan to score, rank or compare people. Step ids are short lowercase names.";

/// The plan the model wrote, checked; and its tokens.
pub(super) struct Planned {
    pub plan: Result<Plan, String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub requests: u32,
    /// What the service reported the requests spent, charges included.
    pub spent: crate::model::spend::Spent,
}

pub(super) async fn plan(
    run: &mut Run<'_>,
    endpoint: &crate::model::Endpoint<'_>,
    question: &str,
    values: &super::values::Values,
) -> Result<Planned, AppError> {
    let coverage = coverage(run).await.unwrap_or_default();
    let saved = super::saved::offered(run.configuration).await;
    let catalog = builder::catalog();
    let input = serde_json::json!({
        "question": question,
        "scope": run.scope,
        "time_zone": run.time_zone,
        "today": jiff::tz::db().get(&run.time_zone).map_or_else(|_| jiff::Timestamp::now().to_string(), |zone| jiff::Timestamp::now().to_zoned_datetime(zone).date().to_string()),
        "names": {
            "projects": values.projects.iter().map(|(_, name)| name).collect::<Vec<_>>(),
            "agents": values.agents,
            "machines": values.machines,
        },
        "coverage": coverage,
        "saved": saved.iter().map(|(id, phrasings, interpretation)| serde_json::json!({"id": id, "phrasings": phrasings, "interpretation": interpretation})).collect::<Vec<_>>(),
        "glossary": super::glossary::text(),
        "measures": catalog.measures.iter().map(|m| (m.name.as_str(), m.grain.name(), m.description.as_str())).collect::<Vec<_>>(),
        "fields": catalog.fields.iter().map(|f| (f.name.as_str(), f.grains.iter().map(|g| g.name()).collect::<Vec<_>>())).collect::<Vec<_>>(),
        "examples": super::examples::plans(),
    });
    let limits = crate::model::Limits {
        max_tokens: 6_000,
        timeout: std::time::Duration::from_secs(90),
        max_request: 768 * 1024,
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
        spent: crate::model::spend::Spent::of_all(&written.used),
    })
}

/// The plan, if it and its alternatives pass the checks and every measure
/// compiles against the catalogue.
pub(super) fn checked(
    plan: Plan,
    nodes: Option<&[String]>,
    scope: &crate::analytics::QueryScope,
    time_zone: &str,
) -> Result<Plan, String> {
    plan.validate().map_err(|error| error.error.message)?;
    let all = plan.steps.iter().chain(
        plan.alternatives
            .iter()
            .flat_map(|alternative| &alternative.steps),
    );
    for step in all {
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
