use super::*;

#[test]
fn retained_walks_propagate_cancellation_and_deadline() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let facts = store.facts(None, &period, &work).unwrap().unwrap();
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        facts.retained_bytes(&work),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    signal.store(false, std::sync::atomic::Ordering::Relaxed);
    work.deadline = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    assert!(matches!(
        Scope::default().retained_bytes(&work),
        Err(Error::Work(topics::Error::Deadline))
    ));
}

#[test]
fn scope_and_store_headers_and_unused_capacities_are_counted_once() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let mut scope = Scope::default();
    assert_eq!(scope.retained_bytes(&work).unwrap(), size_of::<Scope>());
    scope.projects = Some(vec!["synthetic".into()]);
    let before = scope.retained_bytes(&work).unwrap();
    let projects = scope.projects.as_mut().unwrap();
    let strings = projects.capacity();
    projects.reserve(100);
    let slots = projects.capacity() - strings;
    let old = projects[0].capacity();
    projects[0].reserve(1024 * 1024);
    let growth = projects[0].capacity() - old;
    assert_eq!(
        scope.retained_bytes(&work).unwrap(),
        before + slots * size_of::<String>() + growth
    );
    let exact = scope.retained_bytes(&work).unwrap();
    work.max_bytes = exact;
    assert_eq!(scope.retained_bytes(&work).unwrap(), exact);
    work.max_bytes = exact - 1;
    assert!(matches!(
        scope.retained_bytes(&work),
        Err(Error::Work(topics::Error::Budget))
    ));
    work.max_bytes = 128 * 1024 * 1024;
    let temporary = tempfile::tempdir().unwrap();
    let mut store = Store::open(temporary.path(), Some(Scope::default()), &work).unwrap();
    assert_eq!(
        store.retained_bytes(&work).unwrap(),
        size_of::<Store>() + store.directory.capacity()
    );
    let before = store.retained_bytes(&work).unwrap();
    let capacity = store.directory.capacity();
    store.directory.reserve(1024 * 1024);
    assert_eq!(
        store.retained_bytes(&work).unwrap(),
        before + store.directory.capacity() - capacity
    );
}

#[test]
fn saved_facts_reuse_context_and_writeup_walks_without_double_headers() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let reflection = store.get(None, &period, &work).unwrap().unwrap();
    let mut facts = store.facts(None, &period, &work).unwrap().unwrap();
    let before = facts.retained_bytes(&work).unwrap();
    let context_before =
        crate::insights::reflection::context_size::retained_bytes(&facts.context, &work).unwrap();
    facts.context.source_revision.reserve(1024 * 1024);
    let context_after =
        crate::insights::reflection::context_size::retained_bytes(&facts.context, &work).unwrap();
    assert_eq!(
        facts.retained_bytes(&work).unwrap(),
        before + context_after - context_before
    );
    let before = facts.retained_bytes(&work).unwrap();
    let stale = StaleWriteup {
        saved_at: reflection.saved_at.clone(),
        stale_reason: mash_protocol::insights::reflection::StaleReason::HistoryChanged,
        writeup: reflection.writeup,
    };
    let heap = stale.retained_bytes(&work).unwrap() - size_of::<StaleWriteup>();
    facts.stale_writeup = Some(stale);
    assert_eq!(facts.retained_bytes(&work).unwrap(), before + heap);
    let exact = facts.retained_bytes(&work).unwrap();
    work.max_bytes = exact;
    assert_eq!(facts.retained_bytes(&work).unwrap(), exact);
    work.max_bytes = exact - 1;
    assert!(matches!(
        facts.retained_bytes(&work),
        Err(Error::Work(topics::Error::Budget))
    ));
}

#[test]
fn saved_reflection_counts_record_slots_and_kept_scores_count_unused_slots_and_digest() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let mut reflection = store.get(None, &period, &work).unwrap().unwrap();
    let before = reflection.retained_bytes(&work).unwrap();
    let old = reflection.records.capacity();
    reflection.records.reserve(100);
    assert_eq!(
        reflection.retained_bytes(&work).unwrap(),
        before + (reflection.records.capacity() - old) * size_of::<RecordRef>()
    );
    let exact = reflection.retained_bytes(&work).unwrap();
    work.max_bytes = exact;
    assert_eq!(reflection.retained_bytes(&work).unwrap(), exact);
    work.max_bytes = exact - 1;
    assert!(matches!(
        reflection.retained_bytes(&work),
        Err(Error::Work(topics::Error::Budget))
    ));
    work.max_bytes = 128 * 1024 * 1024;
    let mut kept = store.scores(None, &period, &work).unwrap().unwrap();
    let before = kept.retained_bytes(&work).unwrap();
    let old = kept.pushback.scores.capacity();
    kept.pushback.scores.reserve(100);
    let score_growth = (kept.pushback.scores.capacity() - old)
        * size_of::<mash_protocol::insights::reflection::PromptScore>();
    let old = kept.digest.capacity();
    kept.digest.reserve(1024 * 1024);
    assert_eq!(
        kept.retained_bytes(&work).unwrap(),
        before + score_growth + kept.digest.capacity() - old
    );
    let exact = kept.retained_bytes(&work).unwrap();
    work.max_bytes = exact;
    assert_eq!(kept.retained_bytes(&work).unwrap(), exact);
    work.max_bytes = exact - 1;
    assert!(matches!(
        kept.retained_bytes(&work),
        Err(Error::Work(topics::Error::Budget))
    ));
    work.max_bytes = 128 * 1024 * 1024;
    let expected_heap = kept.retained_bytes(&work).unwrap();
    let mut scores = SavedScores {
        format_version: 1,
        nodes: None,
        period: period.original,
        saved_at: "synthetic".into(),
        pushback: kept.pushback,
    };
    assert!(scores.retained_bytes(&work).unwrap() > size_of::<SavedScores>());
    assert!(expected_heap > size_of::<KeptScores>());
    let before = scores.retained_bytes(&work).unwrap();
    let old = scores.saved_at.capacity();
    scores.saved_at.reserve(1024 * 1024);
    let exact = before + scores.saved_at.capacity() - old;
    assert_eq!(scores.retained_bytes(&work).unwrap(), exact);
    work.max_bytes = exact;
    assert_eq!(scores.retained_bytes(&work).unwrap(), exact);
    work.max_bytes = exact - 1;
    assert!(matches!(
        scores.retained_bytes(&work),
        Err(Error::Work(topics::Error::Budget))
    ));
}
