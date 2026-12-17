use super::{Chart, ChartKind, ChartLayout};
use crate::AppError;
use crate::analytics::{Column, Scalar};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[path = "chart_axes.rs"]
mod axes;
#[path = "chart_decimal.rs"]
mod decimal;
#[path = "chart_groups.rs"]
mod groups;

pub(super) fn invalid(message: &str) -> AppError {
    AppError::usage(message)
}

pub(super) fn numeric(kind: &str) -> bool {
    [
        "INT", "BIGINT", "SMALLINT", "TINYINT", "HUGEINT", "UBIGINT", "DECIMAL", "NUMERIC",
        "DOUBLE", "FLOAT", "REAL",
    ]
    .iter()
    .any(|prefix| kind.starts_with(prefix))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Charts use renderer f64s; exact scalar rows are never changed"
)]
pub(super) fn finite(value: &Scalar) -> Option<f64> {
    match value {
        Scalar::Integer(number) => Some(*number as f64),
        Scalar::Number(number) if number.is_finite() => Some(*number),
        _ => None,
    }
}

pub(super) struct Table<'a> {
    columns: &'a [Column],
    pub rows: &'a [Vec<Scalar>],
    indices: BTreeMap<&'a str, usize>,
}

impl<'a> Table<'a> {
    fn new(columns: &'a [Column], rows: &'a [Vec<Scalar>]) -> Result<Self, AppError> {
        let mut indices = BTreeMap::new();
        for (index, column) in columns.iter().enumerate() {
            if indices.insert(column.name.as_str(), index).is_some() {
                return Err(invalid("Chart result column names must be unique."));
            }
        }
        if rows.iter().any(|row| row.len() != columns.len()) {
            return Err(invalid("Chart row widths must match result columns."));
        }
        Ok(Self {
            columns,
            rows,
            indices,
        })
    }

    pub fn index(&self, name: &str) -> Result<usize, AppError> {
        self.indices
            .get(name)
            .copied()
            .ok_or_else(|| invalid("Chart fields must name result columns."))
    }

    pub fn kind(&self, name: &str) -> Result<&str, AppError> {
        Ok(&self.columns[self.index(name)?].kind)
    }

    pub fn reserved(&self) -> bool {
        self.columns
            .iter()
            .any(|column| column.name.starts_with("__mash_"))
    }

    pub fn value<'r>(&self, row: &'r [Scalar], index: usize) -> Result<Cow<'r, Scalar>, AppError> {
        let value = row
            .get(index)
            .ok_or_else(|| invalid("Chart row widths must match result columns."))?;
        if (self.columns[index].kind.starts_with("NUMERIC")
            || self.columns[index].kind.starts_with("DECIMAL"))
            && let Scalar::Text(text) = value
        {
            return Ok(Cow::Owned(Scalar::Number(decimal::renderer(text)?)));
        }
        Ok(Cow::Borrowed(value))
    }
}

impl Chart {
    /// Validate a renderer-neutral hint against bounded analytical rows.
    /// Decimal strings are checked using renderer numbers without modifying rows.
    /// Duplicate columns and malformed row widths are refused before indexing.
    pub fn validate_rows(&self, columns: &[Column], rows: &[Vec<Scalar>]) -> Result<(), AppError> {
        let table = Table::new(columns, rows)?;
        self.validate()?;
        self.validate_input_bounds()?;
        if table.indices.contains_key("__mash_row") {
            return Err(invalid("Rename the reserved __mash_row column."));
        }
        let fields = std::iter::once(self.x.as_str())
            .chain(self.y.as_deref())
            .chain(self.x_end.as_deref())
            .chain(self.color.as_deref())
            .chain(self.facet.as_deref())
            .chain(self.tooltip.iter().flatten().map(String::as_str));
        let indices: BTreeSet<_> = fields
            .map(|name| table.index(name))
            .collect::<Result<_, _>>()?;
        for row in rows {
            for index in &indices {
                // Legacy checks convert referenced exact decimals before any
                // chart-specific check, but defer other numeric checks below.
                table.value(row, *index)?;
            }
        }
        axes::validate(self, &table)?;
        if let Some(facet) = &self.facet {
            groups::bounded_groups(
                &table,
                table.index(facet)?,
                51,
                true,
                "Use at most 51 panels in a scatter chart.",
            )?;
        }
        if matches!(self.kind, ChartKind::Wordcloud) {
            groups::wordcloud(self, &table)?;
        }
        if matches!(self.layout, Some(ChartLayout::Regions)) {
            groups::regions(self, &table)?;
        }
        for row in rows {
            for index in &indices {
                let value = table.value(row, *index)?;
                if numeric(&columns[*index].kind)
                    && !matches!(&*value, Scalar::Null)
                    && finite(&value).is_none()
                {
                    return Err(invalid("Numeric chart values must be finite numbers."));
                }
            }
        }
        match self.kind {
            ChartKind::Histogram => groups::histogram(self, &table)?,
            ChartKind::Pie | ChartKind::Donut => groups::weights(self, &table)?,
            _ => {}
        }
        Ok(())
    }

    fn validate_input_bounds(&self) -> Result<(), AppError> {
        let mut names = std::iter::once(self.x.as_str())
            .chain(self.y.as_deref())
            .chain(self.color.as_deref());
        if names.any(|name| !(1..=256).contains(&name.chars().count()))
            || self
                .color_domain
                .as_ref()
                .is_some_and(|domain| domain.len() > 100)
            || self
                .title
                .as_ref()
                .is_some_and(|title| title.chars().count() > 1000)
        {
            return Err(invalid(
                "Chart column names, color domain or title exceed their limits.",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "chart_rows_tests.rs"]
mod tests;
