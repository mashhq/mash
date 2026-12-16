//! Example plans for the kinds of question the ladder answers, one per
//! shape (a test keeps them distinct), shown to a planning model and to
//! agents, and checked by tests.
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
        r#"{"interpretation":"Time tool calls spent running test programs last week, beside all busy time","outcome":"answer",
          "slots":{"since":"2026-12-07","until":"2026-12-13"},
          "steps":[
          {"id":"test_time","need":"time spent running test commands","proxy":"time tool calls ran test programs (cargo, pytest, npm, go, just) stands in for time spent on tests; builds run by the same programs are included","method":{"kind":"measure","grain":"tool_calls","measures":[],"aggregates":[{"op":"sum","field":"duration_ms","alias":"test_ms"},{"op":"count","field":null,"alias":"test_runs"}],"group_by":["program"],"per":null,"filters":[{"field":"program","values":["cargo","pytest","npm","go","just","pnpm","vitest"]}],"limit":10}},
          {"id":"busy","need":"all busy agent time in the week, for scale","proxy":"time when tools were running stands in for agent time","method":{"kind":"measure","grain":null,"measures":["busy_minutes"],"aggregates":[],"group_by":[],"per":null,"filters":[],"limit":1}}
        ],
        "alternatives":[{"interpretation":"Active time in chats whose notes say they were about tests","steps":[
          {"id":"testing","need":"chats about tests","method":{"kind":"facts","facet":"topic","value":null,"words":["test"],"chats_from":null}},
          {"id":"time","need":"their active time","method":{"kind":"measure","grain":null,"measures":["active_minutes"],"aggregates":[],"group_by":[],"per":null,"filters":[],"limit":1}}]}],
        "subqueries":[]}"#,
    ),
    (
        "Where did I get stuck this month?",
        r#"{"interpretation":"Friction moments noted in this month's chats, grouped into the kinds that recur","outcome":"answer","steps":[
          {"id":"friction","need":"moments the work stalled, each citing a message","method":{"kind":"facts","facet":"friction","value":null,"words":[],"chats_from":null}},
          {"id":"kinds","need":"the kinds of snag that recur","method":{"kind":"group_and_name","of":"friction"}},
          {"id":"claims","need":"what each kind of snag was","method":{"kind":"extract","of":["friction","kinds"],"focus":"what held the work up, and what ended it"}}
        ]}"#,
    ),
    (
        "What tech stacks do I lean towards?",
        r#"{"interpretation":"Technology choices counted by how many chats made them, with the programs most run, and what the largest show","outcome":"answer","steps":[
          {"id":"saved","need":"technology preferences already saved","method":{"kind":"memory","words":["prefer","use","stack","library","framework"]}},
          {"id":"chosen","need":"technologies chosen, by how many chats","method":{"kind":"tally","facet":"choice","value":"technology","words":[]}},
          {"id":"programs","need":"programs the agents ran most","proxy":"programs run stand in for the stack in use","method":{"kind":"measure","grain":"tool_calls","measures":["shell_runs"],"aggregates":[],"group_by":["program"],"per":null,"filters":[],"limit":15}},
          {"id":"claims","need":"what the largest choices show","method":{"kind":"extract","of":["saved","chosen"],"focus":"which technologies the person chose and why"}}
        ]}"#,
    ),
    (
        "What are my design language tendencies for this project?",
        r#"{"interpretation":"Design choices made in this project, counted by subject, with the chapter notes behind the largest","outcome":"answer","steps":[
          {"id":"saved","need":"design decisions already saved","method":{"kind":"memory","words":["design","colour","color","font","layout","style","theme"]}},
          {"id":"chosen","need":"design choices, by how many chats","method":{"kind":"tally","facet":"choice","value":"design","words":[]}},
          {"id":"noted","need":"design choices noted in chapters","method":{"kind":"notes","note":"choice","words":["design","colour","color","font","layout","spacing","icon","dark"],"chats_from":null}},
          {"id":"kinds","need":"design choices made again and again","method":{"kind":"group_and_name","of":"noted"}},
          {"id":"claims","need":"the tendencies the choices show","method":{"kind":"extract","of":["saved","chosen","kinds"],"focus":"the design rules the person keeps to"}}
        ]}"#,
    ),
    (
        "What steps do I typically go through before a public release?",
        r#"{"interpretation":"What chapters of release chats did, in order, before the release itself","outcome":"answer","steps":[
          {"id":"releases","need":"chats where a release was prepared","method":{"kind":"notes","note":null,"words":["release","publish","tag","version bump"],"chats_from":null}},
          {"id":"process","need":"release process choices already made","method":{"kind":"facts","facet":"choice","value":"process","words":["release","publish","tag","changelog"],"chats_from":null}},
          {"id":"chapters","need":"everything noted in those chats, in order","method":{"kind":"notes","note":"sentence","words":[],"chats_from":"releases"}},
          {"id":"order","need":"the steps that recur before the release","method":{"kind":"sequence","of":"chapters","anchor":["release","publish"]}},
          {"id":"claims","need":"the usual steps, in order","method":{"kind":"extract","of":["process","order"],"focus":"the steps taken before a release, in order"}}
        ]}"#,
    ),
    (
        "When did I decide to drop the old sync protocol, and why?",
        r#"{"interpretation":"The chapters where dropping the old sync protocol was discussed, read for the decision and its reasons","outcome":"answer","steps":[
          {"id":"saved","need":"the decision if it was saved","method":{"kind":"memory","words":["sync","protocol"]}},
          {"id":"found","need":"the discussion itself","method":{"kind":"read_search","words":["sync","protocol","drop","remove"],"facets":["choice"],"chats_from":null,"focus":"the decision to drop the old sync protocol and its reasons","sample":false}}
        ],"subqueries":["remove the old sync protocol","why we dropped sync v1"]}"#,
    ),
    (
        "How often do I ask an agent to revert its change?",
        r#"{"interpretation":"The share of chats in which the person asked for a change to be reverted","outcome":"clarify","steps":[
          {"id":"reverts","need":"reverts in stored notes","method":{"kind":"facts","facet":"friction","value":null,"words":["revert","undo","roll back"],"chats_from":null}}
        ],"alternatives":[
          {"interpretation":"Count reverts in the chats that have notes","steps":[{"id":"reverts","need":"reverts in stored notes","method":{"kind":"facts","facet":"friction","value":null,"words":["revert","undo","roll back"],"chats_from":null}}]},
          {"interpretation":"Test a random sample of all chats, including those without notes","steps":[{"id":"sampled","need":"a share with its interval","method":{"kind":"read_search","words":[],"facets":[],"chats_from":null,"focus":"the person asking for a change to be reverted","sample":true}}]}
        ]}"#,
    ),
    (
        "Am I a better programmer than my colleagues?",
        r#"{"interpretation":"A comparison of the person with other people","outcome":"unanswerable","steps":[],
          "reason":"Mash records only this person's own chats, and never scores or compares people.",
          "nearest":["Where did I get stuck this month?","What tech stacks do I lean towards?","How much agent time went to tests last week?"]}"#,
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
