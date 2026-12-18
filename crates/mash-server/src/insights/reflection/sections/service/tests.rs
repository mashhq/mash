use super::*;
use mash_protocol::{
    analytics::Dataset,
    insights::reflection::{Period, memory::MemoryRows},
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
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
    input: Input,
    initial: BTreeMap<String, String>,
    output: Option<serde_json::Value>,
    error: Option<Failure>,
    generated_at: String,
    #[serde(rename = "final")]
    final_files: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct Input {
    operation: String,
    definition: Definition,
    dataset: Dataset,
    period: Period,
    memory: Option<reflection::memory::tests::input::Rows>,
    kind: Option<ReportSectionKind>,
    draft: Option<Draft>,
    model: Option<String>,
    expected_history_fingerprint: Option<String>,
    expected_memory_fingerprint: Option<String>,
    expected_source_revision: Option<String>,
}
#[derive(Deserialize)]
struct Failure {
    code: String,
}
fn corpus() -> Vec<Case> {
    serde_json::from_str::<Corpus>(include_str!("oracles.json"))
        .unwrap()
        .cases
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        max_bytes: 64 * 1024 * 1024,
        deadline: Instant::now() + Duration::from_secs(60),
        cancelled: signal,
    }
}
fn files(root: &Path) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for folder in ["reflections", "sections"] {
        if let Ok(entries) = fs::read_dir(root.join(folder)) {
            for entry in entries {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|value| value == "json") {
                    result.insert(
                        format!("{folder}/{}", path.file_name().unwrap().to_str().unwrap()),
                        fs::read_to_string(path).unwrap(),
                    );
                }
            }
        }
    }
    result
}
fn initialize(root: &Path, values: &BTreeMap<String, String>) {
    for (name, value) in values {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value).unwrap();
    }
}
fn expected_files(actual: BTreeMap<String, String>, expected: &BTreeMap<String, String>) {
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    for (name, raw) in actual {
        if name.starts_with("sections/") {
            // Typed comparison preserves the established shared optional-icon
            // serialization boundary; no changed membership/text is discarded.
            let Ok(expected) = serde_json::from_str::<
                mash_protocol::insights::document_sections::Saved,
            >(&expected[&name]) else {
                assert_eq!(raw, expected[&name], "corrupt file is retained exactly");
                continue;
            };
            let actual: mash_protocol::insights::document_sections::Saved =
                serde_json::from_str(&raw).unwrap();
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                serde_json::to_value(expected).unwrap(),
                "{name}"
            );
        } else {
            assert_eq!(
                raw, expected[&name],
                "ordinary reads preserve exact paid/cache bytes: {name}"
            );
        }
    }
}
fn code(error: &Error) -> &'static str {
    match error {
        Error::InvalidRequest => "invalid_request",
        Error::HistoryChanged => "report_history_changed",
        Error::Store(reflection::store::Error::InvalidReflection(_)) => "invalid_reflection",
        Error::Section(storage::StorageError::Invalid(_)) => "invalid_report",
        _ => panic!("unexpected error: {error:?}"),
    }
}

#[test]
fn genuine_original_section_read_adoption_and_paid_scores_compose() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut cases = corpus();
    assert_eq!(cases.len(), 17);
    let boundaries = serde_json::from_str::<Corpus>(include_str!("boundaries.json"))
        .unwrap()
        .cases;
    assert_eq!(boundaries.len(), 2);
    cases.extend(boundaries);
    for case in cases {
        let root = tempfile::tempdir().unwrap();
        initialize(root.path(), &case.initial);
        let input = case.input;
        let period = reflection::period::resolve(&input.period, &work).unwrap();
        let history = reflection::history::read(
            &input.dataset,
            &period,
            input.definition.scope.exclude_subagents,
            &work,
        )
        .unwrap();
        let memory: Option<MemoryRows> = input.memory.map(Into::into);
        let request = Inputs {
            definition: input.definition,
            history: &history,
            memory: memory.as_ref(),
            interruptions: None,
            root: root.path(),
        };
        let actual = if input.operation == "document_read" {
            read(request, &work).map(|mut page| {
                page_bytes(&mut page, &work).unwrap();
                serde_json::to_value(page).unwrap()
            })
        } else {
            section(
                request,
                Section {
                    kind: input.kind.unwrap(),
                    draft: input.draft,
                    model: input.model,
                    expected_history_fingerprint: input.expected_history_fingerprint,
                    expected_memory_fingerprint: input.expected_memory_fingerprint,
                    expected_source_revision: input.expected_source_revision,
                },
                case.generated_at,
                &work,
            )
            .map(|mut result| {
                result_bytes(&mut result, &work).unwrap();
                serde_json::to_value(result).unwrap()
            })
        };
        match (actual, case.error) {
            (Ok(actual), None) => {
                let expected = case.output.unwrap_or(serde_json::Value::Null);
                let expected = if input.operation == "document_read" {
                    serde_json::to_value(serde_json::from_value::<Page>(expected).unwrap()).unwrap()
                } else {
                    serde_json::to_value(
                        serde_json::from_value::<Option<SectionResult>>(expected).unwrap(),
                    )
                    .unwrap()
                };
                assert_eq!(actual, expected, "{}", case.name);
            }
            (Err(actual), Some(expected)) => {
                assert_eq!(code(&actual), expected.code, "{}", case.name);
            }
            (actual, expected) => panic!(
                "{}: actual={actual:?} expected_error={:?}",
                case.name,
                expected.map(|value| value.code)
            ),
        }
        expected_files(files(root.path()), &case.final_files);
    }
}

