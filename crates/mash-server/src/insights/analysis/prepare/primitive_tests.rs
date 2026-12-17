use super::*;
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Ack {
    text: String,
    expected: bool,
}
#[derive(Deserialize)]
struct Removed {
    text: String,
    output: String,
    count: u64,
}
#[derive(Deserialize)]
struct Phrase {
    text: String,
    output: String,
    count: u64,
    terms: Vec<String>,
}
#[derive(Deserialize)]
struct Date {
    text: String,
    milliseconds_bits: u64,
}
#[derive(Deserialize)]
struct Goldens {
    acknowledgements: Vec<Ack>,
    notices: Vec<Removed>,
    paths: Vec<Removed>,
    phrases: Vec<Phrase>,
    dates: Vec<Date>,
}

#[test]
fn insights_prepare_text_primitives_match_actual_python312_oracles() {
    let goldens: Goldens = serde_json::from_str(include_str!("primitive_goldens.json")).unwrap();
    let cancelled = AtomicBool::new(false);
    let work = Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: &cancelled,
        max_bytes: 512 * 1024 * 1024,
    };
    assert!(goldens.acknowledgements.len() > 50);
    assert!(goldens.notices.len() > 500);
    assert!(goldens.paths.len() > 500);
    assert!(goldens.phrases.len() > 50);
    for case in goldens.acknowledgements {
        assert_eq!(
            ack::is_ack(&case.text, &work).unwrap(),
            case.expected,
            "{:?}",
            case.text
        );
    }
    for case in goldens.notices {
        assert_eq!(
            notices::remove(&case.text, &work).unwrap(),
            (case.output, case.count),
            "{:?}",
            case.text
        );
    }
    let paths = clean::paths(&work).unwrap();
    for case in goldens.paths {
        assert_eq!(
            clean::remove_paths(&case.text, &paths, &work).unwrap(),
            (case.output, case.count),
            "{:?}",
            case.text
        );
    }
    for case in goldens.phrases {
        let phrases = phrases::Phrases::new(&case.terms, &work).unwrap();
        assert_eq!(
            phrases.remove(&case.text, &work).unwrap(),
            (case.output, case.count),
            "{:?} {:?}",
            case.terms,
            case.text
        );
    }
    for case in goldens.dates {
        assert_eq!(
            date_bound(Some(&case.text)).unwrap().unwrap().to_bits(),
            case.milliseconds_bits,
            "{}",
            case.text
        );
    }
}
