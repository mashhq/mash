use super::super::{checks, facts, history};
use super::*;
use mash_protocol::insights::reflection::Context;
use serde::Deserialize;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Corpus {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    body: String,
    accepted: bool,
    python_accepted: bool,
    trust_refusal: bool,
    checked: Option<serde_json::Value>,
    writeup_error: Option<String>,
    counted: Option<Writeup>,
}
fn corpus() -> Corpus {
    serde_json::from_str(include_str!("goldens.json")).unwrap()
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 64 * 1024 * 1024,
    }
}

#[test]
fn genuine_original_current_and_previous_runtime_envelopes() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus = corpus();
    assert!(corpus.cases.len() >= 40);
    for case in corpus.cases {
        if case.trust_refusal {
            assert!(case.python_accepted);
        }
        let result = decode(case.body.as_bytes(), &work);
        if !case.accepted {
            let Err(error) = result else {
                panic!("{} should be refused", case.name);
            };
            let error: serde_json::Value = serde_json::from_slice(&error).unwrap();
            assert_eq!(error["error"]["code"], "invalid_request", "{}", case.name);
            continue;
        }
        let input = result
            .unwrap_or_else(|_| panic!("{} should decode", case.name))
            .unwrap();
        let expected = case.checked.unwrap();
        assert_eq!(
            serde_json::to_value(&input.period.original).unwrap(),
            expected["period"],
            "{} period",
            case.name
        );
        assert_eq!(
            serde_json::to_value(&input.nodes).unwrap(),
            expected["nodes"],
            "{} nodes",
            case.name
        );
        assert_eq!(
            serde_json::to_value(&input.scope).unwrap(),
            expected["scope"],
            "{} scope",
            case.name
        );
        match input.operation {
            Operation::Reflection {
                writeup,
                fingerprint,
                pushback,
            } => {
                assert_eq!(
                    fingerprint,
                    expected["fingerprint"].as_str().map(str::to_owned),
                    "{} fingerprint",
                    case.name
                );
                if let Some(scores) = &pushback {
                    assert_eq!(scores.input_tokens, 575, "{} paid tokens", case.name);
                }
                if let Some(mut writeup) = writeup {
                    // This is the actual application check/count path. The body
                    // fixture is synthetic canonical input for this comparison.
                    let data: Dataset =
                        serde_json::from_value(expected["dataset"].clone()).unwrap();
                    let history = history::read(&data, &input.period, true, &work).unwrap();
                    let facts: Context = facts::build(
                        &history,
                        &facts::Inputs {
                            scores: pushback.as_deref(),
                            ..facts::Inputs::default()
                        },
                        &work,
                    )
                    .unwrap();
                    match (
                        checks::validate(&writeup, &history, &facts, None, &work),
                        case.writeup_error,
                    ) {
                        (Ok(()), None) => {
                            checks::with_counts_and_shares(&mut writeup, &history, &facts, &work)
                                .unwrap();
                            assert_eq!(
                                serde_json::to_value(writeup).unwrap(),
                                serde_json::to_value(case.counted.unwrap()).unwrap(),
                                "{} final canonical counts",
                                case.name
                            );
                        }
                        (Err(checks::Error::InvalidWriteup(actual)), Some(expected)) => {
                            assert_eq!(actual, expected, "{} original errors", case.name);
                        }
                        _ => panic!("{} actual check result differs", case.name),
                    }
                }
            }
            Operation::Prompts { limit, scorer } => {
                assert_eq!(u64::from(limit), expected["limit"].as_u64().unwrap());
                assert_eq!(scorer, expected["scorer"].as_str().map(str::to_owned));
            }
            Operation::Facts { fingerprint } => {
                assert_eq!(fingerprint, expected["fingerprint"].as_str().unwrap());
            }
        }
    }
}

#[test]
fn uploaded_history_remains_only_a_claim_and_large_text_is_not_retained() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = corpus().cases.remove(0);
    let mut body: serde_json::Value = serde_json::from_str(&case.body).unwrap();
    body["dataset"]["messages"][0]["content"] =
        serde_json::json!("untrusted synthetic payload ".repeat(10_000));
    let raw = serde_json::to_vec(&body).unwrap();
    let input = decode(&raw, &work)
        .unwrap_or_else(|_| panic!("bounded claim should decode"))
        .unwrap();
    assert!(selection::retained(&input, &work).unwrap() < 16 * 1024);
    let mut original: Dataset = serde_json::from_value(body["dataset"].clone()).unwrap();
    let claim = input.claim.unwrap();
    assert!(claim.matches(&mut original, &work).unwrap());
    original.messages[0].content = "canonical history differs".into();
    assert!(!claim.matches(&mut original, &work).unwrap());
}

