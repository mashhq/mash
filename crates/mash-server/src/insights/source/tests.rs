use super::*;

#[test]
fn insights_source_final_revision_comparison_refuses_a_later_commit() {
    assert!(current_revision("actual", "actual").is_ok());
    let error = current_revision("committed-after-prepare", "actual").unwrap_err();
    assert_eq!(error.1.error.kind, ErrorKind::SourceChanged);
    assert!(!error.1.error.retryable);
}

fn work() -> Work<'static> {
    static CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    Work {
        deadline: std::time::Instant::now() + std::time::Duration::from_secs(2),
        cancelled: &CANCELLED,
        max_bytes: 4096,
    }
}

fn dataset() -> Dataset {
    serde_json::from_str(r#"{
      "format_version":1,"source_revision":"r",
      "sources":[{"id":"s","node":"n","revision":1,"record_revision":"records","schema_version":1,"coverage":"complete"}],
      "chats":[{"source_id":"s","id":"c","agent":"codex"}],
      "messages":[{"source_id":"s","id":"m","chat_id":"c","ordinal":0,"role":"user","content":"canonical"}],
      "turns":[],"memories":[],"evidence":[]
    }"#).unwrap()
}

#[test]
fn insights_source_claim_checks_real_content_identity_revision_and_counters() {
    let claim = Claim::new(dataset(), &work()).unwrap();
    let mut same = dataset();
    assert!(claim.matches(&mut same, &work()).unwrap());
    for (field, value) in [
        ("content", "altered"),
        ("id", "other"),
        ("chat_id", "other"),
    ] {
        let mut changed = serde_json::to_value(dataset()).unwrap();
        changed["messages"][0][field] = value.into();
        assert!(
            !claim
                .matches(&mut serde_json::from_value(changed).unwrap(), &work())
                .unwrap()
        );
    }
    let mut changed = dataset();
    changed.excluded_automated_messages = 1;
    assert!(!claim.matches(&mut changed, &work()).unwrap());
    changed = dataset();
    changed.source_revision = "new".into();
    assert!(claim.matches(&mut changed, &work()).is_err());
    changed = dataset();
    changed.sources[0].revision = 2;
    assert!(!claim.matches(&mut changed, &work()).unwrap());
}

#[test]
fn insights_source_claim_ignores_only_informational_coverage_and_restores_it() {
    let mut old = dataset();
    old.sources[0].coverage = Coverage::Unknown;
    let claim = Claim::new(old, &work()).unwrap();
    let mut canonical = dataset();
    assert!(claim.matches(&mut canonical, &work()).unwrap());
    assert!(matches!(canonical.sources[0].coverage, Coverage::Complete));
    canonical.chats[0].title = Some("actual title".into());
    assert!(!claim.matches(&mut canonical, &work()).unwrap());
    assert!(matches!(canonical.sources[0].coverage, Coverage::Complete));
}

#[test]
fn insights_source_claim_preserves_absent_empty_and_projected_scope() {
    let absent = Claim::new(dataset(), &work()).unwrap();
    assert!(absent.query().selection.is_none());
    assert!(
        absent
            .projected(mash_protocol::analytics::Text::Dialogue)
            .is_none()
    );
    let mut scoped = dataset();
    scoped.scope = Some(QueryScope {
        chats: Some(Vec::new()),
        ..QueryScope::default()
    });
    let scoped = Claim::new(scoped, &work()).unwrap();
    let full = scoped.query().selection.unwrap();
    assert_eq!(full.chats, Some(Vec::new()));
    assert!(full.text.is_none());
    let projected = scoped
        .projected(mash_protocol::analytics::Text::Dialogue)
        .unwrap();
    let projected = projected.selection.unwrap();
    assert_eq!(projected.scope(), full.scope());
    assert!(matches!(
        projected.text,
        Some(mash_protocol::analytics::Text::Dialogue)
    ));
}

#[test]
fn insights_source_digest_checks_deadline_cancel_and_budget_and_restores_coverage() {
    let claim = Claim::new(dataset(), &work()).unwrap();
    let cancelled = std::sync::atomic::AtomicBool::new(true);
    let mut bounds = work();
    bounds.cancelled = &cancelled;
    let mut canonical = dataset();
    assert!(matches!(
        claim.matches(&mut canonical, &bounds),
        Err(Failure::Work(Error::Cancelled))
    ));
    assert!(matches!(canonical.sources[0].coverage, Coverage::Complete));
    assert!(matches!(
        Claim::new(dataset(), &bounds),
        Err(Error::Cancelled)
    ));
    let mut bounds = work();
    bounds.deadline = std::time::Instant::now();
    assert!(matches!(
        claim.matches(&mut canonical, &bounds),
        Err(Failure::Work(Error::Deadline))
    ));
    assert!(matches!(canonical.sources[0].coverage, Coverage::Complete));
    let mut bounds = work();
    bounds.max_bytes = 16;
    assert!(matches!(
        claim.matches(&mut canonical, &bounds),
        Err(Failure::Work(Error::Budget))
    ));
    assert!(matches!(canonical.sources[0].coverage, Coverage::Complete));
}
