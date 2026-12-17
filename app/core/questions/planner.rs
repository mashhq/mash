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
- clarify: when the readings differ in which rung or how costly they are (for example counting stored notes against reading chats), or when a vague word (best, going well, productive, good) can only be read through what history counts, such as outcomes, activity or friction; put each reading in alternatives.
- unanswerable: only when no reading can be answered from history (what happened outside the agents' chats, a profile of the person, comparing them with others): say why in reason and give up to three nearest questions Mash can answer, saved ones first.
When the question is one of the saved questions with only its period, projects, agents or machines changed, set saved to its id and leave steps empty. A question that changes a saved one's measure, grouping or steps is not that saved question.
Put the dates, projects, agents and machines the question names in slots, as the person said them; Mash resolves them against the names given.
Split the question into the evidence it needs and get each piece from the cheapest step that can supply it, cheapest first, and stop at the first rung that answers it; every number comes from a count. Saved memory, choice facts, a tally's subjects and a sequence's steps answer a question as they are: the answer cites them directly, so add no extract after them. Add extract only when many free-text items (friction moments, notes) must be read to say what kinds of thing happened. Notes and summaries only point to chats: when the question asks for an exact detail said in a chat (a name, a value, the words used, when something was first said), read those chats with read_chats chats_from that step. To read chats, use read_chats: up to 12 chats, those an earlier step found (chats_from) or else search's first for the question and subqueries. Use read_search, a budgeted search over many chapters, only when the answer may lie outside the chats search finds first; never use read_chats or read_search for how often. When no step expresses a piece, name it in not_modelled; a sql step is a last resort and is shown to the person. Write up to five short subqueries that rephrase the question for search.
Words are a few lowercase words or stems a matching row would contain, synonyms included; leave words empty to take every row. When a measure stands in for what was asked, say so in proxy. Never plan to score, rank or compare people. Step ids are short lowercase names.";

/// What the planner reads, in the order it is sent: first what is the same
/// for every question against one catalogue (the glossary, the builder's
/// measures and fields, and the example plans), so a service's prompt cache
/// can reuse it, then what varies, the steadiest first: the saved
/// questions, the history's names, the time zone and today, the scope and
/// how far notes cover it, and last the question. Fields serialize in the
/// order declared here.
#[derive(serde::Serialize)]
struct Input<'a> {
    glossary: String,
    measures: Vec<(&'a str, &'static str, &'a str)>,
    fields: Vec<(&'a str, Vec<&'static str>)>,
    examples: Vec<super::examples::Example>,
    saved: Vec<Saved<'a>>,
    names: Names<'a>,
    time_zone: &'a str,
    today: String,
    scope: &'a crate::analytics::QueryScope,
    coverage: Option<&'a Coverage>,
    question: &'a str,
}

#[derive(serde::Serialize)]
struct Saved<'a> {
    id: &'a str,
    phrasings: &'a [String],
    interpretation: &'a str,
}

#[derive(serde::Serialize)]
struct Names<'a> {
    projects: Vec<&'a str>,
    agents: &'a [String],
    machines: &'a [String],
}

type Coverage = BTreeMap<String, BTreeMap<String, f64>>;

impl<'a> Input<'a> {
    fn new(
        catalog: &'a builder::Catalog,
        question: &'a str,
        scope: &'a crate::analytics::QueryScope,
        time_zone: &'a str,
        today: String,
        values: &'a super::values::Values,
    ) -> Self {
        Self {
            glossary: super::glossary::text(),
            measures: catalog
                .measures
                .iter()
                .map(|m| (m.name.as_str(), m.grain.name(), m.description.as_str()))
                .collect(),
            fields: catalog
                .fields
                .iter()
                .map(|f| (f.name.as_str(), f.grains.iter().map(|g| g.name()).collect()))
                .collect(),
            examples: super::examples::plans(),
            saved: Vec::new(),
            names: Names {
                projects: values
                    .projects
                    .iter()
                    .map(|(_, name)| name.as_str())
                    .collect(),
                agents: &values.agents,
                machines: &values.machines,
            },
            time_zone,
            today,
            scope,
            coverage: None,
            question,
        }
    }

