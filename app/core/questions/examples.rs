//! Example plans for the kinds of question the ladder answers, shown to a
//! planning model and to agents, and checked by tests.
use super::plan::Plan;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Example {
    pub question: &'static str,
    pub plan: Plan,
}

const EXAMPLES: &[(&str, &str)] = &[
    (
        "How much agent time went to tests last week?",
        r#"{"steps":[
          {"id":"test_time","need":"time spent running test commands","proxy":"time tool calls ran test programs (cargo, pytest, npm, go, just) stands in for time spent on tests; builds run by the same programs are included","method":{"kind":"measure","grain":"tool_calls","measures":[],"aggregates":[{"op":"sum","field":"duration_ms","alias":"test_ms"},{"op":"count","field":null,"alias":"test_runs"}],"group_by":["program"],"per":null,"filters":[{"field":"program","values":["cargo","pytest","npm","go","just","pnpm","vitest"]}],"limit":10}},
          {"id":"busy","need":"all busy agent time in the week, for scale","proxy":null,"method":{"kind":"measure","grain":null,"measures":["busy_minutes"],"aggregates":[],"group_by":[],"per":null,"filters":[],"limit":1}}
        ]}"#,
    ),
    (
        "Where did I get stuck this month?",
        r#"{"steps":[
          {"id":"friction","need":"moments the work stalled, each citing a message","proxy":null,"method":{"kind":"facts","facet":"friction","value":null,"words":[],"chats_from":null}},
          {"id":"themes","need":"the kinds of snag that recur","proxy":null,"method":{"kind":"group","of":"friction"}},
          {"id":"reading","need":"what the recurring snags have in common","proxy":null,"method":{"kind":"read","of":["friction","themes"]}}
        ]}"#,
    ),
    (
        "What tech stacks do I lean towards?",
        r#"{"steps":[
          {"id":"saved","need":"technology preferences already saved","proxy":null,"method":{"kind":"memory","words":["prefer","use","stack","library","framework"]}},
          {"id":"choices","need":"technology choices the person made, each citing a message","proxy":null,"method":{"kind":"facts","facet":"choice","value":"technology","words":[],"chats_from":null}},
          {"id":"kinds","need":"the technologies chosen again and again","proxy":null,"method":{"kind":"group","of":"choices"}},
          {"id":"reading","need":"which leanings the choices show","proxy":null,"method":{"kind":"read","of":["saved","choices","kinds"]}}
        ]}"#,
    ),
    (
        "What are my design language tendencies for this project?",
        r#"{"steps":[
          {"id":"saved","need":"design decisions already saved","proxy":null,"method":{"kind":"memory","words":["design","colour","color","font","layout","style","theme"]}},
          {"id":"choices","need":"design choices the person made in this project","proxy":null,"method":{"kind":"facts","facet":"choice","value":"design","words":[],"chats_from":null}},
          {"id":"notes","need":"design choices noted in chapters","proxy":null,"method":{"kind":"notes","note":"choice","words":["design","colour","color","font","layout","spacing","icon","dark"],"chats_from":null}},
          {"id":"kinds","need":"design choices made again and again","proxy":null,"method":{"kind":"group","of":"choices"}},
          {"id":"reading","need":"the tendencies the choices show","proxy":null,"method":{"kind":"read","of":["saved","choices","notes","kinds"]}}
        ]}"#,
    ),
    (
        "What steps do I typically go through before a public release?",
        r#"{"steps":[
          {"id":"releases","need":"chats where a release was prepared","proxy":null,"method":{"kind":"notes","note":null,"words":["release","publish","tag","version bump"],"chats_from":null}},
          {"id":"process","need":"release process choices already made","proxy":null,"method":{"kind":"facts","facet":"choice","value":"process","words":["release","publish","tag","changelog"],"chats_from":null}},
          {"id":"chapters","need":"everything noted in those chats, in order","proxy":null,"method":{"kind":"notes","note":"sentence","words":[],"chats_from":"releases"}},
          {"id":"order","need":"the steps that recur before the release","proxy":null,"method":{"kind":"sequence","of":"chapters","anchor":["release","publish"]}},
          {"id":"reading","need":"the usual steps, in order","proxy":null,"method":{"kind":"read","of":["process","order","chapters"]}}
        ]}"#,
    ),
];

/// The example plans.
pub fn plans() -> Vec<Example> {
    EXAMPLES
        .iter()
        .filter_map(|(question, plan)| {
            Some(Example {
                question,
                plan: serde_json::from_str(plan).ok()?,
            })
        })
        .collect()
}

#[cfg(test)]
pub(super) const COUNT: usize = EXAMPLES.len();
