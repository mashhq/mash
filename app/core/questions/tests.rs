use super::answer::{Figure, Item, Spend, StepResult, StepState};
use super::citing::{self, numbers};
use super::compose;
use super::header::{Reading, pieces};
use super::plan::Plan;
use crate::analytics::QueryScope;

/// A plan answering with `steps`, given as JSON.
fn plan(steps: &str) -> Plan {
    serde_json::from_str(&format!(
        r#"{{"interpretation":"what is counted","outcome":"answer","steps":{steps}}}"#
    ))
    .expect("a plan")
}

fn problem(plan: &Plan) -> String {
    plan.validate().unwrap_err().error.message
}

#[test]
fn every_example_passes_the_checks_compiles_and_has_a_shape_of_its_own() {
    let examples = super::examples::plans();
    assert_eq!(examples.len(), super::examples::COUNT);
    let mut shapes = Vec::new();
    for example in &examples {
        super::planner::checked(example.plan.clone(), None, &QueryScope::default(), "UTC")
            .unwrap_or_else(|problem| panic!("{}: {problem}", example.question));
        shapes.push(example.plan.shape());
    }
    shapes.sort();
    shapes.dedup();
    assert_eq!(shapes.len(), examples.len(), "examples share a shape");
}

#[test]
fn a_plan_lists_steps_cheapest_first() {
    let later = plan(
        r#"[{"id":"a","need":"notes","method":{"kind":"facts","facet":"friction","words":[]}},
           {"id":"b","need":"saved","method":{"kind":"memory","words":[]}}]"#,
    );
    assert!(problem(&later).contains("cheapest first"));
    // What is not recorded may come anywhere.
    plan(
        r#"[{"id":"gap","need":"outside work","method":{"kind":"unrecorded","what":"meetings"}},
           {"id":"b","need":"saved","method":{"kind":"memory","words":[]}}]"#,
    )
    .validate()
    .unwrap();
}

#[test]
fn a_step_reads_only_earlier_steps_of_a_kind_it_can_use() {
    for (steps, expected) in [
        (
            r#"[{"id":"g","need":"x","method":{"kind":"group_and_name","of":"missing"}}]"#,
            "not an earlier step",
        ),
        (
            r#"[{"id":"m","need":"x","method":{"kind":"measure","grain":null,"measures":["prompts"],"aggregates":[],"group_by":[],"per":null,"filters":[],"limit":5}},
               {"id":"g","need":"x","method":{"kind":"group_and_name","of":"m"}}]"#,
            "cannot read a measure step",
        ),
        (
            r#"[{"id":"Bad","need":"x","method":{"kind":"memory","words":[]}}]"#,
            "lowercase",
        ),
        (
            r#"[{"id":"r","need":"x","method":{"kind":"read_chats","chats":40}}]"#,
            "1 to 12 chats",
        ),
        (
            r#"[{"id":"s","need":"x","method":{"kind":"memory","words":["a"]}}]"#,
            "2 to 40 characters",
        ),
        (
            r#"[{"id":"a","need":"x","method":{"kind":"read_search","words":[],"focus":"x"}},
               {"id":"b","need":"x","method":{"kind":"read_chats","chats":2}}]"#,
            "reads chats with a model once",
        ),
    ] {
        let error = problem(&plan(steps));
        assert!(error.contains(expected), "{steps}: {error}");
    }
}

