//! A measure run through the service's builder route, each numeric
//! cell of the result becoming a figure an answer can cite.
use super::context::Context as Run;
use super::lookups::{Found, scalar_number};
use super::types::Measure;
use crate::AppError;
use crate::analytics::Scalar;

pub(crate) async fn run(run: &mut Run<'_>, measure: &Measure) -> Result<Found, AppError> {
    let (request, units) =
        super::measure::request(measure, run.nodes.clone(), &run.scope, &run.time_zone)
            .map_err(|problem| AppError::usage(format!("measure: {problem}")))?;
    let response = crate::shared::client::analytics::builder_query(
        crate::core::required_shared(run.configuration)?,
        &request,
    )
    .await?;
    let result = response.result;
    let unit = |name: &str| {
        units
            .iter()
            .find(|(alias, _)| alias == name)
            .map(|(_, unit)| unit.as_str())
    };
    let mut found = Found {
        truncated: result.truncated,
        coverage: result.provenance.coverage.clone(),
        revision: Some(result.provenance.source_revision.clone()),
        ..Found::default()
    };
    for row in &result.rows {
        let labels: Vec<String> = result
            .columns
            .iter()
            .zip(row)
            .filter(|(column, _)| unit(&column.name).is_none())
            .map(|(column, value)| format!("{} {}", column.name, shown(value)))
            .collect();
        for (column, value) in result.columns.iter().zip(row) {
            let Some(unit) = unit(&column.name) else {
                continue;
            };
            let Some(number) = scalar_number(value) else {
                continue;
            };
            let label = if labels.is_empty() {
                column.name.clone()
            } else {
                format!("{} for {}", column.name, labels.join(", "))
            };
            let figure = run.figure(&label, number, unit);
            found.figures.push(figure);
        }
    }
    Ok(found)
}

fn shown(value: &Scalar) -> String {
    match value {
        Scalar::Null => "unknown".into(),
        Scalar::Boolean(value) => value.to_string(),
        Scalar::Integer(value) => value.to_string(),
        Scalar::Number(value) => value.to_string(),
        Scalar::Text(text) => text.clone(),
    }
}
