use super::super::{Scalar, sql};
use crate::AppError;
use sea_query::{Value, Values};
use sqlparser::{
    ast::{Expr, Value as SqlValue, VisitMut, VisitorMut},
    dialect::PostgreSqlDialect,
    parser::Parser,
};
use std::{collections::BTreeMap, ops::ControlFlow};

#[derive(serde::Serialize)]
pub(super) struct LogicalQuery {
    pub sql: String,
    pub parameters: BTreeMap<String, Scalar>,
}

pub(super) fn adapt(sql: &str, values: Values) -> Result<LogicalQuery, AppError> {
    let parameters = values
        .0
        .into_iter()
        .enumerate()
        .map(|(index, value)| Ok((format!("value_{}", index + 1), scalar(value)?)))
        .collect::<Result<BTreeMap<_, _>, AppError>>()?;
    let mut statements = Parser::parse_sql(&PostgreSqlDialect {}, sql)
        .map_err(|error| AppError::usage(error.to_string()))?;
    let mut rewrite = NamedParameters {
        count: parameters.len(),
    };
    if let ControlFlow::Break(error) = statements.visit(&mut rewrite) {
        return Err(error);
    }
    if statements.len() != 1 {
        return Err(AppError::usage("expected one generated statement"));
    }
    let sql = statements[0].to_string();
    sql::check(&sql, &parameters.keys().cloned().collect::<Vec<_>>())?;
    Ok(LogicalQuery { sql, parameters })
}

struct NamedParameters {
    count: usize,
}

impl VisitorMut for NamedParameters {
    type Break = AppError;

    fn pre_visit_expr(&mut self, expression: &mut Expr) -> ControlFlow<Self::Break> {
        if let Expr::Value(value) = expression
            && let SqlValue::Placeholder(name) = &mut value.value
        {
            let Some(index) = name
                .strip_prefix('$')
                .and_then(|value| value.parse::<usize>().ok())
            else {
                return ControlFlow::Break(AppError::usage(
                    "expected a numbered SeaQuery placeholder",
                ));
            };
            if !(1..=self.count).contains(&index) {
                return ControlFlow::Break(AppError::usage("generated placeholder has no value"));
            }
            *name = format!("$value_{index}");
        }
        ControlFlow::Continue(())
    }
}

pub(super) fn scalar(value: Value) -> Result<Scalar, AppError> {
    let scalar =
        match value {
            Value::Bool(Some(value)) => Scalar::Boolean(value),
            Value::TinyInt(Some(value)) => Scalar::Integer(value.into()),
            Value::SmallInt(Some(value)) => Scalar::Integer(value.into()),
            Value::Int(Some(value)) => Scalar::Integer(value.into()),
            Value::BigInt(Some(value)) => Scalar::Integer(value),
            Value::TinyUnsigned(Some(value)) => Scalar::Integer(value.into()),
            Value::SmallUnsigned(Some(value)) => Scalar::Integer(value.into()),
            Value::Unsigned(Some(value)) => Scalar::Integer(value.into()),
            Value::BigUnsigned(Some(value)) => Scalar::Integer(value.try_into().map_err(|_| {
                AppError::usage("unsigned value exceeds Mash's signed integer range")
            })?),
            Value::Float(Some(value)) => Scalar::Number(value.into()),
            Value::Double(Some(value)) => Scalar::Number(value),
            Value::String(Some(value)) => Scalar::Text(value),
            Value::Char(Some(value)) => Scalar::Text(value.to_string()),
            Value::Bool(None)
            | Value::TinyInt(None)
            | Value::SmallInt(None)
            | Value::Int(None)
            | Value::BigInt(None)
            | Value::TinyUnsigned(None)
            | Value::SmallUnsigned(None)
            | Value::Unsigned(None)
            | Value::BigUnsigned(None)
            | Value::Float(None)
            | Value::Double(None)
            | Value::String(None)
            | Value::Char(None) => Scalar::Null,
            Value::Bytes(_) | Value::Enum(_) => {
                return Err(AppError::usage("value type is outside Mash Scalar"));
            }
        };
    if matches!(scalar, Scalar::Number(number) if !number.is_finite()) {
        return Err(AppError::usage("Mash Scalar requires finite numbers"));
    }
    Ok(scalar)
}
