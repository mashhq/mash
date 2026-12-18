//! Shared Unicode and cooperative-work guarantees survive numerical retirement.
use super::{Error, Work, matrix::Dense, unicode};
use std::{
    collections::BTreeMap,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
fn work(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled,
        max_bytes: 512 * 1024 * 1024,
    }
}
#[test]
fn normalization_matches_every_python312_unicode15_scalar() {
    #[derive(serde::Deserialize)]
    struct Unicode {
        unicode_version: String,
        nfkd_without_combining: Vec<(u32, String)>,
    }
    let oracle: Unicode =
        serde_json::from_str(include_str!("tests/unicode15_normalization.json")).unwrap();
    assert_eq!(oracle.unicode_version, "15.0.0");
    let changes: BTreeMap<_, _> = oracle.nfkd_without_combining.into_iter().collect();
    let casefold: BTreeMap<u32, String> =
        serde_json::from_str::<Vec<(u32, String)>>(include_str!("tests/unicode15_casefold.json"))
            .unwrap()
            .into_iter()
            .collect();
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut actual = String::new();
    for code in 0..=0x0010_ffff {
        let Some(value) = char::from_u32(code) else {
            continue;
        };
        actual.clear();
        unicode::stripped(value, &mut actual);
        assert_eq!(
            actual,
            changes
                .get(&code)
                .cloned()
                .unwrap_or_else(|| value.to_string()),
            "U+{code:04X}"
        );
        assert_eq!(
            unicode::casefold(&value.to_string(), &work).unwrap(),
            casefold
                .get(&code)
                .cloned()
                .unwrap_or_else(|| value.to_string()),
            "casefold U+{code:04X}"
        );
    }
    assert_eq!(
        unicode::casefold("Straße İΣς \u{212a} ﬃ", &work).unwrap(),
        "strasse i\u{307}σσ k ffi"
    );
    assert_eq!(
        unicode::prepare("ΟΣ ΟΣΑ AΣ' Σ İ \u{212a} 𐐀", &work).unwrap(),
        "ος οσα aς' σ i k 𐐨"
    );
    assert_eq!(
        unicode::lower("ΟΣ ΟΣΑ İ Café 𐐀", &work).unwrap(),
        "ος οσα i\u{307} café 𐐨"
    );
    assert!(unicode::word('²'));
    assert_ne!(unicode::alnum_ranges(), []);
    assert_eq!(unicode::simple_lower('İ'), 'i');
    assert_eq!(unicode::simple_lower('Σ'), 'σ');
    assert!(!unicode::word('\u{0301}'));
    assert!(!unicode::word('\u{1c89}')); // Assigned after Unicode15.
}

#[test]
fn shared_work_and_dense_bounds_fail_closed() {
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    assert!(Dense::new(1, 1, vec![f64::NAN], &work).is_err());
    assert_eq!(work.elements(usize::MAX, 2), Err(Error::Budget));
    work.max_bytes = 4;
    assert!(matches!(Dense::zeros(1, 1, &work), Err(Error::Budget)));
    work.deadline = Instant::now();
    assert_eq!(work.check(), Err(Error::Deadline));
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(work.check(), Err(Error::Cancelled));
}