#[test]
fn section_composition_checks_work_before_any_file_change() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = corpus()
        .into_iter()
        .find(|case| case.name == "adopt")
        .unwrap();
    let period = reflection::period::resolve(&case.input.period, &work).unwrap();
    let history = reflection::history::read(&case.input.dataset, &period, true, &work).unwrap();
    for mode in [0, 1, 2] {
        let root = tempfile::tempdir().unwrap();
        initialize(root.path(), &case.initial);
        let mut bounded = Work {
            max_bytes: work.max_bytes,
            deadline: work.deadline,
            cancelled: work.cancelled,
        };
        match mode {
            0 => bounded.max_bytes = 1,
            1 => bounded.deadline = Instant::now(),
            _ => signal.store(true, Ordering::Relaxed),
        }
        let result = read(
            Inputs {
                definition: case.input.definition.clone(),
                history: &history,
                memory: None,
                interruptions: None,
                root: root.path(),
            },
            &bounded,
        );
        assert!(result.is_err());
        assert_eq!(files(root.path()), case.initial);
        signal.store(false, Ordering::Relaxed);
    }
}

#[test]
fn owned_request_and_page_spare_capacities_are_admitted_exactly() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut request = Section {
        kind: ReportSectionKind::Summary,
        draft: None,
        model: Some("fixture/model".into()),
        expected_history_fingerprint: None,
        expected_memory_fingerprint: None,
        expected_source_revision: None,
    };
    request.model.as_mut().unwrap().reserve(256 * 1024);
    let bytes = request_bytes(&mut request, &work).unwrap();
    let exact = Work {
        max_bytes: bytes,
        deadline: work.deadline,
        cancelled: &signal,
    };
    assert_eq!(request_bytes(&mut request, &exact).unwrap(), bytes);
    assert!(
        request_bytes(
            &mut request,
            &Work {
                max_bytes: bytes - 1,
                ..exact
            }
        )
        .is_err()
    );

    let expected = corpus()
        .into_iter()
        .find(|case| case.name == "read-empty")
        .unwrap()
        .output
        .unwrap();
    let mut page: Page = serde_json::from_value(expected).unwrap();
    page.sections.reserve(100);
    page.sections[0].id.reserve(256 * 1024);
    let bytes = page_bytes(&mut page, &work).unwrap();
    let exact = Work {
        max_bytes: bytes,
        deadline: work.deadline,
        cancelled: &signal,
    };
    assert_eq!(page_bytes(&mut page, &exact).unwrap(), bytes);
    assert!(
        page_bytes(
            &mut page,
            &Work {
                max_bytes: bytes - 1,
                ..exact
            }
        )
        .is_err()
    );
}

#[test]
fn adoption_holds_old_lock_while_waiting_for_section_lock() {
    let case = corpus()
        .into_iter()
        .find(|case| case.name == "adopt")
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    initialize(root.path(), &case.initial);
    mash_model::platform::durable::directory(&root.path().join("sections")).unwrap();
    let section_lock = mash_model::platform::durable::lock(&root.path().join("sections/.lock"))
        .unwrap()
        .unwrap();
    let path = root.path().to_owned();
    let handle = std::thread::spawn(move || {
        let signal = AtomicBool::new(false);
        let work = Work {
            max_bytes: 64 * 1024 * 1024,
            deadline: Instant::now() + Duration::from_secs(5),
            cancelled: &signal,
        };
        let period = reflection::period::resolve(&case.input.period, &work).unwrap();
        let history = reflection::history::read(&case.input.dataset, &period, true, &work).unwrap();
        read(
            Inputs {
                definition: case.input.definition,
                history: &history,
                memory: None,
                interruptions: None,
                root: &path,
            },
            &work,
        )
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut held = false;
    while Instant::now() < deadline {
        let lock =
            mash_model::platform::durable::lock(&root.path().join("reflections/.lock")).unwrap();
        if lock.is_none() {
            held = true;
            break;
        }
        drop(lock);
        std::thread::sleep(Duration::from_millis(1));
    }
    // Release before either assertion, so every path joins bounded work.
    drop(section_lock);
    let answer = handle.join().unwrap().unwrap();
    assert!(
        held,
        "adoption must retain the old writeup lock before its section wait"
    );
    assert_eq!(
        answer
            .sections
            .iter()
            .filter(|section| section.result.is_some())
            .count(),
        9
    );
    assert!(
        files(root.path())
            .keys()
            .all(|name| name.starts_with("sections/"))
    );
}
