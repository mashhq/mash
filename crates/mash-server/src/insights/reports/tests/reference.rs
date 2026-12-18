//! Actual unchanged Python `Definition` and `ReportStore` outcomes.
use super::*;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct References {
    cases: Vec<Case>,
    list_order: Vec<String>,
    disk: BTreeMap<String, String>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    input: serde_json::Value,
    accepted: bool,
    definition: Option<serde_json::Value>,
}

fn references() -> References {
    serde_json::from_str(include_str!("../oracles.json")).unwrap()
}

#[test]
fn report_definition_matches_genuine_python_shape_and_defaults() {
    check_definitions(references().cases);
}

#[test]
fn explicit_nulls_match_separate_genuine_python_observations() {
    #[derive(Deserialize)]
    struct Nulls {
        cases: Vec<Case>,
    }
    let reference: Nulls = serde_json::from_str(include_str!("../nulls.json")).unwrap();
    check_definitions(reference.cases);
}

fn check_definitions(cases: Vec<Case>) {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for case in cases {
        let native = serde_json::from_value::<Definition>(case.input)
            .map_err(|_| ())
            .and_then(|value| {
                validate(
                    &Action::Save {
                        definition: Box::new(value.clone()),
                        id: None,
                        expected_revision: None,
                    },
                    &work,
                )
                .map_err(|_| ())?;
                Ok(value)
            });
        assert_eq!(native.is_ok(), case.accepted, "{}", case.name);
        if let Ok(value) = native {
            let expected: Definition = serde_json::from_value(case.definition.unwrap()).unwrap();
            assert_eq!(
                serde_json::to_value(value).unwrap(),
                serde_json::to_value(expected).unwrap(),
                "{}",
                case.name
            );
        }
    }
}

#[test]
fn report_listing_matches_original_python_unicode_casefold_and_stable_filename_ties() {
    let reference = references();
    let temp = tempfile::tempdir().unwrap();
    for (name, body) in &reference.disk {
        std::fs::write(temp.path().join(name), body).unwrap();
    }
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let actual = store.list(&work).unwrap();
    assert_eq!(
        actual
            .iter()
            .map(|saved| saved.id.clone())
            .collect::<Vec<_>>(),
        reference.list_order
    );
    for saved in actual {
        assert!(saved.needs_refresh);
        assert!(saved.result.is_none());
    }
    for (name, body) in reference.disk {
        assert_eq!(
            std::fs::read_to_string(temp.path().join(name)).unwrap(),
            body
        );
    }
}
