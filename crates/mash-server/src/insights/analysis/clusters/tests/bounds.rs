use super::*;
use crate::insights::analysis::topics::matrix::Dense;

#[test]
fn native_clusters_borrowed_batch_capacity_and_metadata_are_admitted() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let mut case = cases().remove(0);
    let prepared = prepared(case.prepared);
    let batch = case.batch.as_mut().unwrap();
    let original =
        super::super::bounds::admit(&prepared, &case.options, batch, &run(), &work).unwrap();
    batch.vectors[0].values.reserve_exact(1_000_000);
    batch.model.reserve_exact(1_000_000);
    let actual =
        super::super::bounds::admit(&prepared, &case.options, batch, &run(), &work).unwrap();
    // At least the real numeric allocation plus borrowed/output model copies.
    assert!(actual >= original + 10_000_000);
    work.max_bytes = original + 4_000_000;
    assert_eq!(
        code(&fit(prepared, case.options, Some(batch), run(), &work).unwrap_err()),
        "analysis_budget"
    );
}

#[test]
fn native_clusters_near_distinct_rows_remain_distinct_and_fixed_cap_is_validated() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut vectors = Dense::zeros(2, 2, &work).unwrap();
    vectors.values.copy_from_slice(&[1.0, 1e-9, 1.0, -1e-9]);
    let mut options = cases().remove(0).options;
    options.group_count = GroupCount::Fixed(2);
    let fitted = grouping::fit(&vectors, &options, &work).unwrap();
    assert_ne!(fitted.labels[0], fitted.labels[1]);
    let mut case = cases().remove(0);
    case.options.group_count = GroupCount::Fixed(51);
    assert_eq!(
        code(
            &fit(
                prepared(case.prepared),
                case.options,
                case.batch.as_ref(),
                run(),
                &work
            )
            .unwrap_err()
        ),
        "invalid_request"
    );
}
