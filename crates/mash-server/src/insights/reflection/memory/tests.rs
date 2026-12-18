use super::*;
pub(in super::super) mod input;
mod limits;
use mash_protocol::insights::reflection::Period;
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Goldens {
    cases: Vec<Case>,
    project_names: Vec<ProjectName>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    period: Period,
    rows: Option<input::Rows>,
    expected: Option<MemoryFacts>,
    fingerprint: Option<String>,
    names: Vec<(String, String)>,
    stands: Vec<bool>,
    ranks: Vec<(bool, bool)>,
}
#[derive(Deserialize)]
struct ProjectName {
    value: Option<String>,
    expected: Option<String>,
}

fn fixtures() -> Goldens {
    serde_json::from_str(include_str!("goldens.json")).unwrap()
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 64 * 1024 * 1024,
    }
}
fn original() -> (MemoryRows, Period) {
    let case = fixtures()
        .cases
        .into_iter()
        .find(|c| c.name == "original_settled")
        .unwrap();
    (case.rows.unwrap().into(), case.period)
}

#[test]
fn every_actual_python_fact_fingerprint_and_source_name_matches() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = fixtures().cases;
    assert_eq!(cases.len(), 21);
    for case in cases {
        let period = super::super::period::resolve(&case.period, &work).unwrap();
        let rows: Option<MemoryRows> = case.rows.map(Into::into);
        let actual = facts(rows.as_ref(), &period, &work).unwrap();
        assert_eq!(
            serde_json::to_value(&actual).unwrap(),
            serde_json::to_value(&case.expected).unwrap(),
            "{}",
            case.name
        );
        if let Some(rows) = rows {
            assert_eq!(
                fingerprint(&rows, &work).unwrap(),
                case.fingerprint.unwrap(),
                "{}",
                case.name
            );
            assert_eq!(
                names(&rows, &work)
                    .unwrap()
                    .into_iter()
                    .map(|(s, id)| (s.to_owned(), id.to_owned()))
                    .collect::<Vec<_>>(),
                case.names,
                "{}",
                case.name
            );
            assert_eq!(
                rows.records.iter().map(stands).collect::<Vec<_>>(),
                case.stands
            );
            assert_eq!(
                rows.records.iter().map(rank).collect::<Vec<_>>(),
                case.ranks
            );
        }
    }
}

#[test]
fn address_and_path_project_names_match_actual_python() {
    for case in fixtures().project_names {
        assert_eq!(
            project_name(case.value.as_deref()),
            case.expected.as_deref()
        );
    }
}

#[test]
fn reads_never_change_revision_or_forgotten_record_names() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let (mut original, period) = original();
    let before = fingerprint(&original, &work).unwrap();
    let names_before: Vec<_> = names(&original, &work)
        .unwrap()
        .into_iter()
        .map(|(s, id)| (s.to_owned(), id.to_owned()))
        .collect();
    let mut read_rows: MemoryRows = fixtures()
        .cases
        .into_iter()
        .find(|c| c.name == "original_ranked_reads")
        .unwrap()
        .rows
        .unwrap()
        .into();
    original.reads = read_rows.reads.take();
    assert_eq!(fingerprint(&original, &work).unwrap(), before);
    assert_eq!(
        names(&original, &work)
            .unwrap()
            .into_iter()
            .map(|(s, id)| (s.to_owned(), id.to_owned()))
            .collect::<Vec<_>>(),
        names_before
    );
    original.records[2].revision += 1;
    assert_ne!(fingerprint(&original, &work).unwrap(), before);
    let retained = facts(
        Some(&original),
        &super::super::period::resolve(&period, &work).unwrap(),
        &work,
    )
    .unwrap()
    .unwrap();
    assert_eq!(retained.leaned_on.unwrap().len(), 3);
    let names_len = names(&original, &work).unwrap().len();
    original.records.remove(2);
    assert_eq!(names(&original, &work).unwrap().len(), names_len - 1);
    assert_ne!(fingerprint(&original, &work).unwrap(), before);
}
