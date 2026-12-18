//! Only the measured three symmetric NMF ordering migrations; no row sorting.
use super::{AnalysisResult, Work, cases, prepared, semantic};
use crate::insights::analysis::topics::discover;
use mash_protocol::{analytics::Scalar, insights::analysis::UnitRef};
use serde::Deserialize;

#[derive(Deserialize)]
struct Migration {
    case: String,
    topic: usize,
    python_representatives: Vec<UnitRef>,
    native_representatives: Vec<UnitRef>,
    python_terms: Vec<String>,
    native_terms: Vec<String>,
    evidence_rows: Vec<usize>,
    evidence_column: usize,
    native_evidence_bits: Vec<u64>,
    python_evidence_bits: Vec<u64>,
    reason: String,
}

pub(super) fn apply(name: &str, expected: &mut AnalysisResult, work: &Work<'_>) {
    let migrations: Vec<Migration> = serde_json::from_str(include_str!("migrations.json")).unwrap();
    assert_eq!(
        migrations
            .iter()
            .map(|row| row.case.as_str())
            .collect::<Vec<_>>(),
        ["nmf-keep-all", "nmf-keep-some", "nmf-threshold-equality"]
    );
    let Some(migration) = migrations.into_iter().find(|row| row.case == name) else {
        return;
    };
    assert!(migration.reason.contains("one-ULP"));
    verify(&migration, work);
    migrate(expected, migration);
}

fn verify(migration: &Migration, work: &Work<'_>) {
    let name = migration.case.as_str();
    // Refit actual synthetic inputs to prove the measured evidence tie remains;
    // no fabricated factors and no serialized decimal-rounding allowance here.
    let case = cases().into_iter().find(|case| case.name == name).unwrap();
    let inputs = semantic::inputs(
        prepared(case.prepared),
        &case.options,
        case.batch.as_ref(),
        work,
    )
    .unwrap();
    let contents: Vec<_> = inputs
        .prepared
        .units
        .into_iter()
        .map(|unit| unit.content)
        .collect();
    let fit = discover::fit(
        &contents,
        case.options.controls.topic_algorithm,
        2,
        case.options.seed,
        work,
    )
    .unwrap();
    let native: Vec<_> = migration
        .evidence_rows
        .iter()
        .map(|row| fit.evidence.row(*row)[migration.evidence_column].to_bits())
        .collect();
    assert_eq!(
        native, migration.native_evidence_bits,
        "{name}: exact native tie evidence"
    );
    let minimum = *native
        .iter()
        .chain(&migration.python_evidence_bits)
        .min()
        .unwrap();
    let maximum = *native
        .iter()
        .chain(&migration.python_evidence_bits)
        .max()
        .unwrap();
    assert!(
        maximum - minimum <= 2,
        "{name}: measured evidence must remain within two ULPs"
    );
}

fn migrate(expected: &mut AnalysisResult, migration: Migration) {
    let name = migration.case.as_str();
    let AnalysisResult::Topics { topics, charts, .. } = expected else {
        panic!("topics reference")
    };
    let topic = &mut topics[migration.topic];
    assert_eq!(
        serde_json::to_value(&topic.representative_units).unwrap(),
        serde_json::to_value(migration.python_representatives).unwrap()
    );
    topic.representative_units = migration.native_representatives;
    assert_eq!(
        topic
            .terms
            .iter()
            .map(|term| &term.term)
            .collect::<Vec<_>>(),
        migration.python_terms.iter().collect::<Vec<_>>()
    );
    if migration.python_terms == migration.native_terms {
        return;
    }
    assert_eq!(name, "nmf-keep-some");
    assert_eq!(migration.topic, 0);
    assert_eq!(migration.python_terms[..8], migration.native_terms[..8]);
    assert_eq!(migration.python_terms[16..], migration.native_terms[16..]);
    // Exact prescribed permutation of the eight near-equal terms. Preserve
    // original Python weights, keyword limits, all other rows and chart hints.
    let mut python = migration.python_terms.clone();
    let mut native = migration.native_terms.clone();
    python.sort();
    native.sort();
    assert_eq!(python, native);
    let bits: Vec<_> = topic.terms[8..16]
        .iter()
        .map(|term| term.weight.to_bits())
        .collect();
    assert!(bits.iter().max().unwrap() - bits.iter().min().unwrap() <= 2);
    let previous = std::mem::take(&mut topic.terms);
    topic.terms = migration
        .native_terms
        .iter()
        .map(|name| {
            previous
                .iter()
                .find(|term| &term.term == name)
                .unwrap()
                .clone()
        })
        .collect();
    let chart = charts.get_mut("wordcloud:topic-1").unwrap();
    let previous = std::mem::take(&mut chart.rows);
    assert_eq!(previous.len(), migration.native_terms.len());
    chart.rows = migration
        .native_terms
        .iter()
        .map(|name| {
            previous
                .iter()
                .find(|row| row.first() == Some(&Scalar::Text(name.clone())))
                .unwrap()
                .clone()
        })
        .collect();
}
