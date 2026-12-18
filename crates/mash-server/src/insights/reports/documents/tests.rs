//! Genuine released Python records, calendar identities and durable mutations.
use super::*;
use mash_protocol::insights::documents::{DateRange, MonthPreset, PreparedDocument};
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

mod boundary;
mod lifecycle;
mod limits;

fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 256 * 1024 * 1024,
    }
}
fn definition() -> Definition {
    serde_json::from_str(r#"{"name":"Review","time_zone":"UTC"}"#).unwrap()
}
fn reference() -> serde_json::Value {
    serde_json::from_str(include_str!("oracles.json")).unwrap()
}

#[test]
fn document_actions_match_genuine_public_python_schema() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let references: serde_json::Value = serde_json::from_str(include_str!("actions.json")).unwrap();
    for case in references["cases"].as_array().unwrap() {
        let native = serde_json::from_value::<mash_protocol::insights::documents::Action>(
            case["input"].clone(),
        )
        .map_err(|_| ())
        .and_then(|value| {
            validate(&value, &work).map_err(|_| ())?;
            Ok(value)
        });
        assert_eq!(
            native.is_ok(),
            case["accepted"].as_bool().unwrap(),
            "{}",
            case["name"]
        );
        if let Ok(value) = native {
            let expected: mash_protocol::insights::documents::Action =
                serde_json::from_value(case["value"].clone()).unwrap();
            assert_eq!(
                serde_json::to_value(value).unwrap(),
                serde_json::to_value(expected).unwrap(),
                "{}",
                case["name"]
            );
        }
    }
}

#[test]
fn document_list_matches_genuine_unicode_casefold_and_filename_ties() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let references: serde_json::Value = serde_json::from_str(include_str!("actions.json")).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    for (name, body) in references["disk"].as_object().unwrap() {
        std::fs::write(store.directory.join(name), body.as_str().unwrap()).unwrap();
    }
    let rows = store.list(&work).unwrap();
    assert_eq!(
        serde_json::to_value(rows.iter().map(|value| &value.id).collect::<Vec<_>>()).unwrap(),
        references["order"]
    );
    for (name, body) in references["disk"].as_object().unwrap() {
        assert_eq!(
            std::fs::read_to_string(store.directory.join(name)).unwrap(),
            body.as_str().unwrap()
        );
    }
}

#[test]
fn document_definitions_and_nulls_match_original_python() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for case in reference()["definitions"].as_array().unwrap() {
        let native = serde_json::from_value::<Definition>(case["input"].clone())
            .map_err(|_| ())
            .and_then(|mut value| {
                shape::canonical(&mut value, &work).map_err(|_| ())?;
                Ok(value)
            });
        assert_eq!(
            native.is_ok(),
            case["accepted"].as_bool().unwrap(),
            "{}",
            case["name"]
        );
        if let Ok(value) = native {
            // Compare through the actual shared wire decoder, which omits absent
            // topics/subjects on output for protocol compatibility.
            let expected: Definition = serde_json::from_value(case["value"].clone()).unwrap();
            assert_eq!(
                serde_json::to_value(value).unwrap(),
                serde_json::to_value(expected).unwrap(),
                "{}",
                case["name"]
            );
        }
    }
}

#[derive(Deserialize)]
struct Calendar {
    name: String,
    range: DateRange,
    time_zone: String,
    now: String,
    accepted: bool,
    #[serde(default)]
    period: Option<mash_protocol::insights::reflection::Period>,
    #[serde(default)]
    identity: Option<[String; 3]>,
    #[serde(default)]
    bounds_ms: Option<(i64, i64)>,
    #[serde(default)]
    scope_key: Option<String>,
    #[serde(default)]
    definition: Option<Definition>,
}
#[test]
fn document_calendars_match_original_midnights_dst_year_edges_and_keys() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for case in reference()["calendars"].as_array().unwrap() {
        let case: Calendar = serde_json::from_value(case.clone()).unwrap();
        let actual = resolve(
            &case.range,
            &case.time_zone,
            case.now.parse().unwrap(),
            &work,
        );
        assert_eq!(
            actual.is_ok(),
            case.accepted,
            "{}: {:?}",
            case.name,
            actual.as_ref().err()
        );
        if let Ok(actual) = actual {
            assert_eq!(
                serde_json::to_value(&actual.original).unwrap(),
                serde_json::to_value(case.period.unwrap()).unwrap(),
                "{}",
                case.name
            );
            assert_eq!(actual.identity, case.identity.unwrap(), "{}", case.name);
            assert_eq!(actual.bounds_ms, case.bounds_ms.unwrap(), "{}", case.name);
            assert_eq!(
                scope_key(&case.definition.unwrap(), &actual, &work).unwrap(),
                case.scope_key.unwrap(),
                "{}",
                case.name
            );
        }
    }
}

#[test]
fn month_presets_match_complete_original_python_and_do_not_write() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for case in reference()["presets"].as_array().unwrap() {
        let preset: MonthPreset = serde_json::from_value(case["preset"].clone()).unwrap();
        let actual = month(&preset, "2026-12-18T12:00:00Z".parse().unwrap(), &work).unwrap();
        let expected: PreparedDocument = serde_json::from_value(case.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
}
