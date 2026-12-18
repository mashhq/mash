use super::super::{lifecycle::Cache, period};
use super::*;
use mash_protocol::insights::{analysis_result, reflection::Period};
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
    result: analysis_result::Result,
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 128 * 1024 * 1024,
    }
}

#[test]
fn actual_native_facts_judgment_and_cache_match_fourteen_original_full_lifecycles() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus: Corpus = serde_json::from_str(include_str!("../lifecycle/goldens.json")).unwrap();
    assert_eq!(corpus.cases.len(), 14);
    for case in corpus.cases {
        let temporary = tempfile::tempdir().unwrap();
        let store = store::Store::open(temporary.path(), None, &work).unwrap();
        for (name, raw) in case.before {
            std::fs::write(temporary.path().join("reflections").join(name), raw).unwrap();
        }
        let resolved = period::resolve(&case.period, &work).unwrap();
        let measured = Measured {
            dataset: case.dataset,
            period: resolved,
            nodes: None,
            store: Some(store),
            scores: None,
            settle_incoming: false,
            memory: case.memory.map(Into::into),
            interruptions: None,
            exclude_subagents: true,
            writeup: case.incoming.map(Box::new),
            fingerprint: Some(case.fingerprint.clone()),
            code: Some(corpus.code.clone()),
            saved_at: corpus.saved_at.clone(),
        };
        let actual = measured.reflect(&work).unwrap();
        let analysis_result::Result::ReflectionResult(expected) = case.result else {
            panic!("actual reference must be reflection_result");
        };
        assert_eq!(
            serde_json::to_value(&actual).unwrap(),
            serde_json::to_value(&expected).unwrap(),
            "complete native {}",
            case.name
        );
        let store = store::Store::open(temporary.path(), None, &work).unwrap();
        let resolved = period::resolve(&case.period, &work).unwrap();
        let cache = Cache {
            store: &store,
            nodes: None,
            period: &resolved,
            fingerprint: &case.fingerprint,
            code: &corpus.code,
        };
        let hit = cache.read(&work).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(hit).unwrap(),
            serde_json::to_value(&actual).unwrap(),
            "native cached {}",
            case.name
        );
        assert!(response_bytes(&actual, &work).unwrap() > size_of::<Reflection>());
    }
}

#[test]
fn actual_native_prompt_reads_reuse_only_matching_scores_and_never_prune_files() {
    #[derive(Deserialize)]
    struct PromptCorpus {
        cases: Vec<PromptCase>,
    }
    #[derive(Deserialize)]
    struct PromptCase {
        name: String,
        dataset: Dataset,
        period: Period,
        files: BTreeMap<String, String>,
        store: bool,
        scorer: Option<String>,
        limit: u32,
        expected: mash_protocol::insights::reflection::Candidates,
    }
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let corpus: PromptCorpus = serde_json::from_str(include_str!("prompts_goldens.json")).unwrap();
    assert_eq!(corpus.cases.len(), 7);
    for case in corpus.cases {
        let temporary = tempfile::tempdir().unwrap();
        let store = store::Store::open(temporary.path(), None, &work).unwrap();
        for (name, raw) in &case.files {
            std::fs::write(temporary.path().join("reflections").join(name), raw).unwrap();
        }
        let measured = Measured {
            dataset: case.dataset,
            period: period::resolve(&case.period, &work).unwrap(),
            nodes: None,
            store: case.store.then_some(store),
            scores: None,
            settle_incoming: false,
            memory: None,
            interruptions: None,
            exclude_subagents: true,
            writeup: None,
            fingerprint: None,
            code: None,
            saved_at: "unused on prompt read".into(),
        };
        let actual = measured
            .prompts(case.limit, case.scorer.as_deref(), &work)
            .unwrap();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(case.expected).unwrap(),
            "{}",
            case.name
        );
        for (name, raw) in case.files {
            assert_eq!(
                std::fs::read_to_string(temporary.path().join("reflections").join(name)).unwrap(),
                raw
            );
        }
    }
}
