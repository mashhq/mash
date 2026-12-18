use super::*;
mod boundaries;
use crate::insights::reflection::{facts, history, period, topics};
use mash_protocol::{analytics::Dataset, insights::reflection::Period};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const FIRST: &str = "2026-12-17T00:00:00+00:00";
const LATER: &str = "2026-12-17T01:00:00+00:00";

#[derive(Deserialize)]
struct Corpus {
    joins: Vec<Join>,
    boundary: Boundary,
    phases: Vec<Phase>,
    late_failure: LateFailure,
}
#[derive(Deserialize)]
struct Join {
    name: String,
    earlier: Option<Pushback>,
    incoming: Pushback,
    expected: Pushback,
}
#[derive(Deserialize)]
struct Boundary {
    count: usize,
    sha256: String,
}
#[derive(Deserialize)]
struct Phase {
    name: String,
    dataset: Dataset,
    period: Period,
    incoming: Pushback,
    corrupt: bool,
    held: Pushback,
    digest: String,
    first: String,
    read: Pushback,
    read_digest: String,
    after_read: String,
    settled: Pushback,
    settled_digest: String,
    after_settle: String,
}
#[derive(Deserialize)]
struct LateFailure {
    error: String,
    paid_file: String,
}
fn corpus() -> Corpus {
    serde_json::from_str(include_str!("goldens.json")).unwrap()
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(60),
        cancelled: signal,
        max_bytes: 128 * 1024 * 1024,
    }
}
fn file(directory: &Path, period: &Resolved, work: &Work<'_>) -> PathBuf {
    directory
        .join("reflections")
        .join(format!("{}.scores.json", period.key(None, work).unwrap()))
}
fn same(a: &Pushback, b: &Pushback, name: &str) {
    assert_eq!(
        serde_json::to_value(a).unwrap(),
        serde_json::to_value(b).unwrap(),
        "{name}"
    );
}

#[test]
fn genuine_original_join_preserves_order_duplicates_source_identity_and_metadata() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus = corpus();
    assert_eq!(corpus.joins.len(), 7);
    for case in corpus.joins {
        let actual = join(case.earlier.as_ref(), &case.incoming, &work).unwrap();
        same(&actual, &case.expected, &case.name);
    }
}

#[test]
fn genuine_original_twelve_thousand_boundary_retains_exact_ordered_score_bytes() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus = corpus();
    let mut old = corpus.joins[1].earlier.clone().unwrap();
    let template = old.scores[0].clone();
    old.scores = (0..12_000)
        .map(|index| {
            let mut score = template.clone();
            score.reference.message_id = format!("old-{index}");
            score
        })
        .collect();
    let mut new = old.clone();
    new.scores = vec![template.clone(), template];
    new.scores[0].reference.message_id = "new".into();
    new.scores[1].reference.message_id = "old-0".into();
    let actual = join(Some(&old), &new, &work).unwrap();
    assert_eq!(actual.scores.len(), corpus.boundary.count);
    assert_eq!(
        crate::insights::reflection::hex(&Sha256::digest(serde_json::to_vec(&actual).unwrap())),
        corpus.boundary.sha256
    );
}

#[test]
fn genuine_keep_plain_read_and_incoming_settle_match_original_files_and_digests() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus = corpus();
    assert_eq!(corpus.phases.len(), 5);
    for case in corpus.phases {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(directory.path(), None, &work).unwrap();
        let period = period::resolve(&case.period, &work).unwrap();
        let file = file(directory.path(), &period, &work);
        if case.corrupt {
            fs::write(&file, b"not-json").unwrap();
        }
        let held = kept(
            Some(&store),
            None,
            &period,
            Some(&case.incoming),
            &FIRST.into(),
            &work,
        )
        .unwrap()
        .unwrap();
        same(&held.pushback, &case.held, &case.name);
        assert_eq!(
            held.digest.as_deref(),
            Some(case.digest.as_str()),
            "{}",
            case.name
        );
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            case.first,
            "{}",
            case.name
        );
        let read = kept(Some(&store), None, &period, None, &LATER.into(), &work)
            .unwrap()
            .unwrap();
        same(&read.pushback, &case.read, &case.name);
        assert_eq!(read.digest.as_deref(), Some(case.read_digest.as_str()));
        assert_eq!(fs::read_to_string(&file).unwrap(), case.after_read);
        let history = history::read(&case.dataset, &period, true, &work).unwrap();
        let core = facts::prepare(&history, &work).unwrap();
        let found = friction::candidates(&history, &core, &work).unwrap();
        let settled =
            settle_incoming(&store, None, &period, held, &found, &LATER.into(), &work).unwrap();
        same(&settled.pushback, &case.settled, &case.name);
        assert_eq!(
            settled.digest.as_deref(),
            Some(case.settled_digest.as_str())
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), case.after_settle);
    }
}

#[test]
fn actual_later_canonical_cancellation_leaves_the_same_paid_file_as_original_failure() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut corpus = corpus();
    assert_eq!(corpus.late_failure.error, "invalid_writeup");
    let case = corpus.phases.remove(0);
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path(), None, &work).unwrap();
    let period = period::resolve(&case.period, &work).unwrap();
    let held = kept(
        Some(&store),
        None,
        &period,
        Some(&case.incoming),
        &FIRST.into(),
        &work,
    )
    .unwrap()
    .unwrap();
    signal.store(true, Ordering::Relaxed);
    assert!(matches!(
        history::read(&case.dataset, &period, true, &work),
        Err(crate::insights::reflection::Error::Work(
            topics::Error::Cancelled
        ))
    ));
    signal.store(false, Ordering::Relaxed);
    assert_eq!(
        fs::read_to_string(file(directory.path(), &period, &work)).unwrap(),
        corpus.late_failure.paid_file
    );
    let read = kept(Some(&store), None, &period, None, &LATER.into(), &work)
        .unwrap()
        .unwrap();
    same(&read.pushback, &held.pushback, "paid after later failure");
    assert_eq!(read.digest, held.digest);
}
