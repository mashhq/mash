//! Only genuine fitted PCA leaves use the pre-existing unique-basis bound.
//! The retained Linux IEEE ledger is evidence, not a cross-platform promise.
use super::*;
use mash_protocol::insights::analysis::UnitRef;

#[derive(Deserialize)]
struct Ledger {
    cases: Vec<Recorded>,
}
#[derive(Deserialize)]
struct Recorded {
    name: String,
    rows: Vec<Row>,
}
#[derive(Deserialize)]
struct Row {
    #[serde(rename = "ref")]
    reference: UnitRef,
    python_bits: [u64; 2],
    rust_linux_x86_64_bits: [u64; 2],
}

pub(super) fn compare(actual: &AnalysisResult, expected: &mut AnalysisResult, name: &str) {
    let AnalysisResult::Clusters {
        membership: actual, ..
    } = actual
    else {
        panic!("clusters")
    };
    let AnalysisResult::Clusters {
        membership: expected,
        projection,
        ..
    } = expected
    else {
        panic!("clusters")
    };
    let ledger: Ledger = serde_json::from_str(include_str!("../pca_migration.json")).unwrap();
    assert_eq!(ledger.cases.len(), 7);
    assert_eq!(
        ledger
            .cases
            .iter()
            .map(|case| case.rows.len())
            .sum::<usize>(),
        64
    );
    assert_eq!(actual.len(), expected.len());
    let recorded = ledger.cases.iter().find(|case| case.name == name);
    assert_eq!(
        recorded.is_some(),
        projection.fitted,
        "fitted PCA case {name}"
    );
    if let Some(recorded) = recorded {
        assert_eq!(recorded.rows.len(), expected.len());
        for ((actual, expected), row) in actual.iter().zip(expected).zip(&recorded.rows) {
            assert_eq!(
                serde_json::to_value(&actual.reference).unwrap(),
                serde_json::to_value(&expected.reference).unwrap()
            );
            assert_eq!(
                serde_json::to_value(&expected.reference).unwrap(),
                serde_json::to_value(&row.reference).unwrap()
            );
            let original = [expected.x.unwrap().to_bits(), expected.y.unwrap().to_bits()];
            assert_eq!(original, row.python_bits, "original IEEE evidence {name}");
            assert_ne!(row.python_bits, row.rust_linux_x86_64_bits);
            for axis in 0..2 {
                let original = f64::from_bits(row.python_bits[axis]);
                let recorded = f64::from_bits(row.rust_linux_x86_64_bits[axis]);
                assert!((original - recorded).abs() <= 1e-12);
            }
            for (a, e) in [
                (actual.x.unwrap(), expected.x.unwrap()),
                (actual.y.unwrap(), expected.y.unwrap()),
            ] {
                assert!(
                    a.is_finite() && (a - e).abs() <= 1e-12,
                    "unique-basis PCA {name}: {a} versus {e}"
                );
            }
            expected.x = actual.x;
            expected.y = actual.y;
        }
    } else {
        for (actual, expected) in actual.iter().zip(expected) {
            assert_eq!(actual.x.unwrap().to_bits(), expected.x.unwrap().to_bits());
            assert_eq!(actual.y.unwrap().to_bits(), expected.y.unwrap().to_bits());
        }
    }
}
