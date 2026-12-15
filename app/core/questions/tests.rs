use super::answer::{Figure, Item, StepResult, StepState};
use super::compose::{self, numbers};
use super::plan::{Method, Plan};
use crate::analytics::QueryScope;

fn plan(json: &str) -> Plan {
    serde_json::from_str(json).expect("a plan")
}

#[test]
fn every_example_plan_passes_the_checks_and_its_measures_compile() {
    let examples = super::examples::plans();
    assert_eq!(examples.len(), super::examples::COUNT);
    for example in examples {
        super::planner::checked(example.plan.clone(), None, &QueryScope::default(), "UTC")
            .unwrap_or_else(|problem| panic!("{}: {problem}", example.question));
    }
}

#[test]
fn a_plan_lists_steps_cheapest_first() {
    let later = plan(
        r#"{"steps":[
        {"id":"a","need":"notes","method":{"kind":"facts","facet":"friction","words":[]}},
        {"id":"b","need":"saved","method":{"kind":"memory","words":[]}}]}"#,
    );
    let error = later.validate().unwrap_err().error.message;
    assert!(error.contains("cheapest first"), "{error}");
    // What is not recorded may come anywhere.
    plan(
        r#"{"steps":[
        {"id":"gap","need":"outside work","method":{"kind":"unrecorded","what":"meetings"}},
        {"id":"b","need":"saved","method":{"kind":"memory","words":[]}}]}"#,
    )
    .validate()
    .unwrap();
}

#[test]
fn a_step_reads_only_earlier_steps_of_a_kind_it_can_use() {
    for (json, expected) in [
        (
            r#"{"steps":[{"id":"g","need":"x","method":{"kind":"group","of":"missing"}}]}"#,
            "not an earlier step",
        ),
        (
            r#"{"steps":[
            {"id":"m","need":"x","method":{"kind":"measure","grain":null,"measures":["prompts"],"aggregates":[],"group_by":[],"per":null,"filters":[],"limit":5}},
            {"id":"g","need":"x","method":{"kind":"group","of":"m"}}]}"#,
            "cannot read a measure step",
        ),
        (
            r#"{"steps":[{"id":"Bad","need":"x","method":{"kind":"memory","words":[]}}]}"#,
            "lowercase",
        ),
        (
            r#"{"steps":[{"id":"r","need":"x","method":{"kind":"read_chats","chats":40}}]}"#,
            "1 to 12 chats",
        ),
        (
            r#"{"steps":[{"id":"s","need":"x","method":{"kind":"memory","words":["a"]}}]}"#,
            "2 to 40 characters",
        ),
    ] {
        let error = plan(json).validate().unwrap_err().error.message;
        assert!(error.contains(expected), "{json}: {error}");
    }
}

#[test]
fn a_plan_is_data_and_never_sql() {
    // Unknown fields, such as a statement, are refused when read.
    let refused = serde_json::from_str::<Plan>(
        r#"{"steps":[{"id":"q","need":"x","method":{"kind":"memory","words":[],"sql":"DROP TABLE x"}}]}"#,
    );
    assert!(refused.is_err());
    // A measure's names must be names, and must compile against the catalogue.
    let unknown = plan(
        r#"{"steps":[{"id":"m","need":"x","method":{"kind":"measure","grain":"tool_calls","measures":["no_such_measure"],"aggregates":[],"group_by":[],"per":null,"filters":[],"limit":5}}]}"#,
    );
    assert!(super::planner::checked(unknown, None, &QueryScope::default(), "UTC").is_err());
}

#[test]
fn numbers_in_words_are_names() {
    assert_eq!(
        numbers("Tests took 41.5 minutes (f3) over 1,204 runs in e12"),
        ["41.5", "1,204"]
    );
    assert_eq!(numbers("v4 and md5 are names; 7 is not"), ["7"]);
}

fn step(id: &str, rung: u8, items: Vec<Item>, figures: Vec<Figure>) -> StepResult {
    StepResult {
        id: id.into(),
        method: "facts".into(),
        rung,
        state: StepState::Done,
        reason: None,
        proxy: None,
        items,
        figures,
        groups: Vec::new(),
        patterns: Vec::new(),
        truncated: false,
        chats: 1,
        elapsed_ms: 0,
        input_tokens: 0,
        output_tokens: 0,
    }
}

fn item(handle: &str, text: &str) -> Item {
    Item {
        handle: handle.into(),
        kind: "friction".into(),
        text: text.into(),
        source_id: "s".into(),
        chat_id: Some("c".into()),
        message_id: Some("m".into()),
        node: Some("n".into()),
        ..super::lookups::blank()
    }
}

fn figure(handle: &str, value: f64) -> Figure {
    Figure {
        handle: handle.into(),
        label: "test_ms".into(),
        value,
        unit: "ms".into(),
    }
}

