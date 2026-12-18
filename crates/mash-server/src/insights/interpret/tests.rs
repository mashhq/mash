use super::{model, selection};
use mash_protocol::{
    analytics::Dataset,
    insights::interpret::{Evidence, Filters, Group, Interpretation, Kind, Measurement, Request},
};
use serde_json::json;

fn dataset() -> Dataset {
    serde_json::from_value(json!({
        "format_version":1,"source_revision":"fixture",
        "sources":[{"id":"laptop","node":"home","revision":1,"record_revision":"r1","schema_version":70,"coverage":"complete"}],
        "chats":[{"source_id":"laptop","id":"chat","agent":"codex","title":null,"project":"mash","repository":null,"started_at":1,"updated_at":3}],
        "messages":[
            {"source_id":"laptop","id":"one","chat_id":"chat","turn_id":null,"ordinal":0,"role":"user","content":"Please use descriptive names.","created_at":1},
            {"source_id":"laptop","id":"two","chat_id":"chat","turn_id":null,"ordinal":1,"role":"assistant","content":"I will use descriptive names.","created_at":2},
            {"source_id":"laptop","id":"three","chat_id":"chat","turn_id":null,"ordinal":2,"role":"tool","content":"private raw output","created_at":3}
        ],"turns":[],"memories":[],"evidence":[]
    })).unwrap()
}

fn interpretation() -> Interpretation {
    Interpretation {
        sql: None,
        groups: vec![Group {
            title: "Descriptive names".into(),
            summary: "The user requested descriptive names.".into(),
            evidence: vec![
                Evidence {
                    source_id: "laptop".into(),
                    chat_id: "chat".into(),
                    message_id: "one".into(),
                    quote: "descriptive names".into(),
                },
                Evidence {
                    source_id: "laptop".into(),
                    chat_id: "chat".into(),
                    message_id: "two".into(),
                    quote: "descriptive names".into(),
                },
            ],
            measurements: Vec::new(),
        }],
    }
}

#[test]
fn interpretation_selects_only_dialogue_inside_filters() {
    let mut dataset = dataset();
    dataset.chats[0].project_key = Some("repo:mashhq/mash".into());
    let selected = selection::select(&dataset, &Filters::default());
    assert_eq!(selected.matched, 2);
    assert_eq!(selected.messages.len(), 2);
    assert!(!selected.truncated);
    let project = Filters {
        projects: vec!["repo:mashhq/mash".into()],
        ..Filters::default()
    };
    assert_eq!(selection::select(&dataset, &project).matched, 2);
    let selected = selection::select(
        &dataset,
        &Filters {
            from: Some(2),
            to: Some(3),
            ..Filters::default()
        },
    );
    assert_eq!(selected.messages[0].message_id, "two");
    for filters in [
        Filters {
            nodes: vec!["other".into()],
            ..Filters::default()
        },
        Filters {
            projects: vec!["other".into()],
            ..Filters::default()
        },
    ] {
        assert!(selection::select(&dataset, &filters).messages.is_empty());
    }
}

#[test]
fn interpretation_caps_unicode_and_total_content_truthfully() {
    let mut dataset = dataset();
    dataset.messages[0].content = "日本語".repeat(4000);
    let base = dataset.messages[0].clone();
    dataset.messages = (0..100)
        .map(|index| {
            let mut message = base.clone();
            message.id = format!("message-{index}");
            message.ordinal = index;
            message.created_at = Some(index);
            message
        })
        .collect();
    let selected = selection::select(&dataset, &Filters::default());
    assert_eq!(selected.matched, 100);
    assert!(selected.truncated);
    assert!(selected.messages.len() <= selection::MAX_MESSAGES);
    assert_eq!(
        selected
            .messages
            .iter()
            .map(|message| message.content.chars().count())
            .sum::<usize>(),
        selection::MAX_CONTENT_CHARS
    );
    assert_eq!(selected.messages.last().unwrap().message_id, "message-99");
}

#[test]
fn interpretation_keeps_exporter_namespaces_separate() {
    let mut dataset = dataset();
    dataset.chats[0].agent = mash_model::provider::Provider::Custom;
    dataset.chats[0].id = "custom:reference:chat".into();
    for message in &mut dataset.messages {
        message.chat_id = dataset.chats[0].id.clone();
    }
    for (exporter, count) in [("reference", 2), ("other", 0)] {
        let selected = selection::select(
            &dataset,
            &Filters {
                exporters: vec![exporter.into()],
                ..Default::default()
            },
        );
        assert_eq!(selected.matched, count);
    }
}

