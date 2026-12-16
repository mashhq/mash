use super::super::Scalar;
use super::{FieldKind, Filter};
use crate::AppError;
use sea_query::{Cond, Condition, Expr, ExprTrait, Func};

pub(super) fn value(value: &Scalar) -> Result<Expr, AppError> {
    Ok(match value {
        Scalar::Null => Expr::cust("NULL"),
        Scalar::Boolean(value) => Expr::val(*value),
        Scalar::Integer(value) => Expr::val(*value),
        Scalar::Number(value) if value.is_finite() => Expr::val(*value),
        Scalar::Text(value) => Expr::val(value.clone()),
        Scalar::Number(_) => return Err(AppError::usage("builder numbers must be finite")),
    })
}

fn typed_value(value: &Scalar, kind: FieldKind) -> Result<Expr, AppError> {
    let valid = matches!(
        (kind, value),
        (_, Scalar::Null)
            | (FieldKind::Boolean, Scalar::Boolean(_))
            | (FieldKind::Text | FieldKind::Timestamp, Scalar::Text(_))
            | (FieldKind::Integer, Scalar::Integer(_))
            | (FieldKind::Number, Scalar::Integer(_) | Scalar::Number(_))
    );
    if !valid {
        let kind = match kind {
            FieldKind::Text => "text",
            FieldKind::Boolean => "boolean",
            FieldKind::Integer => "integer",
            FieldKind::Number => "number",
            FieldKind::Timestamp => "timestamp",
        };
        return Err(AppError::usage(format!(
            "filter value does not match the {kind} field"
        )));
    }
    if kind == FieldKind::Timestamp
        && let Scalar::Text(text) = value
    {
        text.parse::<jiff::Timestamp>().map_err(|_| {
            AppError::usage(
                "timestamp filters require an RFC3339 instant with an explicit time zone",
            )
        })?;
        return Ok(Func::cast_as(Expr::val(text.clone()), "timestamp with time zone").into());
    }
    self::value(value)
}

pub(super) fn compile(
    filter: &Filter,
    resolve: &impl Fn(&str) -> Result<(Expr, FieldKind), AppError>,
) -> Result<Condition, AppError> {
    let expression = match filter {
        Filter::And { filters } | Filter::Or { filters } => {
            let mut condition = if matches!(filter, Filter::And { .. }) {
                Cond::all()
            } else {
                Cond::any()
            };
            for child in filters {
                condition = condition.add(compile(child, resolve)?);
            }
            return Ok(condition);
        }
        Filter::Not { filter } => return Ok(compile(filter, resolve)?.not()),
        Filter::IsNull { field } => resolve(field)?.0.is_null(),
        Filter::IsNotNull { field } => resolve(field)?.0.is_not_null(),
        Filter::Contains {
            field,
            value,
            case_sensitive,
        } => {
            let (mut expression, kind) = resolve(field)?;
            if kind != FieldKind::Text {
                return Err(AppError::usage("contains requires a text field"));
            }
            let mut needle = Expr::val(value.clone());
            if !case_sensitive {
                expression = Func::lower(expression).into();
                needle = Func::lower(needle).into();
            }
            Expr::cust_with_exprs("position($1 IN $2)", [needle, expression]).gt(0)
        }
        Filter::In { field, values } | Filter::NotIn { field, values } => {
            let (expression, kind) = resolve(field)?;
            if values.iter().any(|value| matches!(value, Scalar::Null)) {
                return Err(AppError::usage(
                    "membership values cannot be NULL; combine an explicit is_null or is_not_null filter",
                ));
            }
            let values = values
                .iter()
                .map(|value| typed_value(value, kind))
                .collect::<Result<Vec<_>, _>>()?;
            if matches!(filter, Filter::In { .. }) {
                expression.is_in(values)
            } else {
                expression.is_not_in(values)
            }
        }
        Filter::Eq { field, value }
        | Filter::Ne { field, value }
        | Filter::Lt { field, value }
        | Filter::Lte { field, value }
        | Filter::Gt { field, value }
        | Filter::Gte { field, value } => {
            let (expression, kind) = resolve(field)?;
            if matches!(value, Scalar::Null) {
                return match filter {
                    Filter::Eq { .. } => Ok(Cond::all().add(expression.is_null())),
                    Filter::Ne { .. } => Ok(Cond::all().add(expression.is_not_null())),
                    _ => Err(AppError::usage(
                        "NULL supports equality and explicit null checks",
                    )),
                };
            }
            let value = typed_value(value, kind)?;
            match filter {
                Filter::Eq { .. } => expression.eq(value),
                Filter::Ne { .. } => expression.ne(value),
                Filter::Lt { .. } => expression.lt(value),
                Filter::Lte { .. } => expression.lte(value),
                Filter::Gt { .. } => expression.gt(value),
                Filter::Gte { .. } => expression.gte(value),
                _ => return Err(AppError::internal("expected a comparison filter")),
            }
        }
    };
    Ok(Cond::all().add(expression))
}

pub(super) fn uses_field(filter: &Filter, name: &str) -> bool {
    match filter {
        Filter::And { filters } | Filter::Or { filters } => {
            filters.iter().any(|filter| uses_field(filter, name))
        }
        Filter::Not { filter } => uses_field(filter, name),
        Filter::Eq { field, .. }
        | Filter::Ne { field, .. }
        | Filter::Lt { field, .. }
        | Filter::Lte { field, .. }
        | Filter::Gt { field, .. }
        | Filter::Gte { field, .. }
        | Filter::In { field, .. }
        | Filter::NotIn { field, .. }
        | Filter::IsNull { field }
        | Filter::IsNotNull { field }
        | Filter::Contains { field, .. } => field == name,
    }
}

pub(super) fn validate(
    filter: &Filter,
    depth: usize,
    remaining: &mut usize,
) -> Result<(), AppError> {
    if depth > 8 || *remaining == 0 {
        return Err(AppError::usage(
            "builder filters exceed depth 8 or 128 conditions",
        ));
    }
    *remaining -= 1;
    match filter {
        Filter::And { filters } | Filter::Or { filters } => {
            if filters.is_empty() {
                return Err(AppError::usage("and/or filters require at least one child"));
            }
            for child in filters {
                validate(child, depth + 1, remaining)?;
            }
        }
        Filter::Not { filter } => validate(filter, depth + 1, remaining)?,
        Filter::In { values, .. } | Filter::NotIn { values, .. } if values.len() > 256 => {
            return Err(AppError::usage(
                "membership filters support at most 256 values",
            ));
        }
        _ => {}
    }
    Ok(())
}