fn draft(json: &str) -> compose::Draft {
    serde_json::from_str(json).expect("a draft")
}

#[test]
fn an_answer_cites_what_exists_and_takes_numbers_from_figures() {
    let steps = vec![step(
        "f",
        1,
        vec![item("e1", "CI failed on the lockfile")],
        vec![figure("f1", 41.46)],
    )];
    let (parts, _) = compose::check(
        draft(r#"{"parts":[{"text":"Tests took 41.5 minutes; CI stalled on the lockfile.","cites":["e1"],"figures":["f1"]}],"unrecorded":[]}"#),
        "q",
        &steps,
    )
    .unwrap();
    assert_eq!(parts[0].citations[0].message_id.as_deref(), Some("m"));
    assert_eq!(parts[0].citations[0].node.as_deref(), Some("n"));
    assert_eq!(parts[0].rung, 1);
    for (json, expected) in [
        (
            r#"{"parts":[{"text":"About 50 minutes.","cites":[],"figures":["f1"]}],"unrecorded":[]}"#,
            "50 is not the value",
        ),
        (
            r#"{"parts":[{"text":"Stuck.","cites":["e9"],"figures":[]}],"unrecorded":[]}"#,
            "e9 is no item",
        ),
        (
            r#"{"parts":[{"text":"Stuck.","cites":[],"figures":[]}],"unrecorded":[]}"#,
            "cite at least one",
        ),
    ] {
        let error = compose::check(draft(json), "q", &steps).unwrap_err();
        assert!(error.contains(expected), "{json}: {error}");
    }
    // A number the person asked about, or a cited message says, may be repeated.
    compose::check(
        draft(r#"{"parts":[{"text":"In the 7 days you asked about, CI failed.","cites":["e1"],"figures":[]}],"unrecorded":[]}"#),
        "What happened in the last 7 days?",
        &steps,
    )
    .unwrap();
}

#[test]
fn how_names_each_rung_and_flags_proxies() {
    let examples = super::examples::plans();
    let tests = &examples[0].plan;
    let mut measured = step("test_time", 1, Vec::new(), vec![figure("f1", 3.0)]);
    measured.method = "measure".into();
    measured.proxy = Some("test programs".into());
    let lines = super::how::lines(tests, &[measured], super::how::Reading::Written);
    assert_eq!(lines[0].label, "Counted from history");
    assert!(lines[0].proxy);
    assert_eq!(lines[1].label, "Worded by a model from the evidence above");
    let stuck = &examples[1].plan;
    let lines = super::how::lines(
        stuck,
        &[
            step(
                "friction",
                1,
                vec![item("e1", "x"), item("e2", "y")],
                Vec::new(),
            ),
            {
                let mut read = step("reading", 3, Vec::new(), Vec::new());
                read.method = "read".into();
                read
            },
        ],
        super::how::Reading::Written,
    );
    assert_eq!(lines[0].label, "From notes a model wrote earlier of 1 chat");
    assert_eq!(lines[1].label, "A model's reading of 2 notes");
    let pending = super::how::lines(
        stuck,
        &[step("friction", 1, vec![item("e1", "x")], Vec::new()), {
            let mut read = step("reading", 3, Vec::new(), Vec::new());
            read.method = "read".into();
            read
        }],
        super::how::Reading::Pending,
    );
    assert_eq!(
        pending[1].label,
        "A model will read 1 note once you approve"
    );
    let yours = super::how::lines(
        stuck,
        &[step("friction", 1, vec![item("e1", "x")], Vec::new())],
        super::how::Reading::Caller,
    );
    assert!(yours.iter().all(|line| !line.label.contains("Worded")));
}

#[test]
fn the_plan_schema_is_strict() {
    let schema = crate::model::schema::strict_for::<Plan>();
    let text = serde_json::to_string(&schema).unwrap();
    assert!(text.contains("\"additionalProperties\":false"));
    assert!(!text.contains("oneOf"));
    // Every method the ladder offers is in it.
    for name in [
        "memory",
        "measure",
        "facts",
        "notes",
        "summaries",
        "topics",
        "group",
        "sequence",
        "read",
        "read_chats",
        "unrecorded",
    ] {
        assert!(text.contains(&format!("\"{name}\"")), "{name}");
    }
    let _ = Method::Topics { words: Vec::new() }.rung();
}

#[test]
fn every_fixed_statement_passes_the_service_validator() {
    for (sql, parameters) in super::statements::all() {
        let names: Vec<String> = parameters.keys().cloned().collect();
        crate::analytics::sql::check(&sql, &names)
            .unwrap_or_else(|error| panic!("{sql}: {}", error.error.message));
    }
}
