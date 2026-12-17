use super::{Table, invalid, numeric};
use crate::AppError;
use crate::insights::{Chart, ChartKind, ChartOrientation};

fn temporal(kind: &str) -> bool {
    kind.starts_with("DATE") || kind.starts_with("TIMESTAMP")
}

pub(super) fn validate(chart: &Chart, table: &Table<'_>) -> Result<(), AppError> {
    if matches!(chart.kind, ChartKind::Histogram) {
        if !numeric(table.kind(&chart.x)?) {
            return Err(invalid("The histogram x column must be numeric."));
        }
        return Ok(());
    }
    let y = chart
        .y
        .as_deref()
        .ok_or_else(|| invalid("This chart requires a y column."))?;
    if matches!(chart.kind, ChartKind::RangeBar) {
        let end = chart
            .x_end
            .as_deref()
            .ok_or_else(|| invalid("Range bars require temporal x and x_end columns."))?;
        if !temporal(table.kind(&chart.x)?) || !temporal(table.kind(end)?) {
            return Err(invalid("Range bars require temporal x and x_end columns."));
        }
        if numeric(table.kind(y)?) || temporal(table.kind(y)?) {
            return Err(invalid("Range bars require a categorical y column."));
        }
    }
    let horizontal = matches!(chart.orientation, Some(ChartOrientation::Horizontal));
    let axis = if horizontal { chart.x.as_str() } else { y };
    if !matches!(chart.kind, ChartKind::Heatmap | ChartKind::RangeBar)
        && !numeric(table.kind(axis)?)
    {
        return Err(invalid(if horizontal {
            "The x column must be numeric."
        } else {
            "The y column must be numeric."
        }));
    }
    if horizontal && numeric(table.kind(y)?) {
        return Err(invalid(
            "Horizontal bars require a categorical or temporal y column.",
        ));
    }
    if matches!(chart.kind, ChartKind::Scatter) && !numeric(table.kind(&chart.x)?) {
        return Err(invalid("The scatter x column must be numeric."));
    }
    if matches!(chart.kind, ChartKind::Heatmap) {
        let color = chart
            .color
            .as_deref()
            .ok_or_else(|| invalid("A heatmap requires a color column."))?;
        if !numeric(table.kind(color)?) {
            return Err(invalid("Heatmap color must be numeric."));
        }
    }
    Ok(())
}
