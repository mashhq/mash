use super::*;
use mash_protocol::insights::analysis_result::Result as AnalysisResult;
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Cases {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    input: AnalysisResult,
    options: TimelineOptions,
    presentation: Option<AnalysisPresentation>,
    data: ProjectTimeline,
    chart: ResultSet,
    presented: Option<AnalysisResult>,
}
fn work(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        cancelled,
        deadline: Instant::now() + Duration::from_secs(30),
        max_bytes: 256 * 1024 * 1024,
    }
}
fn cases() -> Vec<Case> {
    serde_json::from_str::<Cases>(include_str!("goldens.json"))
        .unwrap()
        .cases
}

fn equal(left: &serde_json::Value, right: &serde_json::Value, name: &str) {
    match (left, right) {
        (serde_json::Value::Object(left), serde_json::Value::Object(right)) => {
            assert_eq!(
                left.keys().collect::<Vec<_>>(),
                right.keys().collect::<Vec<_>>(),
                "{name} keys"
            );
            for (key, value) in left {
                equal(value, &right[key], &format!("{name}.{key}"));
            }
        }
        (serde_json::Value::Array(left), serde_json::Value::Array(right)) => {
            assert_eq!(left.len(), right.len(), "{name} array");
            for (index, (left, right)) in left.iter().zip(right).enumerate() {
                equal(left, right, &format!("{name}[{index}]"));
            }
        }
        (serde_json::Value::Number(left), serde_json::Value::Number(right))
            if left.is_f64() && right.is_f64() =>
        {
            assert!(
                (left.as_f64().unwrap() - right.as_f64().unwrap()).abs() < 1e-12,
                "{name}: {left} != {right}"
            );
        }
        _ => assert_eq!(left, right, "{name}"),
    }
}

#[test]
fn insights_phases_match_actual_python_bands_evidence_calendars_and_presentation() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    for case in cases() {
        let before = serde_json::to_value(&case.input).unwrap();
        let (data, chart) = super::super::project_timeline(
            &case.input,
            &case.options,
            case.presentation.as_ref(),
            &work,
        )
        .unwrap();
        equal(
            &serde_json::to_value(&data).unwrap(),
            &serde_json::to_value(&case.data).unwrap(),
            &case.name,
        );
        super::super::tests::table_equal(&chart, &case.chart, &case.name);
        if let Some(expected) = case.presented {
            let actual =
                super::super::with_presentation(&case.input, case.presentation.as_ref(), &work)
                    .unwrap();
            equal(
                &serde_json::to_value(actual).unwrap(),
                &serde_json::to_value(expected).unwrap(),
                &case.name,
            );
        }
        assert_eq!(
            before,
            serde_json::to_value(case.input).unwrap(),
            "{} source immutable",
            case.name
        );
    }
}

#[derive(Deserialize)]
struct Sums {
    cases: Vec<Sum>,
}
#[derive(Deserialize)]
struct Sum {
    input_bits: Vec<u64>,
    output_bits: Option<u64>,
}
#[test]
fn insights_phases_fsum_matches_exact_cpython312_rounding_and_overflow() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let sums: Sums = serde_json::from_str(include_str!("fsum_goldens.json")).unwrap();
    for case in sums.cases {
        let result = fsum::sum(case.input_bits.into_iter().map(f64::from_bits), &work);
        if let Some(expected) = case.output_bits {
            assert_eq!(result.unwrap().to_bits(), expected);
        } else {
            assert!(matches!(result, Err(Error::Invalid(_))));
        }
    }
    for value in [-1.0, f64::NAN, f64::INFINITY] {
        assert!(fsum::sum([value], &work).is_err());
    }
}

