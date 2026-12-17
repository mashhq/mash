use super::{Table, finite, invalid};
use crate::AppError;
use crate::analytics::Scalar;
use crate::insights::Chart;
use std::cmp::Ordering;
use std::collections::BTreeSet;

/// JSON category identity keeps integer, float, boolean, string and null apart.
/// Bits preserve signed zero; nonfinite JSON numbers encode as null in orjson.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Category {
    Null,
    Boolean(bool),
    Integer(i64),
    Number(u64),
    Text(String),
}

fn category(value: &Scalar) -> Category {
    match value {
        Scalar::Boolean(value) => Category::Boolean(*value),
        Scalar::Integer(value) => Category::Integer(*value),
        Scalar::Number(value) if value.is_finite() => Category::Number(value.to_bits()),
        Scalar::Null | Scalar::Number(_) => Category::Null,
        Scalar::Text(value) => Category::Text(value.clone()),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "Integral f64 is checked within exact i64 bounds before conversion"
)]
fn facet_category(value: &Scalar) -> Result<Category, AppError> {
    // Python set equality merges bool/int/integral float, but comparing a large
    // integer to a rounded float must never first round that integer to f64.
    Ok(match value {
        Scalar::Boolean(value) => Category::Integer(i64::from(*value)),
        Scalar::Number(value) if !value.is_finite() => {
            return Err(invalid("Facet values must be finite numbers."));
        }
        Scalar::Number(value)
            if value.fract() == 0.0
                && (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(value) =>
        {
            Category::Integer(*value as i64)
        }
        _ => category(value),
    })
}

pub(super) fn bounded_groups(
    table: &Table<'_>,
    index: usize,
    limit: usize,
    facet: bool,
    message: &str,
) -> Result<(), AppError> {
    let mut groups = BTreeSet::new();
    for row in table.rows {
        let value = table.value(row, index)?;
        groups.insert(if facet {
            facet_category(&value)?
        } else {
            category(&value)
        });
        if groups.len() > limit {
            return Err(invalid(message));
        }
    }
    Ok(())
}

pub(super) fn histogram(chart: &Chart, table: &Table<'_>) -> Result<(), AppError> {
    if table.reserved() {
        return Err(invalid("This chart reserves __mash_ presentation fields."));
    }
    let edges = chart
        .bins
        .as_deref()
        .ok_or_else(|| invalid("Histogram bins must be finite, strictly increasing edges."))?;
    let (Some(first), Some(last)) = (edges.first(), edges.last()) else {
        return Err(invalid(
            "Histogram bins must be finite, strictly increasing edges.",
        ));
    };
    if let Some(color) = &chart.color {
        // Null observations still count towards the group cap.
        bounded_groups(
            table,
            table.index(color)?,
            100,
            false,
            "Histograms support at most 100 color groups.",
        )?;
    }
    let x = table.index(&chart.x)?;
    let mut observed = false;
    for row in table.rows {
        let value = table.value(row, x)?;
        if matches!(&*value, Scalar::Null) {
            continue;
        }
        let number = finite(&value)
            .ok_or_else(|| invalid("Histogram observations must be finite numbers or null."))?;
        let inside = match &*value {
            Scalar::Integer(integer) => {
                integer_cmp_float(*integer, *first) != Ordering::Less
                    && integer_cmp_float(*integer, *last) != Ordering::Greater
            }
            _ => first <= &number && &number <= last,
        };
        if chart.overflow != Some(true) && !inside {
            return Err(invalid(
                "Histogram values exceed the bin edges. Enable overflow or widen bins.",
            ));
        }
        observed = true;
    }
    if !observed {
        return Err(invalid(
            "A histogram needs at least one finite observation.",
        ));
    }
    Ok(())
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "Finite float checked within i64 bounds; fractional remainder is compared separately"
)]
fn integer_cmp_float(integer: i64, number: f64) -> Ordering {
    // Python compares integer observations to bin edges without first rounding
    // the integer. This matters for adjacent values above 2^53 and at i64::MAX.
    if number >= 9_223_372_036_854_775_808.0 {
        return Ordering::Less;
    }
    if number < -9_223_372_036_854_775_808.0 {
        return Ordering::Greater;
    }
    match integer.cmp(&(number as i64)) {
        Ordering::Equal if number.fract() > 0.0 => Ordering::Less,
        Ordering::Equal if number.fract() < 0.0 => Ordering::Greater,
        comparison => comparison,
    }
}

