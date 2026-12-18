use super::*;

#[test]
fn join_accounts_borrowed_unused_capacity_output_and_lookup_before_allocating() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let mut new = corpus().joins.remove(0).incoming;
    new.model.reserve_exact(1024 * 1024);
    new.scores.reserve_exact(50);
    let actual = friction::input_bytes(&new, &work).unwrap();
    let exact = actual * 2 + new.scores.len() * size_of::<(&str, &str, &str)>();
    work.max_bytes = exact;
    same(&join(None, &new, &work).unwrap(), &new, "exact bound");
    work.max_bytes = exact - 1;
    assert!(matches!(
        join(None, &new, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
    work.max_bytes = 128 * 1024 * 1024;
    let mut held = Held {
        pushback: new,
        digest: None,
    };
    let before = held.retained_bytes(&work).unwrap();
    let digest = String::with_capacity(1024 * 1024);
    let growth = digest.capacity();
    held.digest = Some(digest);
    assert_eq!(held.retained_bytes(&work).unwrap(), before + growth);
}

#[test]
fn corrupt_plain_read_fails_and_incoming_cancellation_does_not_replace_it() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = corpus().phases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path(), None, &work).unwrap();
    let file = file(directory.path(), &period, &work);
    fs::write(&file, b"damaged-but-not-absent").unwrap();
    assert!(matches!(
        kept(Some(&store), None, &period, None, &FIRST.into(), &work),
        Err(Error::InvalidReflection(_))
    ));
    signal.store(true, Ordering::Relaxed);
    assert!(matches!(
        kept(
            Some(&store),
            None,
            &period,
            Some(&case.incoming),
            &FIRST.into(),
            &work
        ),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    signal.store(false, Ordering::Relaxed);
    assert_eq!(fs::read(&file).unwrap(), b"damaged-but-not-absent");
}

#[test]
fn unavailable_storage_returns_owned_incoming_without_a_digest() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = corpus().phases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    assert!(
        kept(None, None, &period, None, &FIRST.into(), &work)
            .unwrap()
            .is_none()
    );
    let held = kept(
        None,
        None,
        &period,
        Some(&case.incoming),
        &FIRST.into(),
        &work,
    )
    .unwrap()
    .unwrap();
    same(&held.pushback, &case.incoming, "no storage");
    assert!(held.digest.is_none());
}

#[test]
fn coexisting_reserved_incoming_capacity_refuses_before_changing_paid_bytes() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let mut case = corpus().phases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path(), None, &work).unwrap();
    let timestamp = FIRST.to_owned();
    kept(
        Some(&store),
        None,
        &period,
        Some(&case.incoming),
        &timestamp,
        &work,
    )
    .unwrap();
    let file = file(directory.path(), &period, &work);
    let before = fs::read(&file).unwrap();
    case.incoming.model.reserve_exact(1024 * 1024);
    work.max_bytes = bounds::base(Some(&store), None, &period, &timestamp, &work).unwrap()
        + friction::input_bytes(&case.incoming, &work).unwrap()
        - 1;
    assert!(matches!(
        kept(
            Some(&store),
            None,
            &period,
            Some(&case.incoming),
            &timestamp,
            &work
        ),
        Err(Error::Work(topics::Error::Budget))
    ));
    assert_eq!(fs::read(&file).unwrap(), before);
}

#[test]
fn actual_storage_io_failure_is_not_replaced_by_incoming() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = corpus().phases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path(), None, &work).unwrap();
    let reflections = directory.path().join("reflections");
    fs::remove_dir(&reflections).unwrap();
    fs::write(&reflections, b"not-a-directory").unwrap();
    assert!(matches!(
        kept(
            Some(&store),
            None,
            &period,
            Some(&case.incoming),
            &FIRST.into(),
            &work
        ),
        Err(Error::Io(_))
    ));
    assert_eq!(fs::read(&reflections).unwrap(), b"not-a-directory");
}

#[test]
fn real_lock_deadline_and_token_overflow_are_not_treated_as_missing_old_scores() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let case = corpus().phases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path(), None, &work).unwrap();
    let held = kept(
        Some(&store),
        None,
        &period,
        Some(&case.incoming),
        &FIRST.into(),
        &work,
    )
    .unwrap()
    .unwrap();
    let file = file(directory.path(), &period, &work);
    let before = fs::read(&file).unwrap();
    let lock = mash_model::platform::durable::lock(&directory.path().join("reflections/.lock"))
        .unwrap()
        .unwrap();
    work.deadline = Instant::now() + Duration::from_millis(30);
    assert!(matches!(
        kept(
            Some(&store),
            None,
            &period,
            Some(&case.incoming),
            &LATER.into(),
            &work
        ),
        Err(Error::Work(topics::Error::Deadline))
    ));
    drop(lock);
    assert_eq!(fs::read(&file).unwrap(), before);
    work.deadline = Instant::now() + Duration::from_secs(60);
    let mut old = held.pushback;
    old.input_tokens = u64::MAX;
    assert!(matches!(
        join(Some(&old), &case.incoming, &work),
        Err(Error::InvalidReflection(_))
    ));
}
