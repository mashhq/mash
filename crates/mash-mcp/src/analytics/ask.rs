//! `ask_history`: a free-form question about the person's history,
//! answered by the cheapest method that can. The agent writes the plan: how
//! it read the question, whether it can be answered, and typed steps from a
//! fixed set; Mash checks it, runs the steps (saved memory, counts and
//! lookups over stored notes, grouping and ordered steps), returns what
//! each found with the answer header every surface shows, and leaves the
//! reading to the agent. Reading chats waits for the person's yes to a
//! budget. Saving a question keeps its method, never an answer, and only
//! when the person asks. The same typed core answers report sections and
//! Mashy.
use crate::{Mash, Operation};
use mash_app::core::questions::{Plan, Request, actions::Action, examples};
use rmcp::schemars;
use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Doing {
    /// Answer `question` by `plan`; without a plan, the ladder and examples.
    #[default]
    Ask,
    /// Save the question's method (its plan), when the person asked to.
    Save,
    /// The saved questions.
    Saved,
    /// Delete a saved question, when the person asked to.
    Delete,
    /// Question shapes asked again and again, ranked by repeats, cost and
    /// rung: candidates for a saved question or a new stored measure.
    Recurring,
    /// The person said the answer to `question` by `plan` was wrong.
    Wrong,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ask {
    #[serde(default)]
    action: Doing,
    /// ask, save, wrong: the question as the person asked it.
    #[serde(default)]
    question: Option<String>,
    /// ask: machines to read.
    #[serde(default)]
    nodes: Option<Vec<String>>,
    /// ask: projects, agents and optional dates (epoch ms). Omit start and
    /// end for all history; questions have no 366-day report-period cap.
    #[serde(default)]
    scope: Option<mash_app::analytics::QueryScope>,
    /// ask: IANA time zone for days.
    #[serde(default)]
    time_zone: Option<String>,
    /// ask, save, wrong: the plan.
    #[serde(default)]
    plan: Option<Box<Plan>>,
    /// ask: the token of the budget the person approved for reading chats.
    #[serde(default)]
    approved: Option<String>,
    /// delete: the saved question's id.
    #[serde(default)]
    id: Option<String>,
    /// wrong: what was wrong, in the person's words.
    #[serde(default)]
    note: Option<String>,
}

/// What an agent is told when it asks without a plan.
#[derive(Serialize)]
struct Guide {
    needs_plan: bool,
    ladder: &'static str,
    examples: Vec<examples::Example>,
}

const LADDER: &str = "Write a plan: interpretation (one sentence: what will be counted or read) and outcome: answer (the steps for that reading; add up to 3 alternatives, each a plan, as re-asks), clarify (only when readings differ in rung or cost; each in alternatives) or unanswerable (reason, and up to 3 nearest answerable questions; for anything outside the agents' chats, a profile of the person, or comparing people). Put dates, projects, agents and machines the question names in slots; Mash resolves them against the history's own names. Steps, cheapest first: \
0 memory {words}: saved decisions and preferences. \
1 measure {grain, measures, aggregates, group_by, per, filters, limit}: catalogue numbers (describe_analytics_builder); tally {facet, value, words}: stored claims counted by subject (merged spellings counted as one), with cited examples (start here for tendencies); facts {facet goal|outcome|friction|choice|topic, value, words, chats_from}; notes {note, words, chats_from}: chapter notes; summaries; topics {words}: the topic hierarchy's matching topics and their chats; references {reference, words}; sql {sql}: a last resort, shown to the person; prefer naming the gap in not_modelled. \
2 filter_chats {of, keep all|any, limit}; group_and_name {of}; sequence {of, anchor}. \
3 extract {of, focus}: you extract cited claims from those items. \
4 read_chats {chats_from, chats}: the default for reading chats, up to 12: those an earlier step pinned down, else search's first for the question and subqueries; read_search {words, facets, chats_from, focus, sample}: only when the answer may lie outside those, a budgeted search over chapters that finds what happened, never how often (sample true tests a random sample and gives a share). Both first return `pending`, a budget: show it to the person and repeat the call with approved set to its token only if they agree. \
5 unrecorded {what}. \
Numbers come only from figures; cite messages for every claim about the person; say when a step measured a proxy and what coverage leaves out.";

#[tool_router(router = ask_router, vis = "pub(crate)")]
impl Mash {
    #[tool(
        annotations(read_only_hint = false, destructive_hint = false),
        description = "Answer a free-form question about the person's history (tendencies, habits, where they got stuck, how time went) by the cheapest method that can, and say how. ask with just the question gives the ladder and example plans; ask with question, scope and plan runs it and returns the answer header (interpretation, how each piece was made, coverage, the estimate of the model work left to do, which is your own reading when you read the findings, and the cost, the saved question it ran), each step's items (each citing a message), figures (numbers from queries), groups and patterns, and other readings to re-ask by. Write the answer yourself from those. A plan that reads chats first returns `pending`, a budget for the person to approve. save keeps a question's method (never an answer) and saved, delete manage them, only when the person asks; recurring lists question shapes asked again and again; wrong records the person's word that an answer was wrong. Answer about the person's tendencies only when asked; never score or compare people."
    )]
    async fn ask_history(
        &self,
        Parameters(input): Parameters<Ask>,
        context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> CallToolResult {
        let missing = |field: &str| {
            crate::tool_result(Err(mash_model::AppError::usage(format!(
                "ask_history needs {field}"
            ))))
        };
        let action = match input.action {
            Doing::Ask => {
                let Some(question) = input.question else {
                    return missing("question");
                };
                if input.plan.is_none() {
                    let guide = Guide {
                        needs_plan: true,
                        ladder: LADDER,
                        examples: examples::plans(),
                    };
                    return match serde_json::to_value(&guide) {
                        Ok(value) => CallToolResult::structured(value),
                        Err(_) => crate::tool_result(Err(mash_model::AppError::internal(
                            "encode the question guide",
                        ))),
                    };
                }
                Action::Ask(Box::new(Request {
                    question,
                    nodes: input.nodes,
                    scope: input.scope.unwrap_or_default(),
                    time_zone: input.time_zone,
                    plan: input.plan.map(|plan| *plan),
                    approved: input.approved,
                }))
            }
            Doing::Save | Doing::Wrong => {
                let (Some(question), Some(plan)) = (input.question, input.plan) else {
                    return missing("question and plan");
                };
                if input.action == Doing::Save {
                    Action::Save { question, plan }
                } else {
                    Action::Wrong {
                        question,
                        plan,
                        note: input.note,
                    }
                }
            }
            Doing::Saved => Action::Saved,
            Doing::Delete => {
                let Some(id) = input.id else {
                    return missing("id");
                };
                Action::Delete { id }
            }
            Doing::Recurring => Action::Recurring,
        };
        if action.writes() {
            self.perform(Operation::Questions(Box::new(action))).await
        } else {
            self.execute_with_progress(Operation::Questions(Box::new(action)), Some(context))
                .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_questions_can_read_all_history_or_more_than_a_report_year() {
        for dates in [
            serde_json::json!({}),
            serde_json::json!({"start":0,"end":63_072_000_000_i64}),
        ] {
            let ask: Ask = serde_json::from_value(serde_json::json!({
                "question":"Did we ever discuss storage?", "scope": dates
            }))
            .unwrap();
            let scope = ask.scope.unwrap();
            scope.validate().unwrap();
            assert_eq!(scope.start, dates["start"].as_i64());
            assert_eq!(scope.end, dates["end"].as_i64());
        }
    }

    #[test]
    fn a_question_without_a_plan_gets_the_ladder_and_examples_it_can_send_back() {
        let guide = Guide {
            needs_plan: true,
            ladder: LADDER,
            examples: examples::plans(),
        };
        let value = serde_json::to_value(guide).unwrap();
        assert_eq!(value["examples"].as_array().unwrap().len(), 8);
        let ask: Ask = serde_json::from_value(serde_json::json!({
            "question": "Where did I get stuck this month?", "plan": value["examples"][1]["plan"].clone()
        }))
        .unwrap();
        assert!(ask.plan.is_some() && ask.action == Doing::Ask);
        assert!(serde_json::from_str::<Ask>(r#"{"action":"save","key":"k"}"#).is_err());
    }
}
