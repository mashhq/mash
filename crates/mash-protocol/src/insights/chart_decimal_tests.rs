use super::{ZEROES, renderer};

#[test]
fn chart_decimal_preserves_python_312_grammar_and_renderer_rounding() {
    // Frozen synthetic oracle: CPython 3.12.13 Decimal -> float, Unicode 15.0.
    for (text, expected) in [
        ("821.1442786069651741", 821.144_278_606_965_2_f64),
        ("\u{1c}\u{85}__+٠١.٢e_٣__\u{a0}", 1200.0),
        ("1_._2", 1.2),
        ("_.1", 0.1),
        ("1._", 1.0),
        ("1.e2", 100.0),
        ("-0e400", -0.0),
        ("0e999999999999999999", 0.0),
        ("0.000e1000000000000000000", 0.0),
        ("0e-1999999999999999997", 0.0),
        ("5e-324", f64::from_bits(1)),
    ] {
        assert_eq!(
            renderer(text).unwrap().to_bits(),
            expected.to_bits(),
            "{text:?}"
        );
    }
    for zero in ZEROES {
        let digits: String = [1, 2]
            .into_iter()
            .map(|digit| char::from_u32(zero + digit).unwrap())
            .collect();
        assert_eq!(renderer(&digits).unwrap().to_bits(), 12.0_f64.to_bits());
    }
    assert_eq!(ZEROES.len(), 68);
}

#[test]
fn chart_decimal_refuses_invalid_nonfinite_and_nonzero_underflow() {
    for text in [
        "oops",
        "",
        "NaN",
        "sNaN",
        "Infinity",
        "-Infinity",
        "1e400",
        "1e-400",
        "0.000000000000000000001e-324",
        "__ 1__",
        "_ 1 _",
        "1 2",
        "1e+",
        "1e²",
        "1e2e3",
        "＋1",
        "\u{200b}1",
        "1.2.3",
        ".",
        "+",
        "0e1000000000000000000",
        "0e-1999999999999999998",
        "00.00e-1999999999999999997",
        "10e170141183460469231731687303715884105727",
        "1e-170141183460469231731687303715884105728",
    ] {
        let error = renderer(text).unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::Usage);
        assert!(
            error.error.message.starts_with("Decimal chart values"),
            "{text:?}"
        );
    }
}