    fn with(mut self, coverage: &'a Coverage, saved: &'a [(String, Vec<String>, String)]) -> Self {
        self.coverage = Some(coverage);
        self.saved = saved
            .iter()
            .map(|(id, phrasings, interpretation)| Saved {
                id,
                phrasings,
                interpretation,
            })
            .collect();
        self
    }

    fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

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
    let today = jiff::tz::db().get(&run.time_zone).map_or_else(
        |_| jiff::Timestamp::now().to_string(),
        |zone| {
            jiff::Timestamp::now()
                .to_zoned_datetime(zone)
                .date()
                .to_string()
        },
    );
    let input = Input::new(
        &catalog,
        question,
        &run.scope,
        &run.time_zone,
        today,
        values,
    )
    .with(&coverage, &saved)
    .text();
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
        input,
        |plan: Plan| checked(plan, nodes.as_deref(), &scope, &zone),
        None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::QueryScope;

    /// Two questions with every varying part different share everything up
    /// to the saved questions: the instructions are one constant and the
    /// catalogue comes first in the user message, byte for byte.
    #[test]
    fn the_fixed_part_of_a_plan_request_comes_first_and_is_the_same_for_every_question() {
        let catalog = builder::catalog();
        let first_values = super::super::values::Values {
            projects: vec![("github.com/a/one".into(), "one".into())],
            agents: vec!["codex".into()],
            machines: vec!["laptop".into()],
        };
        let second_values = super::super::values::Values::default();
        let first_scope = QueryScope::default();
        let second_scope = QueryScope {
            start: Some(1_793_491_200_000),
            ..QueryScope::default()
        };
        let first_coverage =
            Coverage::from([("friction".into(), BTreeMap::from([("ok".into(), 3.0)]))]);
        let second_coverage = Coverage::new();
        let first_saved = [(
            "weekly".into(),
            vec!["what did I do".into()],
            "chats by week".into(),
        )];
        let first = Input::new(
            &catalog,
            "How often did builds fail?",
            &first_scope,
            "UTC",
            "2026-12-16".into(),
            &first_values,
        )
        .with(&first_coverage, &first_saved)
        .text();
        let second = Input::new(
            &catalog,
            "Which agent did I use most?",
            &second_scope,
            "Europe/London",
            "2026-12-17".into(),
            &second_values,
        )
        .with(&second_coverage, &[])
        .text();
        // Keys are found from the end: the examples hold plans with keys of
        // their own, and every key after them is the input's.
        let fixed = first.rfind(r#","saved":"#).unwrap();
        assert_eq!(second.rfind(r#","saved":"#), Some(fixed));
        assert_eq!(first[..fixed], second[..fixed]);
        assert!(first.starts_with(r#"{"glossary":"#), "{}", &first[..40]);
        for part in [r#""measures":"#, r#""fields":"#, r#""examples":"#] {
            assert!(
                first[..fixed].contains(part),
                "{part} is not in the fixed part"
            );
        }
        // The varying parts follow in their fixed order, the question last.
        let order = [
            "saved",
            "names",
            "time_zone",
            "today",
            "scope",
            "coverage",
            "question",
        ]
        .map(|key| first.rfind(&format!(r#","{key}":"#)).unwrap());
        assert!(order.is_sorted() && order[0] == fixed, "{order:?}");
        assert!(first.ends_with(r#""question":"How often did builds fail?"}"#));
        // Nothing is dropped: every part the planner read before is sent.
        let sent: serde_json::Value = serde_json::from_str(&first).unwrap();
        assert_eq!(sent["names"]["projects"], serde_json::json!(["one"]));
        assert_eq!(sent["saved"][0]["id"], "weekly");
        assert_eq!(sent["coverage"]["friction"]["ok"], 3.0);
        assert_eq!(
            sent["examples"].as_array().map(Vec::len),
            Some(super::super::examples::COUNT)
        );
    }
}
