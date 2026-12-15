//! `ask_history`: a free-form question about the person's history, answered
//! by the cheapest method that can. The agent writes the plan, a typed list
//! of steps from a fixed set of lookups; Mash checks it, runs the steps
//! (saved memory, lookups and measures over the analytical views, grouping
//! and ordered steps in the Insights runtime) and returns what each found,
//! cited, with how it was made and what it covers. The agent reads the
//! findings and writes the answer. Reading chats themselves waits for the
//! person's yes to an estimate. The same typed core answers report
//! sections and Mashy.
use crate::{Mash, Operation};
use mash_app::core::questions::{Request, examples};
use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};
use serde::Serialize;

/// What an agent is told when it asks without a plan.
#[derive(Serialize)]
struct Guide {
    needs_plan: bool,
    ladder: &'static str,
    examples: Vec<examples::Example>,
}

const LADDER: &str = "Split the question into the evidence it needs and get each piece from the cheapest rung that can supply it, steps listed cheapest first. \
0 memory {words}: saved decisions, preferences and notes. \
1 measure {grain, measures, aggregates, group_by, per, filters, limit}: numbers from the analytics builder catalogue (describe_analytics_builder); facts {facet goal|outcome|friction|choice|topic, value, words, chats_from}: claims stored annotations make, each citing a message (a choice's value is design, technology or process); notes {note sentence|friction|choice, words, chats_from}: chapter notes; summaries {words, chats_from}; topics {words}: topics and how many chats each covers. \
2 group {of}: similar phrases an earlier step found, grouped; sequence {of, anchor}: steps that recur in order across those chats before whatever matches the anchor words. \
3 read {of}: you read what earlier steps found and write the answer. \
4 read_chats {chats_from, chats}: chats' own lines; first returns an estimate: show it to the person and send its token back as approved only after they agree. \
5 unrecorded {what}: something history does not record. \
Words match rows containing any of them; leave words empty for every row. Say in proxy when a measure stands in for what was asked.";

#[tool_router(router = ask_router, vis = "pub(crate)")]
impl Mash {
    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Answer a free-form question about the person's history (tendencies, habits, where they got stuck, how time went) by a plan of typed steps, cheapest first: saved memory, measures and lookups over stored annotations and chapter notes, grouping and ordered steps, then your own reading. Call it first with just the question to get the ladder and example plans; then send question, scope (start and end in epoch ms, projects, agents) and plan. Mash checks the plan, runs each step and returns per step its items (each with a handle, text and the message it cites), figures (numbers from queries, each with a handle), groups and patterns, plus `how` (how each rung was made), `coverage` (how many of the scope's chats have notes) and what is unrecorded. Write the answer yourself from those: take numbers only from figures, cite messages for every claim about the person, say when a step measured a proxy and what the coverage leaves out. A read_chats step first returns `pending`, an estimate: show it to the person and repeat the call with approved set to its token only if they agree. Answer about the person's tendencies only when asked; never score or compare people."
    )]
    async fn ask_history(&self, Parameters(input): Parameters<Request>) -> CallToolResult {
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
        self.execute(Operation::Question(Box::new(input))).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_without_a_plan_gets_the_ladder_and_examples() {
        let request: Request =
            serde_json::from_str(r#"{"question":"Where did I get stuck this month?"}"#).unwrap();
        assert!(request.plan.is_none());
        let guide = Guide {
            needs_plan: true,
            ladder: LADDER,
            examples: examples::plans(),
        };
        let value = serde_json::to_value(guide).unwrap();
        assert_eq!(value["examples"].as_array().unwrap().len(), 5);
        // An example plan is a plan the tool takes back.
        let plan = value["examples"][1]["plan"].clone();
        let request: Request = serde_json::from_value(serde_json::json!({
            "question": "Where did I get stuck this month?", "plan": plan
        }))
        .unwrap();
        assert!(request.plan.is_some());
    }
}
