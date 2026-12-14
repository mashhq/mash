//! Shared topic, area and automation validation used by report sections.
use serde_json::{Value, json};
const FIXTURE: &str = include_str!("../../../../../app/core/insights/reflection_fixture.json");
fn draft() -> Value {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut writeup = fixture["result"]["writeup"].clone();
    let assignments: Vec<Value> = fixture["result"]["context"]["chats"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(index, chat)| {
            let topics = writeup["topics"].as_array().unwrap().iter().enumerate();
            let mut row = vec![json!(index + 1)];
            row.extend(
                topics
                    .filter(|(_, topic)| topic["chats"].as_array().unwrap().contains(&chat["ref"]))
                    .map(|(number, _)| json!(number + 1)),
            );
            Value::Array(row)
        })
        .collect();
    let fields = writeup.as_object_mut().unwrap();
    for claimed in [
        "kind",
        "format_version",
        "period",
        "source_revision",
        "generated_by",
        "generated_at",
    ] {
        fields.remove(claimed);
    }
    for topic in fields["topics"].as_array_mut().unwrap() {
        let topic = topic.as_object_mut().unwrap();
        topic.remove("chats");
        topic.remove("share");
    }
    fields.insert("assignments".into(), Value::Array(assignments));
    // The areas' chats as taggings of the numbered chats.
    let chats = fixture["result"]["context"]["chats"].as_array().unwrap();
    let areas = fields.remove("areas").unwrap();
    let taggings: Vec<Value> = chats
        .iter()
        .enumerate()
        .filter_map(|(index, chat)| {
            let names: Vec<Value> = areas
                .as_array()
                .unwrap()
                .iter()
                .filter(|area| area["chats"].as_array().unwrap().contains(&chat["ref"]))
                .map(|area| area["area"].clone())
                .collect();
            (!names.is_empty()).then(|| {
                let mut row = vec![json!(index + 1)];
                row.extend(names);
                Value::Array(row)
            })
        })
        .collect();
    fields.insert("areas".into(), Value::Array(taggings));
    writeup
}

fn fixture_context() -> mash_app::core::insights::reflection::Context {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    serde_json::from_value(fixture["result"]["context"].clone()).unwrap()
}

#[test]
fn assignments_name_only_numbered_chats_and_written_topics() {
    let context = fixture_context();
    let with = |assignments: Value| {
        let mut reply = draft();
        reply["assignments"] = assignments;
        super::topics::topics(
            serde_json::from_value(reply["topics"].clone()).unwrap(),
            &serde_json::from_value::<Vec<super::topics::Assignment>>(reply["assignments"].clone())
                .unwrap(),
            &context,
        )
    };
    assert!(with(json!([[1, 1, 3], [2, 2, 3]])).is_ok());
    // The same chat may be named in two items, in at most two topics.
    assert!(with(json!([[1, 1], [1, 3], [2, 2, 3]])).is_ok());
    let problems = with(json!([
        [1, 1, 3],
        [2, 2, 3],
        [99, 1],
        [1, 9],
        [2, 1],
        [],
        [1]
    ]))
    .unwrap_err();
    assert_eq!(
        problems,
        "assignments[2]: 99 is not the n of a chats[] item.\n\
         assignments[3]: topic 9 is not one of the 3 topics, numbered from 1.\n\
         assignments[4]: chat 2 is in more than two topics.\n\
         assignments[5]: must be [n, topic] or [n, topic, topic].\n\
         assignments[6]: must be [n, topic] or [n, topic, topic]."
    );
    // A topic no chat is in is named too; one chat of two may be left out.
    let problems = with(json!([[1, 1]])).unwrap_err();
    assert_eq!(
        problems,
        "topics[1]: no chat is assigned to it.\ntopics[2]: no chat is assigned to it."
    );
    let mut copied = draft();
    copied["topics"][0]["chats"] = json!([]);
    assert!(serde_json::from_value::<Vec<super::topics::Named>>(copied["topics"].clone()).is_err());
}

#[test]
fn areas_are_tagged_by_number_and_named_problems_refused() {
    use super::areas;
    let context = fixture_context();
    let tagged = areas::areas(
        &[
            json!([1, "testing", "ui_ux"]).as_array().unwrap().clone(),
            json!([2, "testing"]).as_array().unwrap().clone(),
        ],
        &context,
    )
    .unwrap();
    let names: Vec<_> = tagged
        .iter()
        .map(|area| (serde_json::to_value(area.area).unwrap(), area.chats.len()))
        .collect();
    assert_eq!(names, [(json!("ui_ux"), 1), (json!("testing"), 2)]);
    let problems = areas::areas(
        &[
            json!([1, "vibes"]).as_array().unwrap().clone(),
            json!([9, "docs"]).as_array().unwrap().clone(),
            json!([2]).as_array().unwrap().clone(),
        ],
        &context,
    )
    .unwrap_err();
    assert_eq!(
        problems,
        [
            "areas[0]: \"vibes\" is not one of the areas.",
            "areas[1]: 9 is not the n of a chats[] item.",
            "areas[2]: must be [n, area] or [n, area, area].",
            "areas: 2 of the 2 chats have no area; tag each with the area its work attended to: 1, 2.",
        ]
    );
    // Like topics, areas hold nearly every chat: of two, one may go untagged.
    let one = [json!([2, "docs"]).as_array().unwrap().clone()];
    assert!(areas::areas(&one, &context).is_ok());
    assert!(areas::areas(&[], &context).is_err());
    assert_eq!(
        (
            areas::allowance(2),
            areas::allowance(20),
            areas::allowance(98)
        ),
        (1, 4, 19)
    );
}

#[test]
fn an_automation_takes_its_counts_from_its_repeat() {
    use super::areas::{self, Proposed};
    let mut context = fixture_context();
    context.similar_instructions.push(
        serde_json::from_value(json!({
            "text": "count the lines of code", "variants": 2, "chats": 3, "times": 5,
            "messages": []
        }))
        .unwrap(),
    );
    let proposed = |kind: &str| -> Proposed {
        serde_json::from_value(json!({
            "based_on": {"kind": kind, "n": 1},
            "instruction": "Count lines of code",
            "times": 99,
            "evidence": [],
            "automation": {"kind": "script", "title": "A count script", "detail": "d", "draft": "tokei"}
        }))
        .unwrap()
    };
    let [counted] = areas::automations(vec![proposed("similar")], &context)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!((counted.times, counted.chats), (5, 3));
    assert_eq!(
        areas::automations(vec![proposed("instruction")], &context).unwrap_err(),
        ["automations[0].based_on: is not the n of a repeated_instructions item."]
    );
}

#[test]
fn the_model_reads_numbered_repeats_and_the_mash_skills() {
    let mut context = fixture_context();
    context.similar_instructions.push(
        serde_json::from_value(json!({
            "text": "count the lines of code", "variants": 2, "chats": 3, "times": 5,
            "messages": []
        }))
        .unwrap(),
    );
    let input: Value = serde_json::from_str(&super::topics::numbered(&context).unwrap()).unwrap();
    assert_eq!(input["similar_instructions"][0]["n"], 1);
    assert_eq!(input["chats"][1]["n"], 2);
    let skills = input["mash_skills"].as_array().unwrap();
    assert!(skills.iter().any(|skill| skill["name"] == "/mash:handoff"));
    assert!(
        skills
            .iter()
            .all(|skill| skill["description"].as_str().unwrap().len() <= 200)
    );
}
