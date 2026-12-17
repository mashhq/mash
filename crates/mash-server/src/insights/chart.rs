//! The old chart operation, without a numerical runtime or altered data rows.
use super::chart_metadata::objects;
use super::dispatch::Code;
use super::{budget, chart_metadata, chart_rows, chart_wire, dispatch};
use mash_protocol::{
    analytics::{Column, Limits, Scalar},
    insights::Chart,
};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Chart,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    operation: Operation,
    #[serde(deserialize_with = "objects::one")]
    result: Input,
    #[serde(deserialize_with = "chart_wire::deserialize")]
    chart: Chart,
    #[serde(default, deserialize_with = "objects::one")]
    limits: Limits,
}

// This operation's legacy input accepts descriptive provenance vocabulary
// beyond canonical Provider. This boundary is not another canonical ResultSet.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(deserialize_with = "objects::many")]
    columns: Vec<Column>,
    #[serde(deserialize_with = "chart_rows::deserialize")]
    rows: Vec<Vec<Scalar>>,
    #[serde(default)]
    truncated: bool,
    provenance: chart_metadata::Provenance,
    #[serde(
        default,
        rename = "visualization",
        deserialize_with = "chart_wire::optional"
    )]
    _visualization: Option<Chart>,
    #[serde(default)]
    warnings: Vec<String>,
}

#[derive(Serialize)]
struct Success<'a> {
    ok: bool,
    result: Output<'a>,
}

#[derive(Serialize)]
struct Output<'a> {
    columns: &'a [Column],
    rows: &'a [Vec<Scalar>],
    truncated: bool,
    provenance: &'a chart_metadata::Provenance,
    visualization: chart_wire::Wire<'a>,
    warnings: &'a [String],
}

impl Request {
    fn output(&self, rows: usize) -> Success<'_> {
        Success {
            ok: true,
            result: Output {
                columns: &self.result.columns,
                rows: &self.result.rows[..rows],
                truncated: self.result.truncated || rows != self.result.rows.len(),
                provenance: &self.result.provenance,
                visualization: chart_wire::Wire(&self.chart),
                warnings: &self.result.warnings,
            },
        }
    }
}

struct Count {
    bytes: usize,
    maximum: usize,
}

impl Write for Count {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes = self
            .bytes
            .checked_add(bytes.len())
            .filter(|count| *count <= self.maximum)
            .ok_or_else(|| io::Error::other("chart output byte budget"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn size(value: &impl Serialize, maximum: usize) -> Option<usize> {
    let mut counter = Count { bytes: 0, maximum };
    serde_json::to_writer(&mut counter, value).ok()?;
    Some(counter.bytes)
}

pub(super) fn execute(body: &[u8]) -> Vec<u8> {
    match budget::check(body, budget::DECODED_BYTES) {
        Err(budget::Refusal::Invalid) => return dispatch::invalid_request(),
        Err(budget::Refusal::TooLarge) => {
            return dispatch::failure(
                Code::InputTooLarge,
                "Chart decoded allocation estimate exceeds 512 MiB; use a smaller result.",
            );
        }
        Ok(()) => {}
    }
    let mut decoder = serde_json::Deserializer::from_slice(body);
    let Ok(request) = objects::one::<_, Request>(&mut decoder) else {
        return dispatch::invalid_request();
    };
    let Operation::Chart = request.operation;
    // Both are parsed to enforce their legacy input schema even though the
    // new visualization replaces the previous hint. max_rows stays ignored.
    if !(1..=100_000).contains(&request.limits.max_rows)
        || !(1024..=16_000_000).contains(&request.limits.max_bytes)
        || !(1..=120_000).contains(&request.limits.timeout_ms)
        || request.result.provenance.validate().is_err()
    {
        return dispatch::invalid_request();
    }
    // Validate every row BEFORE deciding which prefix fits the output budget.
    if let Err(error) = request
        .chart
        .validate_rows(&request.result.columns, &request.result.rows)
    {
        return dispatch::failure(Code::InvalidChart, &error.error.message);
    }
    encode(&request)
}

fn encode(request: &Request) -> Vec<u8> {
    let maximum = request.limits.max_bytes as usize;
    let mut count = request.result.rows.len();
    let mut bytes = size(&request.output(count), maximum);
    if bytes.is_none() {
        if size(&request.output(0), maximum).is_none() {
            return dispatch::failure(
                Code::ResultTooLarge,
                "Result metadata exceeds the byte limit.",
            );
        }
        let (mut lower, mut upper) = (0, count);
        // The metadata and chart are fixed; encoded row prefix length is
        // monotonic. Count without allocating/cloning a second table.
        while lower < upper {
            let middle = lower + (upper - lower).div_ceil(2);
            if size(&request.output(middle), maximum).is_some() {
                lower = middle;
            } else {
                upper = middle - 1;
            }
        }
        count = lower;
        bytes = size(&request.output(count), maximum);
    }
    let Some(bytes) = bytes else {
        return dispatch::failure(Code::WorkerFailed, "Unable to encode chart result.");
    };
    let mut output = Vec::with_capacity(bytes);
    if serde_json::to_writer(&mut output, &request.output(count)).is_err() {
        return dispatch::failure(Code::WorkerFailed, "Unable to encode chart result.");
    }
    output
}

#[cfg(test)]
pub(super) mod tests;
