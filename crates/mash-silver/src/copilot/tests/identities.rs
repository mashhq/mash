use super::*;

#[test]
fn late_operational_duplicate_is_rejected_after_identity_spill_and_repair_keeps_ids() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("events.jsonl");
    write(&source, &fixture()[..4]);
    let original = parse(&source).unwrap().chat.unwrap();
    write_many(&source, true);
    let error = parse(&source).err().expect("reject duplicate after spill");
    assert!(error.error.message.contains("duplicate"));
    write_many(&source, false);
    let repaired = parse(&source).unwrap().chat.unwrap();
    assert_eq!(repaired.messages.inline(), original.messages.inline());
}
