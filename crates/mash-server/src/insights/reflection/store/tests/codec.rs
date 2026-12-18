use super::*;

fn writeup() -> serde_json::Value {
    let raw = goldens()
        .initial
        .into_iter()
        .find(|(name, _)| {
            files::json(name) && !name.ends_with(FACTS_SUFFIX) && !name.ends_with(SCORES_SUFFIX)
        })
        .unwrap()
        .1;
    serde_json::from_str::<serde_json::Value>(&raw).unwrap()["writeup"].take()
}
fn raw(value: &serde_json::Value) -> Box<serde_json::value::RawValue> {
    serde_json::value::to_raw_value(value).unwrap()
}

#[test]
fn shared_codec_restores_defaults_and_distinguishes_incoming_from_stored_counters() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut value = writeup();
    value.as_object_mut().unwrap().remove("kind");
    value.as_object_mut().unwrap().remove("format_version");
    value["automations"] = serde_json::json!([{
        "based_on":{"kind":"instruction","n":1}, "instruction":"synthetic",
        "evidence":[], "automation":{"kind":"memory","title":"synthetic","detail":"synthetic","draft":"synthetic"}
    }]);
    let stored = decode_writeup(&raw(&value), &work, Mode::Stored).unwrap();
    assert_eq!(stored.format_version, 2);
    assert_eq!(stored.automations[0].times, 0);
    assert_eq!(stored.automations[0].chats, 0);
    value["format_version"] = serde_json::json!(2.0);
    assert_eq!(
        decode_writeup(&raw(&value), &work, Mode::Stored)
            .unwrap()
            .format_version,
        2
    );
    value["format_version"] = true.into();
    assert!(matches!(
        decode_writeup(&raw(&value), &work, Mode::Incoming),
        Err(Error::InvalidReflection(_))
    ));
    value["format_version"] = 2.into();
    value["automations"][0]["times"] = (-1).into();
    value["automations"][0]["chats"] = (-2).into();
    assert_eq!(
        decode_writeup(&raw(&value), &work, Mode::Incoming)
            .unwrap()
            .automations[0]
            .times,
        0
    );
    assert!(matches!(
        decode_writeup(&raw(&value), &work, Mode::Stored),
        Err(Error::InvalidReflection(_))
    ));
    value["automations"][0]["times"] = 1.into();
    value["automations"][0]["chats"] = 2.into();
    let stored = decode_writeup(&raw(&value), &work, Mode::Stored).unwrap();
    assert_eq!(
        (stored.automations[0].times, stored.automations[0].chats),
        (1, 2)
    );
    value["topics"] = serde_json::json!([["synthetic", "array record"]]);
    assert!(matches!(
        decode_writeup(&raw(&value), &work, Mode::Incoming),
        Err(Error::InvalidReflection(_))
    ));
}

#[test]
fn facts_budget_failure_propagates_instead_of_becoming_an_absent_cache() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let path = store.path(None, &period, FACTS_SUFFIX, &work).unwrap();
    let bytes = fs::read(&path).unwrap().len();
    // Enough to read the bytes; insufficient for the actual decoded records.
    work.max_bytes = bytes * 2 + 64 * 1024;
    assert!(matches!(
        store.facts(None, &period, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
}
