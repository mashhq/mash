//! Integer SQL bounds must retain every row the released float-ms filter accepts.
use super::prepare;
use mash_protocol::{analytics::Selection, insights::analysis::Options};

pub(super) fn direct(options: &Options) -> Result<Selection, &'static str> {
    let mut selector = options.clone();
    selector.selection.start = None;
    selector.selection.end = None;
    let mut selected = mash_protocol::insights::analysis::validation::selection(&selector)
        .map_err(|_| "invalid selection")?;
    selected.start = bound(options.selection.start.as_deref())?;
    selected.end = bound(options.selection.end.as_deref())?;
    if selected
        .start
        .zip(selected.end)
        .is_some_and(|(start, end)| start == end)
    {
        return Err(
            "The selected interval has no representable millisecond source interval; choose a wider period.",
        );
    }
    selected.validate().map_err(|_| "invalid selection")?;
    Ok(selected)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "ceil is integral and the checked Python years 1..9999 fit i64 milliseconds"
)]
fn bound(value: Option<&str>) -> Result<Option<i64>, &'static str> {
    prepare::date_bound(value)
        .map_err(|_| "invalid analysis date")?
        .map(|value| {
            let milliseconds = value.ceil();
            if !milliseconds.is_finite() || milliseconds.abs() > 1e15 {
                return Err("analysis date is outside the canonical timestamp range");
            }
            Ok(milliseconds as i64)
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insights_direct_prepare_ceil_preserves_fractional_end_and_negative_rows() {
        for (start, end, lower, upper) in [
            (
                "1970-01-01T00:00:00.000001Z",
                "1970-01-01T00:00:00.001001Z",
                1,
                2,
            ),
            (
                "1969-12-31T23:59:59.998999Z",
                "1969-12-31T23:59:59.999001Z",
                -1,
                0,
            ),
            (
                "1970-01-01T00:00:30.000001+00:00:30",
                "1970-01-01T00:00:30.001001+00:00:30",
                1,
                2,
            ),
        ] {
            let options: Options = serde_json::from_value(
                serde_json::json!({"action":"prepare","selection":{"start":start,"end":end}}),
            )
            .unwrap();
            let selected = direct(&options).unwrap();
            assert_eq!(selected.start, Some(lower));
            assert_eq!(selected.end, Some(upper));
        }
        let options: Options = serde_json::from_str(
            r#"{"action":"prepare","selection":{"end":"1970-01-01T00:00:00.000999Z"}}"#,
        )
        .unwrap();
        // Legacy app pushdown floors the exclusive bound and excludes row0;
        // the new explicit Prepare route retains it for core's exact recheck.
        assert_eq!(
            mash_protocol::insights::analysis::validation::selection(&options)
                .unwrap()
                .end,
            Some(0)
        );
        assert_eq!(direct(&options).unwrap().end, Some(1));
        assert_eq!(
            options.selection.end.as_deref(),
            Some("1970-01-01T00:00:00.000999Z")
        );
    }

    #[test]
    fn insights_direct_prepare_uses_python_large_year_float_bound() {
        for value in ["0001-01-01T00:00:00.000001Z", "9999-12-31T23:59:59.000001Z"] {
            let expected = prepare::date_bound(Some(value)).unwrap().unwrap().ceil();
            let actual = bound(Some(value)).unwrap().unwrap();
            assert_eq!(actual.to_string().parse::<f64>().unwrap(), expected);
        }
    }

    #[test]
    fn insights_direct_prepare_refuses_unrepresentable_submillisecond_window() {
        let options: Options = serde_json::from_str(
            r#"{"action":"prepare","selection":{"start":"1970-01-01T00:00:00.000001Z","end":"1970-01-01T00:00:00.000999Z"}}"#,
        )
        .unwrap();
        assert!(
            direct(&options)
                .unwrap_err()
                .contains("millisecond source interval")
        );
        assert_eq!(
            options.selection.start.as_deref(),
            Some("1970-01-01T00:00:00.000001Z")
        );
    }
}