#[test]
fn interpretation_rejects_fabricated_or_cross_source_evidence() {
    let selected = selection::select(&dataset(), &Filters::default());
    selection::validate(&mut interpretation(), Kind::RepeatedInstructions, &selected).unwrap();
    let mut wrong = interpretation();
    wrong.groups[0].evidence[0].source_id = "other".into();
    assert!(selection::validate(&mut wrong, Kind::RepeatedInstructions, &selected).is_err());
    let mut wrong = interpretation();
    wrong.groups[0].evidence[0].quote = "a fabricated quote".into();
    assert!(selection::validate(&mut wrong, Kind::RepeatedInstructions, &selected).is_err());
    let mut wrong = interpretation();
    wrong.groups[0].evidence.clear();
    assert!(selection::validate(&mut wrong, Kind::RepeatedInstructions, &selected).is_err());
}

#[test]
fn interpretation_requires_repeated_evidence_and_copied_measurements() {
    let selected = selection::select(&dataset(), &Filters::default());
    let mut response = interpretation();
    response.groups[0].evidence.truncate(1);
    assert!(selection::validate(&mut response, Kind::RepeatedInstructions, &selected).is_err());
    assert!(selection::validate(&mut response, Kind::OpenQuestions, &selected).is_ok());
    response.groups[0].measurements.push(Measurement {
        name: "Duration".into(),
        value: "500ms".into(),
        unit: Some("ms".into()),
    });
    assert!(selection::validate(&mut response, Kind::Experiments, &selected).is_err());
    response.groups[0].measurements[0].value = "descriptive names".into();
    assert!(selection::validate(&mut response, Kind::Experiments, &selected).is_ok());
}

#[test]
fn interpretation_masks_selected_dialogue_even_when_source_is_unmasked() {
    let mut dataset = dataset();
    let secret = concat!("ghp_", "K9nR2xW7bT4qM8vC6zA3sF5uH1jL0dE9pQ2r");
    dataset.messages[0].content = format!("Use this token: {secret}");
    let selected = selection::select(&dataset, &Filters::default());
    assert!(!selected.messages[0].content.contains(secret));
}

#[test]
fn interpretation_requires_consent_and_bounded_input() {
    let mut request = Request {
        kind: Kind::Experiments,
        question: "Compare results".into(),
        filters: Filters::default(),
        consent: false,
    };
    assert!(request.validate().is_err());
    request.consent = true;
    assert!(request.validate().is_ok());
    request.question = "a".repeat(4001);
    assert!(request.validate().is_err());
    request.question = "Compare".into();
    request.filters.from = Some(2);
    request.filters.to = Some(1);
    assert!(request.validate().is_err());
}

#[test]
fn interpretation_rejects_truncated_or_non_json_model_replies() {
    let body = json!({"choices":[{"message":{"content":"{\"sql\":\"SELECT 1\",\"groups\":[]}"},"finish_reason":"stop"}]});
    let parsed = model::decode(&serde_json::to_vec(&body).unwrap()).unwrap();
    assert_eq!(parsed.sql.as_deref(), Some("SELECT 1"));
    for body in [
        json!({"choices":[{"message":{"content":"{}"},"finish_reason":"length"}]}),
        json!({"choices":[{"message":{"content":"not JSON"},"finish_reason":"stop"}]}),
        json!({"choices":[]}),
    ] {
        assert!(model::decode(&serde_json::to_vec(&body).unwrap()).is_err());
    }
}

#[cfg(feature = "test-support")]
mod boundary;

#[test]
fn the_documented_schema_leads_every_input_of_a_kind_byte_for_byte() {
    let schema: mash_protocol::analytics::Schema = serde_json::from_value(json!({
        "format_version": 1,
        "tables": [{"name": "chats", "description": "Canonical chats",
                    "columns": [{"name": "id", "type": "VARCHAR"}]}]
    }))
    .unwrap();
    let dataset = dataset();
    let everything = selection::select(&dataset, &Filters::default());
    let later = Filters {
        from: Some(2),
        ..Filters::default()
    };
    let some = selection::select(&dataset, &later);
    let first = model::input(
        Kind::Sql,
        "How many chats?",
        &Filters::default(),
        Some(&schema),
        &everything,
    )
    .unwrap();
    let second = model::input(Kind::Sql, "Which agent?", &later, Some(&schema), &some).unwrap();
    let fixed = first.find(r#","question":"#).unwrap();
    assert_eq!(second.find(r#","question":"#), Some(fixed));
    assert_eq!(first[..fixed], second[..fixed]);
    assert!(first.starts_with(r#"{"schema":{"#), "{first}");
}