#[test]
fn an_outcome_agrees_with_what_the_plan_holds() {
    let parse = |json: &str| serde_json::from_str::<Plan>(json).unwrap();
    let unanswerable =
        parse(r#"{"interpretation":"a comparison","outcome":"unanswerable","steps":[]}"#);
    assert!(problem(&unanswerable).contains("say why"));
    let clarify = parse(r#"{"interpretation":"x","outcome":"clarify","steps":[]}"#);
    assert!(problem(&clarify).contains("readings to choose from"));
    let saved = parse(
        r#"{"interpretation":"x","outcome":"answer","saved":"abc","steps":[{"id":"a","need":"x","method":{"kind":"memory","words":[]}}]}"#,
    );
    assert!(problem(&saved).contains("leave steps empty"));
    let slots = parse(
        r#"{"interpretation":"x","outcome":"answer","slots":{"since":"last week"},"steps":[{"id":"a","need":"x","method":{"kind":"memory","words":[]}}]}"#,
    );
    assert!(problem(&slots).contains("YYYY-MM-DD"));
}

#[test]
fn a_plan_is_data_and_never_sql_but_a_labelled_step() {
    let refused = serde_json::from_str::<Plan>(
        r#"{"interpretation":"x","outcome":"answer","steps":[{"id":"q","need":"x","method":{"kind":"memory","words":[],"sql":"DROP TABLE x"}}]}"#,
    );
    assert!(refused.is_err());
    let unknown = plan(
        r#"[{"id":"m","need":"x","method":{"kind":"measure","grain":"tool_calls","measures":["no_such_measure"],"aggregates":[],"group_by":[],"per":null,"filters":[],"limit":5}}]"#,
    );
    assert!(super::planner::checked(unknown, None, &QueryScope::default(), "UTC").is_err());
    plan(r#"[{"id":"q","need":"x","method":{"kind":"sql","sql":"SELECT count(*) FROM chats"}}]"#)
        .validate()
        .unwrap();
}

#[test]
fn a_shape_leaves_out_wording_slots_and_step_names() {
    let first = plan(
        r#"[{"id":"friction","need":"snags","method":{"kind":"facts","facet":"friction","words":[]}},
           {"id":"kinds","need":"kinds","method":{"kind":"group_and_name","of":"friction"}}]"#,
    );
    let mut renamed = plan(
        r#"[{"id":"f","need":"what held me up","method":{"kind":"facts","facet":"friction","words":[]}},
           {"id":"g","need":"grouped","method":{"kind":"group_and_name","of":"f"}}]"#,
    );
    renamed.slots.since = Some("2026-11-01".into());
    renamed.interpretation = "other words".into();
    assert_eq!(first.shape(), renamed.shape());
    // A changed grouping or measure is another method.
    let other = plan(
        r#"[{"id":"friction","need":"snags","method":{"kind":"tally","facet":"friction","words":[]}}]"#,
    );
    assert_ne!(first.shape(), other.shape());
}

#[test]
fn numbers_in_words_are_names() {
    assert_eq!(
        numbers("Tests took 41.5 minutes (f3) over 1,204 runs in e12"),
        ["41.5", "1,204"]
    );
    assert_eq!(numbers("v4 and md5 are names; 7 is not"), ["7"]);
}

fn step(id: &str, method: &str, rung: u8, items: Vec<Item>, figures: Vec<Figure>) -> StepResult {
    let mut result = super::steps::begun(&super::plan::Step {
        id: id.into(),
        need: "x".into(),
        proxy: None,
        method: super::plan::Method::Memory { words: Vec::new() },
    });
    result.method = method.into();
    result.rung = rung;
    result.items = items;
    result.figures = figures;
    result
}

fn item(handle: &str, kind: &str, text: &str, message: &str) -> Item {
    Item {
        handle: handle.into(),
        kind: kind.into(),
        text: text.into(),
        source_id: "s".into(),
        chat_id: Some(format!("chat-{message}")),
        message_id: Some(message.into()),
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

fn draft(json: &str) -> citing::Draft {
    serde_json::from_str(json).expect("a draft")
}

#[test]
fn an_answer_cites_what_exists_and_takes_numbers_from_figures() {
    let steps = vec![step(
        "f",
        "facts",
        1,
        vec![item("e1", "friction", "CI failed on the lockfile", "m1")],
        vec![figure("f1", 41.46)],
    )];
    let (parts, _) = citing::check(
        draft(r#"{"parts":[{"text":"Tests took 41.5 minutes; CI stalled on the lockfile.","cites":["e1"],"figures":["f1"]}],"unrecorded":[]}"#),
        "q",
        &steps,
    )
    .unwrap();
    assert_eq!(parts[0].citations[0].message_id.as_deref(), Some("m1"));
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
        let error = citing::check(draft(json), "q", &steps).unwrap_err();
        assert!(error.contains(expected), "{json}: {error}");
    }
}

#[test]
fn a_claim_is_cited_by_the_messages_it_was_extracted_from() {
    let mut claim = item("e3", "claim", "The lockfile drifted twice", "m1");
    claim.cites = vec!["e1".into(), "e2".into()];
    let steps = vec![
        step(
            "f",
            "facts",
            1,
            vec![
                item("e1", "friction", "lockfile stale", "m1"),
                item("e2", "friction", "lockfile drifted", "m2"),
            ],
            Vec::new(),
        ),
        step("c", "extract", 3, vec![claim], Vec::new()),
    ];
    let (parts, _) = citing::check(
        draft(r#"{"parts":[{"text":"The lockfile drifted.","cites":["e3"],"figures":[]}],"unrecorded":[]}"#),
        "q",
        &steps,
    )
    .unwrap();
    let messages: Vec<_> = parts[0]
        .citations
        .iter()
        .filter_map(|c| c.message_id.as_deref())
        .collect();
    assert_eq!(messages, ["m1", "m2"]);
    assert_eq!(parts[0].rung, 3);
    // With claims, the reduce reads the claims and the counts alone.
    let evidence = serde_json::to_string(&compose::evidence("q", &steps, &[])).unwrap();
    assert!(evidence.contains("e3") && !evidence.contains("lockfile stale"));
}

/// The pilot's failure: a reply citing steps by name. A step with a few
/// items or figures stands for them; one with more is refused naming its
/// handles, and the correction lists every handle the reply may use.
#[test]
fn a_step_cited_by_name_stands_for_its_few_handles_and_otherwise_is_corrected() {
    let many: Vec<Item> = (1..=5)
        .map(|n| item(&format!("e{n}"), "friction", "CI failed", &format!("m{n}")))
        .collect();
    let steps = vec![
        step(
            "prompts",
            "measure",
            1,
            Vec::new(),
            vec![figure("f1", 12.0)],
        ),
        step(
            "saved",
            "memory",
            0,
            vec![item("e9", "memory", "Use PostgreSQL", "m9")],
            Vec::new(),
        ),
        step("friction", "facts", 1, many, Vec::new()),
        step("found", "read_chats", 4, Vec::new(), Vec::new()),
    ];
    let (parts, _) = citing::check(
        draft(r#"{"parts":[{"text":"You wrote 12 prompts.","cites":["prompts"],"figures":[]},{"text":"You chose PostgreSQL.","cites":["saved"],"figures":[]}],"unrecorded":[]}"#),
        "q",
        &steps,
    )
    .unwrap();
    assert_eq!(parts[0].figures, ["f1"]);
    assert_eq!(parts[1].citations[0].message_id.as_deref(), Some("m9"));
    let error = citing::check(
        draft(r#"{"parts":[{"text":"CI kept failing.","cites":["friction"],"figures":[]},{"text":"Nothing was read.","cites":["found"],"figures":[]}],"unrecorded":[]}"#),
        "q",
        &steps,
    )
    .unwrap_err();
    assert!(
        error.contains("friction is a step, not a handle; cite its handles (e1, e2, e3, e4, e5)"),
        "{error}"
    );
    assert!(
        error.contains("found is a step, not a handle; it found nothing"),
        "{error}"
    );
    assert!(
        error.contains("Items: e9, e1, e2, e3, e4, e5. Figures: f1."),
        "{error}"
    );
    // The reduce is shown steps by a name that is plainly not a handle.
    let evidence = serde_json::to_string(&compose::evidence("q", &steps, &[])).unwrap();
    assert!(evidence.contains(r#""step":"prompts""#) && !evidence.contains(r#""id":"#));
}

/// When the evidence holds nothing, the answer says so in `unrecorded`, and
/// when no step found anything no model is asked.
#[test]
fn an_answer_may_be_only_what_is_missing_and_nothing_found_asks_no_model() {
    let steps = vec![step("found", "read_chats", 4, Vec::new(), Vec::new())];
    let (parts, unrecorded) = citing::check(
        draft(r#"{"parts":[],"unrecorded":["No chat mentions the decoy."]}"#),
        "q",
        &steps,
    )
    .unwrap();
    assert!(parts.is_empty() && unrecorded.len() == 1);
    let error = citing::check(draft(r#"{"parts":[],"unrecorded":[]}"#), "q", &steps).unwrap_err();
    assert!(error.contains("at least one part"), "{error}");
    assert!(!compose::citable(&steps));
    assert!(compose::citable(&[step(
        "m",
        "measure",
        1,
        Vec::new(),
        vec![figure("f1", 1.0)]
    )]));
}

/// A claim read from chat lines that no step keeps (reading chats keeps the
/// claims, not the lines) is cited by its own place, not dropped.
#[test]
fn a_claim_from_lines_no_step_keeps_cites_its_own_message() {
    let mut claim = item("e40", "claim", "MongoDB was rejected", "m7");
    claim.cites = vec!["e12".into()];
    let steps = vec![step("read", "read_chats", 4, vec![claim], Vec::new())];
    let (parts, _) = citing::check(
        draft(r#"{"parts":[{"text":"You rejected MongoDB.","cites":["e40"],"figures":[]}],"unrecorded":[]}"#),
        "q",
        &steps,
    )
    .unwrap();
    assert_eq!(parts[0].citations[0].message_id.as_deref(), Some("m7"));
    let error = citing::check(
        draft(r#"{"parts":[{"text":"Nothing.","cites":[],"figures":[]}],"unrecorded":[]}"#),
        "q",
        &steps,
    )
    .unwrap_err();
    assert!(
        error.contains("cite at least one") && error.contains("Items: e40."),
        "{error}"
    );
}

/// Extract reads references (a key and the message naming it), so a plan
/// that extracts from them passes.
#[test]
fn extract_may_read_references() {
    plan(
        r#"[{"id":"refs","need":"repositories named","method":{"kind":"references","reference":null,"words":[]}},
           {"id":"claims","need":"what they show","method":{"kind":"extract","of":["refs"],"focus":"the stacks used"}}]"#,
    )
    .validate()
    .unwrap();
}

#[test]
fn pieces_name_each_rung_flag_proxies_and_never_give_shares_from_search() {
    let mut measured = step(
        "test_time",
        "measure",
        1,
        Vec::new(),
        vec![figure("f1", 3.0)],
    );
    measured.proxy = Some("test programs".into());
    let lines = pieces(&[measured], Reading::Written);
    assert_eq!(lines[0].label, "Counted from history");
    assert!(lines[0].proxy);
    assert_eq!(lines[1].label, "Worded by a model from the evidence above");
    let mut search = step(
        "found",
        "read_search",
        4,
        vec![item("e1", "claim", "x", "m1")],
        Vec::new(),
    );
    search.search = Some(super::answer::SearchReport {
        candidates: 230,
        tested: 140,
        relevant: 18,
        relevant_chats: 11,
        read: 18,
        stopped: "budget".into(),
        tests: Vec::new(),
    });
    let lines = pieces(&[search], Reading::Written);
    assert_eq!(
        lines[0].label,
        "Read raw chats: 18 of 230 chapters; found in at least 11 chats"
    );
    let waiting = {
        let mut waiting = step("found", "read_search", 4, Vec::new(), Vec::new());
        waiting.state = StepState::Waiting;
        waiting
    };
    assert_eq!(
        pieces(&[waiting], Reading::Pending)[0].label,
        "Reading chats waits for your approval"
    );
}

#[test]
fn the_header_reads_as_text_for_mashy_and_agents() {
    let examples = super::examples::plans();
    let plan = examples[0].plan.clone();
    let spend = Spend {
        input_tokens: 4_200,
        output_tokens: 380,
        cost_usd: Some(0.004),
        requests: 2,
        plan_corrected: false,
        over_estimate: false,
    };
    let header = super::header::header(
        &plan,
        &[step("t", "measure", 1, Vec::new(), Vec::new())],
        Reading::Written,
        &[],
        &spend,
        None,
    );
    assert_eq!(
        header.cost.as_deref(),
        Some("2 model requests, 4,580 tokens, under one cent")
    );
}

#[test]
fn the_plan_schema_is_strict() {
    let schema = crate::model::schema::strict_for::<Plan>();
    let text = serde_json::to_string(&schema).unwrap();
    assert!(text.contains("\"additionalProperties\":false"));
    assert!(!text.contains("oneOf"));
}

#[test]
fn every_fixed_statement_passes_the_service_validator() {
    for (sql, parameters) in super::statements::all() {
        let names: Vec<String> = parameters.keys().cloned().collect();
        crate::analytics::sql::check(&sql, &names)
            .unwrap_or_else(|error| panic!("{sql}: {}", error.error.message));
    }
}
