use super::*;
use crate::insights::reflection::{history, memory::tests::input, period};
use mash_protocol::{
    analytics::Dataset,
    insights::{
        document_sections::{Saved, SectionResult},
        reflection::{Period, memory::MemoryRows},
    },
};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Deserialize)]
struct Lifecycle {
    cases: Vec<Journey>,
}
#[derive(Deserialize)]
struct ContextCase {
    facts: mash_protocol::insights::reflection::Context,
}
#[derive(Deserialize)]
struct ContextCorpus {
    cases: Vec<ContextCase>,
}
#[derive(Deserialize)]
struct Journey {
    name: String,
    scope_key: String,
    dataset: Dataset,
    period: Period,
    memory: Option<input::Rows>,
    saved: Saved,
    before: BTreeMap<String, String>,
    after: BTreeMap<String, String>,
    result: Option<SectionResult>,
}
fn lifecycle() -> Lifecycle {
    serde_json::from_str(include_str!("../store-goldens.json")).unwrap()
}
pub(super) fn files(path: &Path) -> BTreeMap<String, String> {
    fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| {
            (
                path.file_name().unwrap().to_str().unwrap().to_owned(),
                fs::read_to_string(path).unwrap(),
            )
        })
        .collect()
}

#[test]
fn original_python_section_lifecycle_keeps_only_supported_prose() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let cases = lifecycle().cases;
    assert_eq!(cases.len(), 10);
    for case in cases {
        let temporary = tempfile::tempdir().unwrap();
        let store = Store::open(temporary.path(), &work).unwrap();
        for (name, raw) in &case.before {
            fs::write(store.directory.join(name), raw).unwrap();
        }
        let period = period::resolve(&case.period, &work).unwrap();
        let history = history::read(&case.dataset, &period, true, &work).unwrap();
        let memory: Option<MemoryRows> = case.memory.map(Into::into);
        let sources = super::super::lifecycle::Sources {
            history: &history,
            memory: memory.as_ref(),
        };
        let result = store
            .get(&case.scope_key, case.saved.content.kind(), &sources, &work)
            .unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::to_value(case.result).unwrap(),
            "{}",
            case.name
        );
        assert_eq!(
            files(&store.directory),
            case.after,
            "{}: retained files",
            case.name
        );
    }
}

#[test]
fn native_section_save_uses_canonical_counts_and_original_disk_identity() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let case = lifecycle().cases.remove(0);
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path(), &work).unwrap();
    let period = period::resolve(&case.period, &work).unwrap();
    let history = history::read(&case.dataset, &period, true, &work).unwrap();
    let sources = super::super::lifecycle::Sources {
        history: &history,
        memory: None,
    };
    // The genuine section-validation reference uses the same synthetic November.
    let mut contexts: ContextCorpus =
        serde_json::from_str(include_str!("../../goldens.json")).unwrap();
    let saved = store
        .save(
            &case.scope_key,
            &sources,
            (case.saved.content.clone(), case.saved.provenance.clone()),
            &contexts.cases.remove(0).facts,
            &work,
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(&saved).unwrap(),
        serde_json::to_value(case.saved).unwrap()
    );
    let actual = files(&store.directory);
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        case.before.keys().collect::<Vec<_>>()
    );
    for (name, raw) in actual {
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&raw).unwrap(),
            serde_json::from_str::<serde_json::Value>(&case.before[&name]).unwrap()
        );
    }
}
