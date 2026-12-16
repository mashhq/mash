use super::{Column, Scalar};
use crate::AppError;
use serde_json::value::RawValue;
use sqlx::{Column as _, TypeInfo, postgres::PgColumn};
use std::collections::{BTreeMap, HashSet};

pub(super) fn columns(columns: &[PgColumn]) -> Result<Vec<Column>, AppError> {
    let mut names = HashSet::new();
    columns
        .iter()
        .map(|column| {
            if !names.insert(column.name()) {
                return Err(AppError::usage(
                    "query result columns need unique names; add AS aliases",
                ));
            }
            let kind = column.type_info().name();
            if !matches!(
                kind,
                "BOOL"
                    | "INT2"
                    | "INT4"
                    | "INT8"
                    | "NUMERIC"
                    | "FLOAT4"
                    | "FLOAT8"
                    | "TEXT"
                    | "VARCHAR"
                    | "BPCHAR"
                    | "DATE"
                    | "TIMESTAMP"
                    | "TIMESTAMPTZ"
                    | "TIME"
                    | "UUID"
                    | "UNKNOWN"
            ) {
                return Err(AppError::usage(
                    "query result must contain scalar values; cast complex values to text",
                ));
            }
            Ok(Column {
                name: column.name().to_owned(),
                kind: kind.to_owned(),
            })
        })
        .collect()
}

pub(super) fn row(text: &str, columns: &[Column]) -> Result<Vec<Scalar>, AppError> {
    let values: BTreeMap<String, Box<RawValue>> = serde_json::from_str(text)
        .map_err(|_| AppError::database_data("analytical row is invalid JSON"))?;
    columns
        .iter()
        .map(|column| {
            let raw = values
                .get(&column.name)
                .ok_or_else(|| AppError::database_data("analytical column is missing"))?
                .get();
            if raw == "null" {
                return Ok(Scalar::Null);
            }
            match column.kind.as_str() {
                // Exact decimals and integers outside JavaScript's safe range cross
                // the JSON boundary as strings, preserving SDK and chart fidelity.
                "NUMERIC" => Ok(Scalar::Text(raw.trim_matches('"').to_owned())),
                "INT8" => {
                    let number: i64 = serde_json::from_str(raw).map_err(invalid)?;
                    if number.unsigned_abs() > 9_007_199_254_740_991 {
                        Ok(Scalar::Text(number.to_string()))
                    } else {
                        Ok(Scalar::Integer(number))
                    }
                }
                "FLOAT4" | "FLOAT8" => {
                    let value: f64 = serde_json::from_str(raw)
                        .map_err(|_| AppError::usage("query produced a non-finite number"))?;
                    if !value.is_finite() {
                        return Err(AppError::usage("query produced a non-finite number"));
                    }
                    Ok(Scalar::Number(value))
                }
                _ => serde_json::from_str(raw).map_err(invalid),
            }
        })
        .collect()
}

fn invalid(_: serde_json::Error) -> AppError {
    AppError::database_data("analytical result has an invalid scalar value")
}
