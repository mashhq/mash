use super::parse;

#[test]
fn insights_dates_cover_python_civil_edges_without_timestamp_offset_headroom() {
    // CPython3.12.13 datetime subtraction against a naive epoch, less the
    // original utcoffset: exact microseconds even across UTC year0/year10000.
    for (input, micros) in [
        ("9999-12-31T23:59:59.999999Z", 253_402_300_799_999_999),
        ("9999-12-31T23:59:59.999999-23:59", 253_402_387_139_999_999),
        ("0001-01-01T00:00:00.000001+23:59", -62_135_683_139_999_999),
        ("0001-01-01T00:00:00Z", -62_135_596_800_000_000),
    ] {
        assert_eq!(parse(input).unwrap().instant(), micros, "{input}");
    }
    assert_eq!(
        parse("9999-12-31T23:59:59.999999-23:59").unwrap().encoded,
        "9999-12-31T23:59:59.999999-23:59"
    );
}

// Datetime acceptance/offsets from installed CPython 3.12.13; JSON strings
// from locked Pydantic 2.14.4's TypeAdapter(datetime) in the existing env.
#[test]
fn insights_chart_metadata_dates_normalize_basic_week_and_second_offsets() {
    for (input, expected) in [
        ("20261217T123456Z", "2026-12-17T12:34:56Z"),
        ("2026W514T12:34+0102", "2026-12-17T12:34:00+01:02"),
        ("2026-W51T00Z", "2026-12-14T00:00:00Z"),
        ("2026W51T00Z", "2026-12-14T00:00:00Z"),
        ("2026-12-17T12.5+01", "2026-12-17T12:00:00.500000+01:00"),
        ("2026-12-17T12:34.5+01", "2026-12-17T12:34:00.500000+01:00"),
        (
            "2026-12-17💫12:34:56,1234567-000030.5",
            "2026-12-17T12:34:56.123456-00:00",
        ),
        (
            "2026-W51-4T12:34:56+01:02:03.123456",
            "2026-12-17T12:34:56+01:02",
        ),
        ("2026-12-17T12:34:56+00:00:00.5", "2026-12-17T12:34:56Z"),
        (
            "2026-12-17T12:34:56+00:00:01.5",
            "2026-12-17T12:34:56+00:00",
        ),
        ("2026-12-17T12:34:56+01:99", "2026-12-17T12:34:56+02:39"),
        ("0001-01-01T00:00:00+23:59", "0001-01-01T00:00:00+23:59"),
    ] {
        assert_eq!(parse(input).unwrap().encoded, expected, "{input}");
    }
}

#[test]
fn insights_chart_metadata_dates_refuse_naive_invalid_dates_and_use_full_offsets() {
    for input in [
        "2026-12-17",
        "2026-12-17T12:34:56",
        "2026-02-29T00Z",
        "2026-12-17T24Z",
        "2026-12-17T12:34:60Z",
        "2026-12-17T12:34:56+24",
        "2026-12-17T12:34:56+1",
        "2026-12-17T12:34:56Z ",
        "0000-01-01T00Z",
    ] {
        assert!(parse(input).is_none(), "{input}");
    }
    let offset = parse("2026-12-17T12:34:56+00:00:01.5").unwrap();
    let utc = parse("2026-12-17T12:34:56Z").unwrap();
    assert_eq!(utc.instant() - offset.instant(), 1_500_000);
}
