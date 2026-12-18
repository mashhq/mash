use super::*;
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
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
    visible: Vec<Topic>,
    summary: ResultSet,
    timelines: BTreeMap<String, ResultSet>,
    clouds: BTreeMap<String, ResultSet>,
    presented: AnalysisResult,
}
fn control(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        cancelled,
        deadline: Instant::now() + Duration::from_secs(30),
        max_bytes: 256 * 1024 * 1024,
    }
}
fn fixture() -> AnalysisResult {
    let goldens: Goldens = serde_json::from_str(include_str!("goldens.json")).unwrap();
    goldens.cases.into_iter().next().unwrap().input
}

pub(super) fn table_equal(actual: &ResultSet, expected: &ResultSet, name: &str) {
    assert_eq!(
        serde_json::to_value(&actual.columns).unwrap(),
        serde_json::to_value(&expected.columns).unwrap(),
        "{name} columns"
    );
    assert_eq!(
        serde_json::to_value(&actual.provenance).unwrap(),
        serde_json::to_value(&expected.provenance).unwrap(),
        "{name} provenance"
    );
    assert_eq!(
        serde_json::to_value(&actual.visualization).unwrap(),
        serde_json::to_value(&expected.visualization).unwrap(),
        "{name} chart"
    );
    assert_eq!(actual.warnings, expected.warnings, "{name} warnings");
    assert_eq!(actual.truncated, expected.truncated);
    assert_eq!(actual.rows.len(), expected.rows.len(), "{name} rows");
    for (row, expected_row) in actual.rows.iter().zip(&expected.rows) {
        assert_eq!(row.len(), expected_row.len());
        for (value, expected) in row.iter().zip(expected_row) {
            match (value, expected) {
                (Scalar::Number(value), Scalar::Number(expected)) => assert!(
                    (value - expected).abs() <= 1e-12,
                    "{name} float {value} != {expected}"
                ),
                _ => assert_eq!(value, expected, "{name} cell/type"),
            }
        }
    }
}

#[test]
fn insights_presentation_matches_actual_python_topic_tables_and_calendars() {
    let goldens: Goldens = serde_json::from_str(include_str!("goldens.json")).unwrap();
    let cancelled = AtomicBool::new(false);
    let work = control(&cancelled);
    for case in goldens.cases {
        let before = serde_json::to_value(&case.input).unwrap();
        table_equal(
            &table(&case.input, case.presentation.as_ref(), &work).unwrap(),
            &case.summary,
            &case.name,
        );
        for (name, interval) in [
            ("day", TimelineInterval::Day),
            ("week", TimelineInterval::Week),
            ("month", TimelineInterval::Month),
        ] {
            table_equal(
                &timeline(&case.input, &interval, case.presentation.as_ref(), &work).unwrap(),
                &case.timelines[name],
                &format!("{} {name}", case.name),
            );
        }
        for (id, expected) in &case.clouds {
            table_equal(
                &wordcloud(&case.input, id, case.presentation.as_ref(), &work).unwrap(),
                expected,
                &format!("{} cloud{id}", case.name),
            );
        }
        let view = View::new(&case.input, &work).unwrap();
        let chosen = view
            .presentation(case.presentation.as_ref(), &work)
            .unwrap();
        assert_eq!(
            serde_json::to_value(visible_topics(&case.input, &chosen, &work).unwrap()).unwrap(),
            serde_json::to_value(case.visible).unwrap()
        );
        let actual = with_presentation(&case.input, case.presentation.as_ref(), &work).unwrap();
        let AnalysisResult::Topics {
            charts: actual_charts,
            ..
        } = &actual
        else {
            unreachable!()
        };
        let AnalysisResult::Topics {
            charts: expected_charts,
            ..
        } = &case.presented
        else {
            unreachable!()
        };
        assert_eq!(actual_charts.len(), expected_charts.len());
        for (key, expected) in expected_charts {
            table_equal(
                &actual_charts[key],
                expected,
                &format!("{} presented{key}", case.name),
            );
        }
        let mut actual_json = serde_json::to_value(actual).unwrap();
        let mut expected_json = serde_json::to_value(case.presented).unwrap();
        actual_json.as_object_mut().unwrap().remove("charts");
        expected_json.as_object_mut().unwrap().remove("charts");
        assert_eq!(
            actual_json, expected_json,
            "{} immutable metadata",
            case.name
        );
        assert_eq!(
            before,
            serde_json::to_value(case.input).unwrap(),
            "{} source unchanged",
            case.name
        );
    }
}