pub(super) fn weights(chart: &Chart, table: &Table<'_>) -> Result<(), AppError> {
    if chart.color.as_ref().is_some_and(|color| color != &chart.x) {
        return Err(invalid("Pie color must use the category x column."));
    }
    if table.reserved() {
        return Err(invalid("This chart reserves __mash_ presentation fields."));
    }
    if table.rows.len() > 100 {
        return Err(invalid("Pie charts support at most 100 categories."));
    }
    let x = table.index(&chart.x)?;
    let y = table.index(
        chart
            .y
            .as_deref()
            .ok_or_else(|| invalid("This chart requires a y column."))?,
    )?;
    let mut categories = BTreeSet::new();
    let mut partials = Vec::new();
    for row in table.rows {
        let weight = finite(&*table.value(row, y)?)
            .filter(|weight| *weight >= 0.0)
            .ok_or_else(|| invalid("Pie weights must be nonnegative finite numbers."))?;
        if !categories.insert(category(&*table.value(row, x)?)) {
            return Err(invalid(
                "Pie charts require one row per category. Aggregate duplicate categories in SQL.",
            ));
        }
        add_weight(&mut partials, weight)?;
    }
    let total: f64 = partials.iter().rev().sum();
    if !total.is_finite() {
        return Err(invalid("The total pie weight must be finite."));
    }
    if total <= 0.0 {
        return Err(invalid("A pie chart needs a positive total weight."));
    }
    Ok(())
}

fn add_weight(partials: &mut Vec<f64>, mut weight: f64) -> Result<(), AppError> {
    // Error-free partial sums mirror math.fsum's finite-total check. A plain
    // left fold may spuriously overflow after rounding many small weights.
    let mut kept = 0;
    for index in 0..partials.len() {
        let mut other = partials[index];
        if weight.abs() < other.abs() {
            std::mem::swap(&mut weight, &mut other);
        }
        let high = weight + other;
        if !high.is_finite() {
            return Err(invalid("The total pie weight must be finite."));
        }
        let low = other - (high - weight);
        if low != 0.0 {
            partials[kept] = low;
            kept += 1;
        }
        weight = high;
    }
    partials.truncate(kept);
    partials.push(weight);
    Ok(())
}

pub(super) fn wordcloud(chart: &Chart, table: &Table<'_>) -> Result<(), AppError> {
    if table.rows.len() > 25 || table.reserved() {
        return Err(invalid(
            "Word clouds accept at most 25 rows and reserve __mash_ presentation fields.",
        ));
    }
    let x = table.index(&chart.x)?;
    let y = table.index(
        chart
            .y
            .as_deref()
            .ok_or_else(|| invalid("This chart requires a y column."))?,
    )?;
    for row in table.rows {
        if !matches!(&*table.value(row, x)?, Scalar::Text(text) if !text.trim_matches(super::decimal::whitespace).is_empty())
            || finite(&*table.value(row, y)?).is_none_or(|weight| weight <= 0.0)
        {
            return Err(invalid(
                "Word clouds require text and positive finite numeric weights.",
            ));
        }
    }
    Ok(())
}

pub(super) fn regions(chart: &Chart, table: &Table<'_>) -> Result<(), AppError> {
    let color = chart
        .color
        .as_deref()
        .ok_or_else(|| invalid("Regions require a scatter chart, color and no facet."))?;
    if table.rows.len() > 10_000 {
        return Err(invalid(
            "Regions support at most 10000 points and 51 groups.",
        ));
    }
    bounded_groups(
        table,
        table.index(color)?,
        51,
        false,
        "Regions support at most 10000 points and 51 groups.",
    )?;
    if table.reserved() {
        return Err(invalid("Regions reserve __mash_ fields."));
    }
    let coordinates = [
        table.index(&chart.x)?,
        table.index(
            chart
                .y
                .as_deref()
                .ok_or_else(|| invalid("This chart requires a y column."))?,
        )?,
    ];
    for row in table.rows {
        for index in coordinates {
            if finite(&*table.value(row, index)?).is_none() {
                return Err(invalid("Region coordinates must be finite numbers."));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "chart_group_tests.rs"]
mod tests;