#[test]
fn ingress_limits_cancel_deadline_and_duplicate_object_members() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = corpus().cases.remove(0);
    let duplicated = case.body.replacen(
        "\"operation\":\"reflection\"",
        "\"operation\":\"reflection\",\"operation\":\"reflection\"",
        1,
    );
    assert!(decode(duplicated.as_bytes(), &work).is_err());
    let error = decode(
        case.body.as_bytes(),
        &Work {
            max_bytes: 256,
            ..work
        },
    )
    .err()
    .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&error).unwrap()["error"]["code"],
        "input_too_large"
    );
    let expired = Work {
        deadline: Instant::now().checked_sub(Duration::from_secs(1)).unwrap(),
        ..work
    };
    assert!(decode(case.body.as_bytes(), &expired).is_err());
    signal.store(true, Ordering::Relaxed);
    assert!(decode(case.body.as_bytes(), &work).is_err());
}

#[test]
fn retained_capacity_counts_actual_input_and_claim_allocations() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = corpus()
        .cases
        .into_iter()
        .find(|c| c.name == "canonical-scope-and-node-order")
        .unwrap();
    let mut input = decode(case.body.as_bytes(), &work)
        .unwrap_or_else(|_| panic!("scope input"))
        .unwrap();
    let before = selection::retained(&input, &work).unwrap();
    let nodes = input.nodes.as_mut().unwrap();
    let capacity = nodes.capacity();
    nodes.reserve_exact(1000);
    let growth = (nodes.capacity() - capacity) * size_of::<String>();
    let value = &mut input.scope.as_mut().unwrap().projects.as_mut().unwrap()[0];
    let capacity = value.capacity();
    value.reserve_exact(1_000_000);
    let growth = growth + value.capacity() - capacity;
    let after = selection::retained(&input, &work).unwrap();
    assert_eq!(after - before, growth);
    assert!(
        selection::retained(
            &input,
            &Work {
                max_bytes: after - 1,
                ..work
            }
        )
        .is_err()
    );
    let mut data: Dataset = serde_json::from_value(
        serde_json::from_str::<serde_json::Value>(&case.body).unwrap()["dataset"].clone(),
    )
    .unwrap();
    data.source_revision = "r".into();
    let baseline = Claim::new(data.clone(), &work)
        .unwrap()
        .retained_bytes(&work)
        .unwrap();
    let capacity = data.source_revision.capacity();
    data.source_revision.reserve_exact(1_000_000);
    let growth = data.source_revision.capacity() - capacity;
    assert_eq!(
        Claim::new(data, &work)
            .unwrap()
            .retained_bytes(&work)
            .unwrap()
            - baseline,
        growth
    );
}

#[test]
fn retained_writeup_and_scores_count_unused_nested_storage() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = corpus()
        .cases
        .into_iter()
        .find(|c| c.name == "omitted-writeup-and-counter-defaults")
        .unwrap();
    let mut input = decode(case.body.as_bytes(), &work)
        .unwrap_or_else(|_| panic!("writeup input"))
        .unwrap();
    let before = selection::retained(&input, &work).unwrap();
    let Operation::Reflection {
        writeup: Some(writeup),
        ..
    } = &mut input.operation
    else {
        panic!("expected writeup");
    };
    let capacity = writeup.headline.capacity();
    writeup.headline.reserve_exact(1_000_000);
    let growth = writeup.headline.capacity() - capacity;
    assert_eq!(selection::retained(&input, &work).unwrap() - before, growth);
    let case = corpus()
        .cases
        .into_iter()
        .find(|c| c.name == "paid-scores-with-legacy-null-input")
        .unwrap();
    let mut input = decode(case.body.as_bytes(), &work)
        .unwrap_or_else(|_| panic!("score input"))
        .unwrap();
    let before = selection::retained(&input, &work).unwrap();
    let Operation::Reflection {
        pushback: Some(scores),
        ..
    } = &mut input.operation
    else {
        panic!("expected scores");
    };
    let capacity = scores.scores[0].reference.message_id.capacity();
    scores.scores[0]
        .reference
        .message_id
        .reserve_exact(1_000_000);
    let growth = scores.scores[0].reference.message_id.capacity() - capacity;
    assert_eq!(selection::retained(&input, &work).unwrap() - before, growth);
}
