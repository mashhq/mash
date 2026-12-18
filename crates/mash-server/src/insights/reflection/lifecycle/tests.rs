use super::*;
use crate::insights::reflection::{history, period, store};
use mash_protocol::{
    analytics::Dataset,
    insights::reflection::{Period, Reflection, Writeup},
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Corpus {
    code: String,
    saved_at: String,
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    dataset: Dataset,
    period: Period,
    fingerprint: String,
    incoming: Option<Writeup>,
    memory: Option<super::super::memory::tests::input::Rows>,
    before: BTreeMap<String, String>,
    after: BTreeMap<String, String>,
    #[serde(deserialize_with = "reflection")]
    result: Reflection,
    #[serde(deserialize_with = "cached")]
    cached: Option<Reflection>,
}
fn reflection<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<Reflection, D::Error> {
    match mash_protocol::insights::analysis_result::Result::deserialize(decoder)? {
        mash_protocol::insights::analysis_result::Result::ReflectionResult(value) => Ok(*value),
        _ => Err(serde::de::Error::custom(
            "expected the actual reflection_result envelope",
        )),
    }
}
fn cached<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<Option<Reflection>, D::Error> {
    Option::<mash_protocol::insights::analysis_result::Result>::deserialize(decoder)?
        .map(|value| match value {
            mash_protocol::insights::analysis_result::Result::ReflectionResult(value) => Ok(*value),
            _ => Err(serde::de::Error::custom(
                "expected the actual reflection_result envelope",
            )),
        })
        .transpose()
}
fn corpus() -> Corpus {
    serde_json::from_str(include_str!("goldens.json")).unwrap()
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 128 * 1024 * 1024,
    }
}
fn seed(root: &std::path::Path, files: &BTreeMap<String, String>, work: &Work<'_>) -> store::Store {
    let store = store::Store::open(root, None, work).unwrap();
    for (name, raw) in files {
        std::fs::write(root.join("reflections").join(name), raw).unwrap();
    }
    store
}

#[test]
fn genuine_original_saved_writeup_judgments() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus = corpus();
    assert_eq!(corpus.cases.len(), 14);
    for case in corpus.cases {
        let temporary = tempfile::tempdir().unwrap();
        let store = seed(temporary.path(), &case.before, &work);
        let period = period::resolve(&case.period, &work).unwrap();
        let history = history::read(&case.dataset, &period, true, &work).unwrap();
        let memory = case.memory.map(Into::into);
        let judge = Judging {
            store: Some(&store),
            nodes: None,
            history: &history,
            facts: &case.result.context,
            memory: memory.as_ref(),
            fingerprint: Some(&case.fingerprint),
            saved_at: &corpus.saved_at,
        };
        let actual = judge
            .run(case.incoming, &work)
            .unwrap()
            .with_context((*case.result.context).clone());
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(&case.result).unwrap(),
            "{}",
            case.name
        );
        let actual = store.get(None, &period, &work).unwrap();
        let expected = case
            .after
            .iter()
            .find(|(name, _)| !name.ends_with(".facts.json") && !name.ends_with(".scores.json"))
            // Shared wire types omit absent icons; Python writes explicit nulls.
            // Decode both through the supported typed saved-file contract.
            .map(|(_, raw)| serde_json::from_str::<store::SavedReflection>(raw).unwrap())
            .map(|saved| serde_json::to_value(saved).unwrap());
        assert_eq!(
            actual.map(|saved| serde_json::to_value(saved).unwrap()),
            expected,
            "saved {}",
            case.name
        );
    }
}

#[test]
fn stopped_or_underfunded_judgment_never_deletes_or_replaces_saved_prose() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus = corpus();
    let case = corpus
        .cases
        .into_iter()
        .find(|case| case.name == "removed-chat")
        .unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path(), &case.before, &work);
    let period = period::resolve(&case.period, &work).unwrap();
    let history = history::read(&case.dataset, &period, true, &work).unwrap();
    let judge = Judging {
        store: Some(&store),
        nodes: None,
        history: &history,
        facts: &case.result.context,
        memory: None,
        fingerprint: Some(&case.fingerprint),
        saved_at: &corpus.saved_at,
    };
    assert!(
        judge
            .run(
                None,
                &Work {
                    max_bytes: 0,
                    ..work
                }
            )
            .is_err()
    );
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(judge.run(None, &work).is_err());
    signal.store(false, std::sync::atomic::Ordering::Relaxed);
    for (name, raw) in case.before {
        assert_eq!(
            std::fs::read_to_string(temporary.path().join("reflections").join(name)).unwrap(),
            raw
        );
    }
}

#[test]
fn invalid_writer_and_format_never_replace_a_saved_writeup() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus = corpus();
    let case = corpus
        .cases
        .into_iter()
        .find(|case| case.name == "unchanged")
        .unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path(), &case.before, &work);
    let period = period::resolve(&case.period, &work).unwrap();
    let history = history::read(&case.dataset, &period, true, &work).unwrap();
    let judge = Judging {
        store: Some(&store),
        nodes: None,
        history: &history,
        facts: &case.result.context,
        memory: None,
        fingerprint: Some(&case.fingerprint),
        saved_at: &corpus.saved_at,
    };
    let mut writeup = *case.result.writeup.unwrap();
    writeup.generated_by.via = mash_protocol::insights::reflection::Via::Agent;
    assert!(matches!(
        judge.run(
            Some(writeup.clone()),
            &Work {
                max_bytes: 0,
                ..work
            }
        ),
        Err(Error::Store(store::Error::Work(topics::Error::Budget))
            | Error::History(super::super::Error::Work(topics::Error::Budget)))
    ));
    assert!(matches!(
        judge.run(Some(writeup.clone()), &work),
        Err(Error::Checks(checks::Error::InvalidWriteup(_)))
    ));
    writeup.generated_by.via = mash_protocol::insights::reflection::Via::Mashy;
    writeup.format_version = 3;
    assert!(matches!(
        judge.run(Some(writeup), &work),
        Err(Error::Checks(checks::Error::InvalidWriteup(_)))
    ));
    for (name, raw) in case.before {
        assert_eq!(
            std::fs::read_to_string(temporary.path().join("reflections").join(name)).unwrap(),
            raw
        );
    }
}

#[test]
fn genuine_original_cached_writeup_states_and_invalidation() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus = corpus();
    for case in corpus.cases {
        let temporary = tempfile::tempdir().unwrap();
        let store = seed(temporary.path(), &case.after, &work);
        let period = period::resolve(&case.period, &work).unwrap();
        let mut cache = Cache {
            store: &store,
            nodes: None,
            period: &period,
            fingerprint: &case.fingerprint,
            code: &corpus.code,
        };
        assert_eq!(
            serde_json::to_value(cache.read(&work).unwrap()).unwrap(),
            serde_json::to_value(&case.cached).unwrap(),
            "{}",
            case.name
        );
        cache.fingerprint = "different canonical history";
        assert!(cache.read(&work).unwrap().is_none());
        cache.fingerprint = &case.fingerprint;
        cache.code = "different code";
        assert!(cache.read(&work).unwrap().is_none());
    }
}
