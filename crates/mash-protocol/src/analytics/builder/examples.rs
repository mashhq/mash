use super::super::Scalar;
use super::{
    Aggregate, AggregateOp, Arithmetic, Calculation, ComputedDimension, Dimension, Example, Filter,
    Grain, Measure, Request, Session,
};

fn measure(name: &str) -> Measure {
    Measure {
        name: name.into(),
        alias: None,
        filter: None,
    }
}
fn group(names: &[&str]) -> Vec<Dimension> {
    names
        .iter()
        .map(|name| Dimension::Field((*name).into()))
        .collect()
}

pub(super) fn examples() -> Vec<Example> {
    vec![
        Example { question: "How many prompts did each agent use on each machine?".into(), request: Request {
            measures: vec![measure("prompts")], group_by: group(&["agent", "machine"]), ..Request::default()
        } },
        Example { question: "How many assistant dialogue messages did each agent produce, and how long were their responses?".into(), request: Request {
            grain: Some(Grain::Messages), group_by: group(&["agent"]),
            filter: Some(Filter::And { filters: vec![Filter::Eq { field: "role".into(), value: Scalar::Text("assistant".into()) }, Filter::Eq { field: "has_dialogue".into(), value: Scalar::Boolean(true) }] }),
            aggregates: vec![Aggregate { op: AggregateOp::Count, field: None, alias: "responses".into(), percentile: None, filter: None },
                Aggregate { op: AggregateOp::Mean, field: Some("dialogue_characters".into()), alias: "mean_characters".into(), percentile: None, filter: None }], ..Request::default()
        } },
        Example { question: "How are selected-window session durations distributed?".into(), request: Request {
            measures: vec![measure("sessions")], session: Some(Session { idle_minutes: 30.0 }),
            group_by: vec![Dimension::Computed(ComputedDimension::Duration { field: "elapsed_minutes".into(), boundaries: vec![0, 5, 15, 30, 60, 120, 240], alias: "bin".into() })], ..Request::default()
        } },
        Example { question: "How many chats were about each of the broadest topics?".into(), request: Request {
            grain: Some(Grain::ChatTopics), measures: vec![measure("topic_chats")], group_by: group(&["topic", "topic_id"]),
            filter: Some(Filter::Eq { field: "topic_top".into(), value: Scalar::Boolean(true) }), ..Request::default()
        } },
        Example { question: "Which subjects do the most chats' choices name, however they were spelled?".into(), request: Request {
            grain: Some(Grain::ChatSubjects), measures: vec![measure("subject_chats")], group_by: group(&["subject", "subject_id"]), ..Request::default()
        } },
        Example { question: "What percentage of prompts belongs to each agent?".into(), request: Request {
            measures: vec![measure("prompts")], group_by: group(&["agent"]), calculations: vec![Calculation {
                alias: "prompt_percent".into(), expression: Arithmetic::Multiply {
                    left: Box::new(Arithmetic::Literal { value: Scalar::Integer(100) }),
                    right: Box::new(Arithmetic::Divide { left: Box::new(Arithmetic::Alias { name: "prompts".into() }), right: Box::new(Arithmetic::Total { name: "prompts".into() }) }),
                },
            }], ..Request::default()
        } },
    ]
}
