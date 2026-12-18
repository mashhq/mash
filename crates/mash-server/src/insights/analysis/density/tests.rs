use super::*;
#[path = "bounds.rs"]
mod bounds;
#[path = "fixtures.rs"]
mod fixtures;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Migration {
    name: String,
    labels: Vec<Option<usize>>,
    python_labels: Vec<i64>,
    changed_rows: Vec<usize>,
    reason: String,
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        cancelled: signal,
        deadline: Instant::now() + Duration::from_secs(30),
        max_bytes: 64 * 1024 * 1024,
    }
}

#[test]
fn insights_density_matches_actual_sklearn_phases_and_versioned_tie_cases() {
    assert!(RECIPE.contains("stable-discovery-edge-ties"));
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = fixtures::load();
    assert_eq!(cases.len(), 33);
    let migrations: Vec<Migration> = serde_json::from_str(include_str!("migrations.json")).unwrap();
    let mut migrations: BTreeMap<_, _> = migrations
        .into_iter()
        .map(|case| (case.name.clone(), case))
        .collect();
    let mut missing = Vec::new();
    for case in cases {
        let data = case.data();
        let actual = fit(&data, case.min_cluster_size, case.min_samples, &work);
        let Some(expected) = &case.expected else {
            assert!(matches!(actual, Err(Error::Invalid(_))), "{}", case.name);
            continue;
        };
        fixtures::phases(&data, &case, &work);
        let actual = actual.unwrap();
        let reference: Vec<_> = expected
            .labels
            .iter()
            .map(|value| usize::try_from(*value).ok())
            .collect();
        if actual.labels == reference {
            assert!(
                !migrations.contains_key(&case.name),
                "obsolete migration {}",
                case.name
            );
        } else {
            assert!(
                expected.mst_sorted.windows(2).any(|pair| pair[0]
                    .native()
                    .distance
                    .total_cmp(&pair[1].native().distance)
                    .is_eq()),
                "{} differs without equal-weight MST ties",
                case.name
            );
            if let Some(migration) = migrations.remove(&case.name) {
                assert!(migration.reason.contains("stable MST discovery"));
                assert_eq!(migration.python_labels, expected.labels);
                let changed: Vec<_> = actual
                    .labels
                    .iter()
                    .zip(&reference)
                    .enumerate()
                    .filter(|(_, (actual, expected))| actual != expected)
                    .map(|(row, _)| row)
                    .collect();
                assert_eq!(changed, migration.changed_rows);
                assert_eq!(actual.labels, migration.labels, "{}", case.name);
            } else {
                println!(
                    "RUST_DENSITY_MIGRATION={}",
                    serde_json::json!({"name":case.name,"labels":actual.labels,
                    "reason":"Rust-v1 stable MST discovery ties; original Python labels retained in goldens.json"})
                );
                missing.push(case.name);
            }
        }
    }
    assert!(migrations.is_empty(), "unused migration");
    assert!(
        missing.is_empty(),
        "unrecorded Rust-v1 tie migrations: {missing:?}"
    );
}

#[test]
fn insights_density_eom_retains_parent_on_equal_stability_and_excludes_root() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut tree = vec![
        tree::Branch {
            parent: 8,
            child: 9,
            lambda: 0.5,
            size: 4,
        },
        tree::Branch {
            parent: 8,
            child: 10,
            lambda: 0.5,
            size: 4,
        },
        tree::Branch {
            parent: 9,
            child: 11,
            lambda: 1.0,
            size: 2,
        },
        tree::Branch {
            parent: 9,
            child: 12,
            lambda: 1.0,
            size: 2,
        },
    ];
    for point in 4..8 {
        tree.push(tree::Branch {
            parent: 10,
            child: point,
            lambda: 1.0,
            size: 1,
        });
    }
    for point in 0..4 {
        tree.push(tree::Branch {
            parent: if point < 2 { 11 } else { 12 },
            child: point,
            lambda: 1.5,
            size: 1,
        });
    }
    assert_eq!(
        select::labels(&tree, 8, &work).unwrap(),
        vec![
            Some(0),
            Some(0),
            Some(0),
            Some(0),
            Some(1),
            Some(1),
            Some(1),
            Some(1)
        ]
    );
}