#[test]
fn insights_presentation_refuses_missing_terms_invalid_weights_and_large_counts() {
    let cancelled = AtomicBool::new(false);
    let work = control(&cancelled);
    let mut input = fixture();
    assert!(matches!(
        wordcloud(&input, "missing", None, &work),
        Err(Error::UnknownTopic)
    ));
    assert!(matches!(
        wordcloud(&input, "c", None, &work),
        Err(Error::TermsUnavailable { filtered: false })
    ));
    let AnalysisResult::Topics { provenance, .. } = &mut input else {
        unreachable!()
    };
    provenance.request.controls.label_exclude_paths = true;
    assert!(matches!(
        wordcloud(&input, "c", None, &work),
        Err(Error::TermsUnavailable { filtered: true })
    ));
    let AnalysisResult::Topics { provenance, .. } = &mut input else {
        unreachable!()
    };
    provenance.request.timeline =
        Some(mash_protocol::insights::analysis::TimelineOptions::default());
    let presented = with_presentation(&input, None, &work).unwrap();
    let AnalysisResult::Topics { phases, charts, .. } = presented else {
        unreachable!()
    };
    assert!(phases.is_some());
    assert!(charts.contains_key("phases"));
    let AnalysisResult::Topics {
        provenance,
        topic_weights,
        ..
    } = &mut input
    else {
        unreachable!()
    };
    provenance.request.timeline = None;
    topic_weights.get_mut("a").unwrap().pop();
    assert!(matches!(
        timeline(&input, &TimelineInterval::Day, None, &work),
        Err(Error::Invalid(_))
    ));
    let AnalysisResult::Topics {
        topics, score_kind, ..
    } = &mut input
    else {
        unreachable!()
    };
    *score_kind = ScoreKind::Assignment;
    topics[0].matched_units = Some(u64::MAX);
    assert!(matches!(table(&input, None, &work), Err(Error::Invalid(_))));
}

#[test]
fn insights_presentation_bounds_metadata_before_clone_and_whole_result_bytes() {
    let cancelled = AtomicBool::new(false);
    let mut work = control(&cancelled);
    let mut input = fixture();
    work.max_bytes = 1;
    assert!(matches!(
        with_presentation(&input, None, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
    work.max_bytes = 256 * 1024 * 1024;
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        table(&input, None, &work),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    cancelled.store(false, std::sync::atomic::Ordering::Relaxed);
    work.deadline = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    assert!(matches!(
        table(&input, None, &work),
        Err(Error::Work(topics::Error::Deadline))
    ));
    work.deadline = Instant::now() + Duration::from_secs(30);
    let AnalysisResult::Topics { provenance, .. } = &mut input else {
        unreachable!()
    };
    provenance.request.limits.max_response_bytes = 1024;
    assert!(matches!(
        with_presentation(&input, None, &work),
        Err(Error::ResponseBudget)
    ));
}

#[test]
fn insights_presentation_calendar_preserves_python312_full_year_edges() {
    let cancelled = AtomicBool::new(false);
    let work = control(&cancelled);
    for (stamp, zone, expected) in [
        (-62_135_596_800_000, "UTC", Some("0001-01-01")),
        (-62_135_647_200_000, "Etc/GMT-14", None),
        (253_402_300_799_000, "UTC", Some("9999-12-31")),
        (253_402_300_799_000, "America/New_York", Some("9999-12-31")),
        (253_402_300_799_000, "Etc/GMT+12", Some("9999-12-31")),
        (253_402_300_799_000, "Pacific/Kiritimati", None),
        (i64::MAX, "UTC", None),
        (i64::MIN, "UTC", None),
    ] {
        let zone = jiff::tz::TimeZone::get(zone).unwrap();
        let actual = calendar::local_day(stamp, &zone, &work);
        match expected {
            Some(expected) => assert_eq!(actual.unwrap().to_string(), expected),
            None => assert!(matches!(actual, Err(Error::Invalid(_)))),
        }
    }
}
