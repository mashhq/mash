use super::*;
use std::sync::atomic::Ordering;

#[test]
fn cancelled_expired_or_small_budget_returns_typed_failure() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let guard = files::lock(&store.directory, &work).unwrap();
    work.deadline = Instant::now()
        .checked_add(Duration::from_millis(30))
        .unwrap();
    assert!(matches!(
        store.get(None, &period, &work),
        Err(Error::Work(topics::Error::Deadline))
    ));
    drop(guard);
    work.deadline = Instant::now().checked_add(Duration::from_secs(30)).unwrap();
    signal.store(true, Ordering::Relaxed);
    assert!(matches!(
        store.facts(None, &period, &work),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    assert!(matches!(
        forget(temporary.path(), &BTreeSet::new(), &BTreeSet::new(), &work),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    signal.store(false, Ordering::Relaxed);
    work.max_bytes = 1024;
    assert!(matches!(
        store.scores(None, &period, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
}

#[test]
fn quotas_are_separate_replacement_remains_allowed_and_large_facts_are_optional() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let mut reflection = store.get(None, &period, &work).unwrap().unwrap();
    let mut facts = store.facts(None, &period, &work).unwrap().unwrap();
    let raw = goldens()
        .initial
        .into_iter()
        .find(|(name, _)| name.ends_with(SCORES_SUFFIX))
        .unwrap()
        .1;
    let mut scores: SavedScores = saved::decode(raw.as_bytes()).unwrap();
    for suffix in [".json", FACTS_SUFFIX, SCORES_SUFFIX] {
        for index in 0..ENTRIES {
            fs::write(store.directory.join(format!("quota-{index}{suffix}")), []).unwrap();
        }
    }
    store.save(&reflection, &work).unwrap();
    store.save_facts(&facts, &work).unwrap();
    store.save_scores(&scores, &work).unwrap();
    let other = Some(vec!["different-machine".to_owned()]);
    reflection.nodes = other.clone();
    facts.nodes = other.clone();
    scores.nodes = other;
    assert!(matches!(
        store.save(&reflection, &work),
        Err(Error::ReflectionLimit(_))
    ));
    assert!(matches!(
        store.save_scores(&scores, &work),
        Err(Error::ReflectionLimit(_))
    ));
    store.save_facts(&facts, &work).unwrap();
    let other = facts.nodes.as_deref();
    assert!(
        !store
            .path(other, &period, FACTS_SUFFIX, &work)
            .unwrap()
            .exists()
    );
    reflection.nodes = None;
    reflection.source_revision = "x".repeat(WRITEUP_BYTES + 1);
    assert!(matches!(
        store.save(&reflection, &work),
        Err(Error::ReflectionLimit(_))
    ));
    facts.nodes = None;
    facts.code = "x".repeat(FACTS_BYTES + 1);
    store.save_facts(&facts, &work).unwrap();
    assert_ne!(
        store.facts(None, &period, &work).unwrap().unwrap().code,
        facts.code
    );
    scores.nodes = None;
    scores.pushback.scores[0].reference.chat_id = "x".repeat(SCORES_BYTES + 1);
    assert!(matches!(
        store.save_scores(&scores, &work),
        Err(Error::ReflectionLimit(_))
    ));
}

#[test]
fn forget_visits_all_scopes_and_record_sources_but_preserves_unaffected_score_bytes() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let mut reflection = store.get(None, &period, &work).unwrap().unwrap();
    reflection.records.push(RecordRef {
        source_id: "different-source".into(),
        record_id: "forgotten-record".into(),
    });
    store.save(&reflection, &work).unwrap();
    let scoped = Store::open(
        temporary.path(),
        Some(Scope {
            projects: Some(vec!["synthetic-project".into()]),
            ..Scope::default()
        }),
        &work,
    )
    .unwrap();
    scoped.save(&reflection, &work).unwrap();
    let before = store.scores_digest(None, &period, &work).unwrap().unwrap();
    assert_eq!(
        forget(
            temporary.path(),
            &BTreeSet::new(),
            &BTreeSet::from(["forgotten-record"]),
            &work
        )
        .unwrap(),
        3
    );
    assert!(store.get(None, &period, &work).unwrap().is_none());
    assert!(scoped.get(None, &period, &work).unwrap().is_none());
    assert_eq!(
        store.scores_digest(None, &period, &work).unwrap().unwrap(),
        before
    );
    let absent = temporary.path().join("absent");
    assert_eq!(
        forget(&absent, &BTreeSet::new(), &BTreeSet::new(), &work).unwrap(),
        0
    );
    assert!(!absent.exists());
}

#[test]
fn scope_and_stored_identity_fail_closed_without_crossing_namespaces() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    for projects in [Vec::new(), vec![" \t".into()], vec!["x".into(); 1001]] {
        assert!(matches!(
            Store::open(
                temporary.path(),
                Some(Scope {
                    projects: Some(projects),
                    ..Scope::default()
                }),
                &work
            ),
            Err(Error::InvalidScope)
        ));
    }
    let store = seed(temporary.path());
    let period = period(&work);
    let path = store.path(None, &period, ".json", &work).unwrap();
    let mut saved = store.get(None, &period, &work).unwrap().unwrap();
    saved.nodes = Some(vec!["wrong-machine".into()]);
    fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
    assert!(matches!(
        store.get(None, &period, &work),
        Err(Error::InvalidReflection(_))
    ));
}

#[cfg(unix)]
#[test]
fn symlinks_are_rejected_or_unlinked_without_reading_or_removing_the_target() {
    use std::os::unix::{fs::PermissionsExt, fs::symlink};
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let target = temporary.path().join("target");
    fs::write(&target, b"synthetic protected target").unwrap();
    for suffix in [".json", FACTS_SUFFIX, SCORES_SUFFIX] {
        let path = store.path(None, &period, suffix, &work).unwrap();
        fs::remove_file(&path).unwrap();
        symlink(&target, path).unwrap();
    }
    assert!(matches!(
        store.get(None, &period, &work),
        Err(Error::InvalidReflection(_))
    ));
    assert!(store.facts(None, &period, &work).unwrap().is_none());
    assert!(matches!(
        store.scores(None, &period, &work),
        Err(Error::InvalidReflection(_))
    ));
    assert_eq!(
        forget(temporary.path(), &BTreeSet::new(), &BTreeSet::new(), &work).unwrap(),
        3
    );
    assert_eq!(fs::read(&target).unwrap(), b"synthetic protected target");
    assert_eq!(
        fs::metadata(&store.directory).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let store = seed(temporary.path());
    let saved = store.get(None, &period, &work).unwrap().unwrap();
    store.save(&saved, &work).unwrap();
    assert_eq!(
        fs::metadata(store.path(None, &period, ".json", &work).unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}
