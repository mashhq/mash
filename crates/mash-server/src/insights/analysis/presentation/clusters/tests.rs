use super::*;
use serde::Deserialize;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Goldens {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    input: AnalysisResult,
    presentation: Option<AnalysisPresentation>,
    maximum: usize,
    seed: u32,
    summary: ResultSet,
    map: ResultSet,
    groups: ResultSet,
    presented: AnalysisResult,
}
fn control(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        cancelled,
        deadline: Instant::now() + Duration::from_secs(30),
        max_bytes: 512 * 1024 * 1024,
    }
}
fn fixtures() -> Vec<Case> {
    serde_json::from_str::<Goldens>(include_str!("goldens.json"))
        .unwrap()
        .cases
}

#[test]
fn actual_python_cluster_tables_maps_and_complete_presentations_match() {
    let cancelled = AtomicBool::new(false);
    let work = control(&cancelled);
    let cases = fixtures();
    assert_eq!(cases.len(), 14);
    for case in cases {
        let before = serde_json::to_value(&case.input).unwrap();
        let view = View::new(&case.input).unwrap();
        let presentation = view.presentation(case.presentation.as_ref()).unwrap();
        for (name, actual, expected) in [
            (
                "summary",
                summary(&view, &presentation, &work).unwrap(),
                &case.summary,
            ),
            (
                "map",
                map(
                    &view,
                    &presentation,
                    case.maximum,
                    case.seed,
                    Layout::Map,
                    &work,
                )
                .unwrap(),
                &case.map,
            ),
            (
                "groups",
                map(
                    &view,
                    &presentation,
                    case.maximum,
                    case.seed,
                    Layout::Groups,
                    &work,
                )
                .unwrap(),
                &case.groups,
            ),
        ] {
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                serde_json::to_value(expected).unwrap(),
                "{} {name}",
                case.name
            );
        }
        let presented = with_presentation(&case.input, case.presentation.as_ref(), &work).unwrap();
        assert_eq!(
            serde_json::to_value(presented).unwrap(),
            serde_json::to_value(case.presented).unwrap(),
            "{} complete",
            case.name
        );
        assert_eq!(
            serde_json::to_value(&case.input).unwrap(),
            before,
            "{} immutable",
            case.name
        );
    }
}

#[test]
fn cluster_chart_work_refuses_cancel_deadline_allocation_and_complete_response() {
    let cancelled = AtomicBool::new(false);
    let mut work = control(&cancelled);
    let mut input = fixtures().remove(0).input;
    work.max_bytes = 1;
    assert!(matches!(
        with_presentation(&input, None, &work),
        Err(Error::Work(super::super::topics::Error::Budget))
    ));
    work = control(&cancelled);
    cancelled.store(true, Ordering::Relaxed);
    assert!(matches!(
        with_presentation(&input, None, &work),
        Err(Error::Work(super::super::topics::Error::Cancelled))
    ));
    cancelled.store(false, Ordering::Relaxed);
    work.deadline = Instant::now();
    assert!(matches!(
        with_presentation(&input, None, &work),
        Err(Error::Work(super::super::topics::Error::Deadline))
    ));
    work = control(&cancelled);
    if let AnalysisResult::Clusters { provenance, .. } = &mut input {
        provenance.request.limits.max_response_bytes = 1;
    }
    assert!(matches!(
        with_presentation(&input, None, &work),
        Err(Error::ResponseBudget)
    ));
}

#[test]
fn cluster_chart_rejects_bad_limits_display_text_and_nonfinite_coordinates() {
    let cancelled = AtomicBool::new(false);
    let work = control(&cancelled);
    let mut input = fixtures().remove(0).input;
    let view = View::new(&input).unwrap();
    for maximum in [0, 10_001] {
        assert!(matches!(
            map(
                &view,
                &AnalysisPresentation::default(),
                maximum,
                0,
                Layout::Map,
                &work
            ),
            Err(Error::Invalid(_))
        ));
    }
    let mut presentation = AnalysisPresentation::default();
    presentation
        .labels
        .push(mash_protocol::insights::analysis::DisplayLabel {
            signature: "signature-1".to_owned(),
            label: "\u{001c}".to_owned(),
        });
    assert!(matches!(
        with_presentation(&input, Some(&presentation), &work),
        Err(Error::Invalid(_))
    ));
    if let AnalysisResult::Clusters { membership, .. } = &mut input {
        membership[0].x = Some(f64::INFINITY);
    }
    assert!(matches!(
        with_presentation(&input, None, &work),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn cluster_chart_bounds_the_complete_result_after_each_chart_fits() {
    let cancelled = AtomicBool::new(false);
    let work = control(&cancelled);
    let mut input = fixtures().remove(0).input;
    let presented = with_presentation(&input, None, &work).unwrap();
    let AnalysisResult::Clusters { charts, .. } = &presented else {
        panic!("expected clusters");
    };
    let largest = charts
        .values()
        .map(|chart| serde_json::to_vec(chart).unwrap().len())
        .max()
        .unwrap();
    let limit = u32::try_from(largest + 256).unwrap();
    assert!(serde_json::to_vec(&presented).unwrap().len() > limit as usize);
    if let AnalysisResult::Clusters { provenance, .. } = &mut input {
        provenance.request.limits.max_response_bytes = limit;
    }
    let view = View::new(&input).unwrap();
    let presentation = view.presentation(None).unwrap();
    summary(&view, &presentation, &work).unwrap();
    map(&view, &presentation, 2000, 7, Layout::Groups, &work).unwrap();
    map(&view, &presentation, 2000, 7, Layout::Map, &work).unwrap();
    assert!(matches!(
        with_presentation(&input, None, &work),
        Err(Error::ResponseBudget)
    ));
}
