use super::*;

#[test]
fn insights_record_budget_admits_before_record_and_vec_materialization() {
    let body = br#"{"operation":"analysis","dataset":{"messages":[{}, {}, {}, {}]},"request":{"action":"prepare"}}"#;
    assert!(matches!(records(body, body.len()), Err(Refusal::TooLarge)));
    assert!(records(body, 16 * 1024).is_ok());
    // Omitted/defaulted record fields still have per-record allocation costs.
    let defaults = br#"{"dataset":{"chats":[{}, {}, {}, {}, {}, {}, {}, {}]}}"#;
    assert!(matches!(records(defaults, 1024), Err(Refusal::TooLarge)));
    assert!(records(defaults, 16 * 1024).is_ok());
    let short = br#"{"content":""}"#;
    let minimum = (0..4096)
        .find(|limit| records(short, *limit).is_ok())
        .unwrap();
    let escaped = br#"{"content":"\uD83D\uDE00\\\""}"#;
    assert!(matches!(records(escaped, minimum), Err(Refusal::TooLarge)));
    assert!(records(escaped, 4096).is_ok());
    for malformed in [b"{} {}".as_slice(), b"{", b"[1,]"] {
        assert!(matches!(records(malformed, 4096), Err(Refusal::Invalid)));
    }
}

#[test]
fn insights_decoded_guard_accounts_vec_expansion_and_strings_before_materialization() {
    let rows = br#"{"result":{"rows":[[0,0],[0,0]]}}"#;
    let expanded =
        4 * size_of::<Vec<Scalar>>() + 2 * (2 * size_of::<Vec<Scalar>>() + 8 * size_of::<Scalar>());
    assert!(matches!(check(rows, rows.len()), Err(Refusal::TooLarge)));
    assert!(check(rows, expanded + 4096).is_ok());
    let text = br#"{"result":{"rows":[["escaped\u0061value"]]}}"#;
    let short = br#"{"result":{"rows":[[""]]}}"#;
    let minimum = (0..4096)
        .find(|limit| check(short, *limit).is_ok())
        .unwrap();
    assert!(matches!(check(text, minimum), Err(Refusal::TooLarge)));
    let mut budget = Budget {
        remaining: 0,
        exhausted: false,
    };
    assert!(budget.charge(usize::MAX).is_err());
    assert!(budget.exhausted);
}

#[test]
fn insights_decoded_guard_accepts_canonical_near_limit_dense_shape_without_giant_allocation() {
    let (rows, cells) = (100_000_usize, 78_usize);
    let wire_rows = rows * (2 * cells + 2) + 1;
    assert!(wire_rows + 100_000 < 16_000_000);
    let estimate = 4 * size_of::<Vec<Scalar>>()
        + rows * (2 * size_of::<Vec<Scalar>>() + (2 * cells + 4) * size_of::<Scalar>());
    assert!(estimate + 1024 * 1024 < DECODED_BYTES);
    assert!(estimate > 256 * 1024 * 1024);
    // Exercise the actual seed with the same width, at a small row count.
    let row = format!("[{}]", vec!["0"; cells].join(","));
    let body = format!(r#"{{"result":{{"rows":[{row},{row}]}}}}"#);
    assert!(check(body.as_bytes(), 32 * 1024).is_ok());
}

#[test]
fn insights_decoded_guard_refuses_non_scalar_rows_and_integer_rounding() {
    for cell in ["9223372036854775808", "-9223372036854775809", "{}", "[]"] {
        let body = format!(r#"{{"result":{{"rows":[[{cell}]]}}}}"#);
        assert!(
            matches!(check(body.as_bytes(), 32 * 1024), Err(Refusal::Invalid)),
            "{cell}"
        );
    }
    for cell in [
        "9223372036854775807",
        "-9223372036854775808",
        "1.25",
        "1e40",
        r#""9223372036854775808""#,
    ] {
        let body = format!(r#"{{"result":{{"rows":[[{cell}]]}}}}"#);
        assert!(check(body.as_bytes(), 32 * 1024).is_ok(), "{cell}");
    }
}