#[test]
fn insights_phases_refuse_inconsistent_weights_and_obey_all_work_bounds() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut case = cases().remove(0);
    let AnalysisResult::Topics { topic_weights, .. } = &mut case.input else {
        unreachable!()
    };
    topic_weights.get_mut("b").unwrap()[0] = 1.0;
    assert!(matches!(
        super::super::project_timeline(&case.input, &case.options, None, &work),
        Err(Error::InvalidTopics(_))
    ));
    let mut case = cases().remove(0);
    let AnalysisResult::Topics { topic_weights, .. } = &mut case.input else {
        unreachable!()
    };
    topic_weights.remove("a");
    assert!(matches!(
        super::super::project_timeline(&case.input, &case.options, None, &work),
        Err(Error::InvalidTopics(_))
    ));
    assert!(matches!(bounded(10_001), Err(Error::TimelineTooLarge)));
    let case = cases().remove(0);
    let tiny = Work {
        max_bytes: 1,
        ..work
    };
    assert!(matches!(
        super::super::project_timeline(&case.input, &case.options, None, &tiny),
        Err(Error::Work(topics::Error::Budget))
    ));
    let cancelled = AtomicBool::new(true);
    let stopped = Work {
        cancelled: &cancelled,
        max_bytes: usize::MAX,
        ..tiny
    };
    assert!(matches!(
        super::super::project_timeline(&case.input, &case.options, None, &stopped),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    assert!(matches!(
        fsum::sum([1.0], &stopped),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    assert!(matches!(
        fsum::sum([], &stopped),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    let expired = Work {
        cancelled: &AtomicBool::new(false),
        deadline: Instant::now().checked_sub(Duration::from_secs(1)).unwrap(),
        ..stopped
    };
    assert!(matches!(
        fsum::sum([1.0], &expired),
        Err(Error::Work(topics::Error::Deadline))
    ));
}

#[test]
fn insights_phases_bound_real_calendar_expansion_and_complete_response() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut case = cases().remove(0);
    let (_, chart) =
        super::super::project_timeline(&case.input, &case.options, None, &work).unwrap();
    // The chart alone fits. Only the complete data+chart envelope exceeds this
    // bound, so removing its final aggregate check must fail this regression.
    let chart_bytes = u32::try_from(serde_json::to_vec(&chart).unwrap().len()).unwrap();
    let AnalysisResult::Topics { units, .. } = &mut case.input else {
        unreachable!()
    };
    for member in units.iter_mut() {
        member.timestamps.clear();
    }
    units[0].timestamps = (0..10_001).map(|day| day * 86_400_000).collect();
    case.options.interval = TimelineInterval::Day;
    assert!(matches!(
        super::super::project_timeline(&case.input, &case.options, None, &work),
        Err(Error::TimelineTooLarge)
    ));
    let mut case = cases().remove(0);
    let AnalysisResult::Topics { provenance, .. } = &mut case.input else {
        unreachable!()
    };
    provenance.request.limits.max_response_bytes = chart_bytes;
    assert!(matches!(
        super::super::project_timeline(&case.input, &case.options, None, &work),
        Err(Error::ResponseBudget)
    ));
}

#[test]
fn insights_phases_admit_repeated_phase_labels_before_retaining_them() {
    let cancelled = AtomicBool::new(false);
    let work = Work {
        max_bytes: 2 * 1024 * 1024,
        ..work(&cancelled)
    };
    let mut case = cases().remove(0);
    let AnalysisResult::Topics {
        units,
        topics,
        provenance,
        ..
    } = &mut case.input
    else {
        unreachable!()
    };
    for member in units.iter_mut() {
        member.timestamps.clear();
    }
    // A small source expands to a thousand disconnected measured bands. Long
    // labels recur in each band and chart row; source admission alone is not
    // admission for those retained copies.
    units[0].timestamps = (0..1000).map(|day| day * 2 * 86_400_000).collect();
    for topic in topics {
        topic.label = "x".repeat(2048);
    }
    provenance.request.limits.max_response_bytes = 16 * 1024 * 1024;
    case.options.interval = TimelineInterval::Day;
    assert!(matches!(
        super::super::project_timeline(&case.input, &case.options, None, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
}
