use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[path = "chart_rows.rs"]
mod rows;

/// Renderer-neutral chart hint: which result columns to draw and how.
///
/// Mash returns the data and this hint; each surface draws it with its own
/// tools. Columns name the result's columns. Draw rows in their returned
/// order (the query's ORDER BY is the sort), except a heatmap's numeric and
/// date axes, which ascend. Stacked kinds stack the y values of each color
/// group from zero. `x_title` and `y_title` name the axes and carry units,
/// for example "Seconds".
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Chart {
    /// Chart kind. A heatmap draws one cell per row at x and y, shaded by
    /// the numeric color column.
    #[serde(rename = "type")]
    pub kind: ChartKind,
    /// Column for the categories or positions along the horizontal axis.
    pub x: String,
    /// Column for the measured value; a heatmap's vertical category.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
    /// Range bars only: column for each bar's end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 256))]
    pub x_end: Option<String>,
    /// Column that splits rows into series (one colour each); a heatmap's cell value.
    pub color: Option<String>,
    /// Series in colour order; series outside it follow.
    pub color_domain: Option<Vec<String>>,
    /// Suggested chart title.
    pub title: Option<String>,
    /// Scatter only: column whose values each get their own panel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 256))]
    pub facet: Option<String>,
    /// Scatter only: draw color groups as regions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<ChartLayout>,
    /// Bar kinds only: horizontal puts categories on the vertical axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<ChartOrientation>,
    /// Columns to show when pointing at a mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 32))]
    pub tooltip: Option<Vec<String>>,
    /// Histograms only: increasing bin edges over the numeric x column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 2, max = 201))]
    pub bins: Option<Vec<f64>>,
    /// Histograms only: add underflow and overflow bins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<bool>,
    /// Histograms only: show shares within each color group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize: Option<ChartNormalization>,
    /// Horizontal axis title, with its unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 256))]
    pub x_title: Option<String>,
    /// Vertical axis title, with its unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 256))]
    pub y_title: Option<String>,
}

impl Chart {
    pub fn validate(&self) -> Result<(), crate::AppError> {
        self.validate_distribution()?;
        if matches!(self.kind, ChartKind::RangeBar) != self.x_end.is_some()
            || self
                .x_end
                .as_ref()
                .is_some_and(|column| column.trim().is_empty() || column.chars().count() > 256)
        {
            return Err(crate::AppError::usage(
                "range bars require an end column of 1–256 characters",
            ));
        }
        if self.layout.is_some()
            && (!matches!(self.kind, ChartKind::Scatter)
                || self.color.is_none()
                || self.facet.is_some())
        {
            return Err(crate::AppError::usage(
                "regions layout requires a scatter chart, a color column and no facet",
            ));
        }
        if self.facet.as_ref().is_some_and(|facet| {
            facet.is_empty()
                || facet.chars().count() > 256
                || !matches!(self.kind, ChartKind::Scatter)
        }) {
            return Err(crate::AppError::usage(
                "chart facets require a scatter chart and a column name of 1–256 characters",
            ));
        }
        Ok(())
    }

    fn validate_distribution(&self) -> Result<(), crate::AppError> {
        if matches!(self.kind, ChartKind::Histogram) {
            if self.y.is_some()
                || self.tooltip.is_some()
                || self.bins.as_ref().is_none_or(|bins| {
                    !(2..=201).contains(&bins.len())
                        || bins.iter().any(|edge| !edge.is_finite())
                        || bins.windows(2).any(|pair| pair[0] >= pair[1])
                })
            {
                return Err(crate::AppError::usage(
                    "histograms require increasing finite bin edges and no y or custom tooltip",
                ));
            }
        } else if self.y.is_none()
            || self.bins.is_some()
            || self.overflow == Some(true)
            || self.normalize.is_some()
        {
            return Err(crate::AppError::usage(
                "this chart requires y and does not accept histogram options",
            ));
        }
        if matches!(self.orientation, Some(ChartOrientation::Horizontal))
            && !matches!(self.kind, ChartKind::Bar | ChartKind::StackedBar)
        {
            return Err(crate::AppError::usage(
                "horizontal orientation requires a bar chart",
            ));
        }
        if self
            .tooltip
            .as_ref()
            .is_some_and(|fields| fields.len() > 32)
            || self
                .x_title
                .as_ref()
                .is_some_and(|title| title.chars().count() > 256)
            || self
                .y_title
                .as_ref()
                .is_some_and(|title| title.chars().count() > 256)
        {
            return Err(crate::AppError::usage(
                "chart labels or tooltips exceed their limits",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartOrientation {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartNormalization {
    WithinColor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartLayout {
    Regions,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    StackedArea,
    Bar,
    Line,
    Scatter,
    Heatmap,
    StackedBar,
    Wordcloud,
    RangeBar,
    Pie,
    Donut,
    Histogram,
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod tests;
