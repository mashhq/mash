use super::*;

#[test]
fn kmeans_nine_feature_euclidean_inertia_and_mean() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut input = Dense::zeros(2, 9, &work).unwrap();
    input.values.copy_from_slice(&[
        -1.0, -2.0, -3.0, -4.0, -5.0, -6.0, -7.0, -8.0, -9.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0,
        8.0, 9.0,
    ]);
    let result = fit(&input, 1, 42, &work).unwrap();
    assert_eq!(result.labels, [0, 0]);
    assert_eq!(result.centers.values, [0.0; 9]);
    // Two rows at squared distance 1² + ... + 9² = 285 from their mean.
    assert_eq!(result.inertia, 570.0);
    assert_eq!(result.iterations, 2);
    assert!(matches!(
        Dense::new(2, 9, input.values, &work),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn kmeans_empty_relocation_moves_sums_and_keeps_labels() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut input = Dense::zeros(10, 1, &work).unwrap();
    input
        .values
        .copy_from_slice(&[-10.0, -9.5, -9.0, -8.5, -8.0, -1.0, 1.0, 9.0, 9.5, 10.0]);
    let mut state = Workspace::new(&input, 3, &work).unwrap();
    state.input.values.copy_from_slice(&input.values);
    state.centers.values.fill(-10.0);
    state.next.values.copy_from_slice(&[-16.5, -10.0, -10.0]);
    state.weights.copy_from_slice(&[10.0, 0.0, 0.0]);
    lloyd::relocate(&mut state, &work).unwrap();
    assert_eq!(state.weights, [8.0, 1.0, 1.0]);
    assert_eq!(state.next.values, [-36.0, 10.0, 9.5]);
    assert_eq!(state.labels, [0; 10]);
}

#[test]
fn kmeans_every_work_phase_refuses_expired_or_cancelled_work() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let input = Dense::zeros(8, 3, &work).unwrap();
    let mut state = Workspace::new(&input, 2, &work).unwrap();
    let mut random = RandomState::new(0);
    work.deadline = Instant::now();
    assert_eq!(state.prepare(&input, 1e-4, &work), Err(Error::Deadline));
    assert_eq!(
        state.initialize(None, &mut random, &work),
        Err(Error::Deadline)
    );
    assert_eq!(
        lloyd::run(&mut state, 300, 1e-4, &work),
        Err(Error::Deadline)
    );
    work.deadline = Instant::now() + Duration::from_secs(30);
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(state.prepare(&input, 1e-4, &work), Err(Error::Cancelled));
    assert_eq!(
        state.initialize(None, &mut random, &work),
        Err(Error::Cancelled)
    );
    assert_eq!(
        lloyd::run(&mut state, 300, 1e-4, &work),
        Err(Error::Cancelled)
    );
    state.weights.fill(0.0);
    assert_eq!(lloyd::relocate(&mut state, &work), Err(Error::Cancelled));
}

#[test]
fn kmeans_admission_includes_borrowed_capacity_and_rejects_malformed_input() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let mut input = Dense::zeros(4, 2, &work).unwrap();
    let old = workspace::bytes(&input, 2).unwrap();
    input.values.reserve_exact(1000);
    assert!(workspace::bytes(&input, 2).unwrap() >= old + 8000);
    work.max_bytes = old;
    assert!(matches!(fit(&input, 2, 0, &work), Err(Error::Budget)));
    work.max_bytes = usize::MAX;
    input.rows = usize::MAX;
    assert!(matches!(fit(&input, 2, 0, &work), Err(Error::Budget)));
    input.rows = 3;
    assert!(matches!(fit(&input, 2, 0, &work), Err(Error::Invalid(_))));
    input.rows = 4;
    input.values.fill(f64::MAX);
    assert!(matches!(fit(&input, 2, 0, &work), Err(Error::Invalid(_))));
}

#[test]
fn kmeans_partition_equivalence_requires_both_directions() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut mapping = [0; 6];
    assert!(same_partition(&[0, 0, 1, 2], &[2, 2, 1, 0], &mut mapping, &work).unwrap());
    assert!(!same_partition(&[0, 1, 2], &[0, 0, 1], &mut mapping, &work).unwrap());
    assert!(!same_partition(&[0, 0, 1], &[0, 1, 2], &mut mapping, &work).unwrap());
}
