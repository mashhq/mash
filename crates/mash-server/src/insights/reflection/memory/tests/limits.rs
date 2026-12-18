use super::*;
use crate::insights::analysis::topics;
use std::sync::atomic::Ordering;

#[test]
fn cancelled_expired_or_oversized_input_has_no_partial_facts() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let (mut rows, period) = original();
    let period = super::super::super::period::resolve(&period, &work).unwrap();
    rows.records[0].body.reserve(8 * 1024 * 1024);
    work.max_bytes = 1024 * 1024;
    assert!(matches!(
        facts(Some(&rows), &period, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
    assert!(matches!(
        fingerprint(&rows, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
    work.max_bytes = 64 * 1024 * 1024;
    signal.store(true, Ordering::Relaxed);
    assert!(matches!(
        facts(None, &period, &work),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    assert!(matches!(
        names(&rows, &work),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    signal.store(false, Ordering::Relaxed);
    work.deadline = Instant::now()
        .checked_sub(Duration::from_millis(1))
        .unwrap();
    assert!(matches!(
        facts(Some(&rows), &period, &work),
        Err(Error::Work(topics::Error::Deadline))
    ));
}

#[test]
fn oversized_borrowed_reads_and_metadata_are_charged_even_when_not_displayed() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let (mut rows, period) = original();
    let period = super::super::super::period::resolve(&period, &work).unwrap();
    let mut unused = rows.records[0].clone();
    unused.id = "undisplayed-read".to_owned();
    unused.first_saved_at = 0;
    unused.body.reserve(8 * 1024 * 1024);
    rows.reads = Some(vec![
        mash_protocol::insights::reflection::memory::MemoryRead {
            record: unused,
            asked: 1,
            agents: Vec::new(),
        },
    ]);
    work.max_bytes = 1024 * 1024;
    assert!(matches!(
        facts(Some(&rows), &period, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
}

#[test]
fn actual_row_limits_and_calendar_failures_are_typed() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let (mut rows, period) = original();
    let period = super::super::super::period::resolve(&period, &work).unwrap();
    rows.records.resize(2001, rows.records[0].clone());
    assert!(matches!(
        facts(Some(&rows), &period, &work),
        Err(Error::InvalidDataset(_))
    ));
    let (mut rows, _) = original();
    rows.records[0].revision = 0;
    assert!(matches!(
        facts(Some(&rows), &period, &work),
        Err(Error::InvalidDataset(_))
    ));
    let (mut rows, _) = original();
    rows.records[0].first_saved_at = i64::MIN;
    rows.reads = Some(vec![
        mash_protocol::insights::reflection::memory::MemoryRead {
            record: rows.records[0].clone(),
            asked: 1,
            agents: Vec::new(),
        },
    ]);
    assert!(matches!(
        facts(Some(&rows), &period, &work),
        Err(Error::CalendarRange)
    ));
}

#[test]
fn retained_context_subtree_counts_real_heap_capacities_only() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let (rows, period) = original();
    let period = super::super::super::period::resolve(&period, &work).unwrap();
    let mut facts = facts(Some(&rows), &period, &work).unwrap().unwrap();
    let before = retained_bytes(&facts, &work).unwrap();
    let name = facts.settled[0].name.as_mut().unwrap();
    let old = name.capacity();
    name.reserve(1024 * 1024);
    let growth = name.capacity() - old;
    assert_eq!(retained_bytes(&facts, &work).unwrap(), before + growth);
    work.max_bytes = before + growth - 1;
    assert!(matches!(
        retained_bytes(&facts, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
}

#[test]
fn input_counter_counts_inline_header_and_actual_unused_capacity_once() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let empty = MemoryRows {
        records: Vec::new(),
        links: Vec::new(),
        reads: None,
    };
    assert_eq!(input_bytes(&empty, &work).unwrap(), size_of::<MemoryRows>());
    let (mut rows, _) = original();
    let before = input_bytes(&rows, &work).unwrap();
    let body = &mut rows.records[0].body;
    let old = body.capacity();
    body.reserve(1024 * 1024);
    let growth = body.capacity() - old;
    assert_eq!(input_bytes(&rows, &work).unwrap(), before + growth);
}
