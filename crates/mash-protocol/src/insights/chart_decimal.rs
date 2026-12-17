//! Renderer conversion, not a rewrite of exact PostgreSQL result values.
use crate::AppError;

// Unicode 15.0 Nd zeroes, from the pinned native Python 3.12's unicodedata.
// Every Nd block has ten consecutive digits; adjacent mathematical blocks
// deliberately have separate zeroes. Do not use Rust's broader is_numeric.
const ZEROES: &[u32] = &[
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0, 0x11650,
    0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x11f50, 0x16a60, 0x16ac0,
    0x16b50, 0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e950,
    0x1fbf0,
];

fn digit(character: char) -> Option<char> {
    if character.is_ascii_digit() {
        return Some(character);
    }
    ZEROES.iter().find_map(|zero| {
        u32::from(character)
            .checked_sub(*zero)
            .filter(|digit| *digit < 10)
            .and_then(|digit| char::from_u32(u32::from(b'0') + digit))
    })
}

fn invalid() -> AppError {
    AppError::usage("Decimal chart values must be finite numbers.")
}

pub(super) fn whitespace(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

pub(super) fn renderer(text: &str) -> Result<f64, AppError> {
    // Decimal strips Python whitespace before ignoring underscores, not after.
    let text = text.trim_matches(whitespace);
    let normalized: String = text
        .chars()
        .filter(|c| *c != '_')
        .map(|c| digit(c).unwrap_or(c))
        .collect();
    let unsigned = normalized.strip_prefix(['+', '-']).unwrap_or(&normalized);
    let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let exponent: i128 = exponent.parse().map_err(|_| invalid())?;
    let mut digits = 0_i128;
    let mut fractional = 0_i128;
    let mut significant = 0_i128;
    let mut point = false;
    let mut nonzero = false;
    for character in mantissa.chars() {
        match character {
            '.' if !point => point = true,
            '0'..='9' => {
                digits += 1;
                fractional += i128::from(point);
                nonzero |= character != '0';
                significant += i128::from(nonzero);
            }
            _ => return Err(invalid()),
        }
    }
    // CPython Decimal's 64-bit exponent limits, including coefficient scale.
    let scale = exponent.checked_sub(fractional).ok_or_else(invalid)?;
    if digits == 0
        || scale < -1_999_999_999_999_999_997
        || scale
            .checked_add(significant.max(1) - 1)
            .ok_or_else(invalid)?
            > 999_999_999_999_999_999
    {
        return Err(invalid());
    }
    if !nonzero {
        return Ok(if normalized.starts_with('-') {
            -0.0
        } else {
            0.0
        });
    }
    let number: f64 = normalized.parse().map_err(|_| invalid())?;
    if !number.is_finite() || (number == 0.0 && nonzero) {
        return Err(AppError::usage(
            "Decimal chart values exceed the renderer's numeric range.",
        ));
    }
    Ok(number)
}

#[cfg(test)]
#[path = "chart_decimal_tests.rs"]
mod tests;
