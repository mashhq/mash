use super::{identifier, invalid};
use crate::AppError;
use sqlparser::ast::{BinaryOperator, DataType, Expr, UnaryOperator, Value};

const FUNCTIONS: &[&str] = &[
    "count",
    "sum",
    "avg",
    "min",
    "max",
    "stddev",
    "stddev_pop",
    "stddev_samp",
    "variance",
    "var_pop",
    "var_samp",
    "percentile_cont",
    "percentile_disc",
    "mode",
    "corr",
    "covar_pop",
    "covar_samp",
    "bool_and",
    "bool_or",
    "row_number",
    "rank",
    "dense_rank",
    "percent_rank",
    "cume_dist",
    "ntile",
    "lag",
    "lead",
    "first_value",
    "last_value",
    "nth_value",
    "coalesce",
    "nullif",
    "greatest",
    "least",
    "abs",
    "round",
    "ceil",
    "ceiling",
    "floor",
    "trunc",
    "sqrt",
    "power",
    "ln",
    "log",
    "exp",
    "mod",
    "width_bucket",
    "length",
    "char_length",
    "character_length",
    "octet_length",
    "lower",
    "upper",
    "trim",
    "btrim",
    "ltrim",
    "rtrim",
    "substring",
    "substr",
    "left",
    "right",
    "replace",
    "split_part",
    "concat",
    "concat_ws",
    "string_agg",
    "date_trunc",
    "date_part",
    "to_timestamp",
    "to_char",
    "make_date",
    "age",
    "now",
    "current_date",
    "current_timestamp",
    "timezone",
    // Deterministic text hashing, for order-independent fingerprints.
    "hashtextextended",
];

pub(super) fn check(
    expression: &mut Expr,
    parameters: &[String],
    used: &mut Vec<String>,
) -> Result<(), AppError> {
    let allowed = match expression {
        Expr::Function(function) => offered(function)?,
        Expr::Cast { data_type, .. } => safe_type(data_type),
        Expr::TypedString(value) => safe_type(&value.data_type),
        Expr::BinaryOp { op, .. } => matches!(
            op,
            BinaryOperator::Plus
                | BinaryOperator::Minus
                | BinaryOperator::Multiply
                | BinaryOperator::Divide
                | BinaryOperator::Modulo
                | BinaryOperator::StringConcat
                | BinaryOperator::Gt
                | BinaryOperator::Lt
                | BinaryOperator::GtEq
                | BinaryOperator::LtEq
                | BinaryOperator::Eq
                | BinaryOperator::NotEq
                | BinaryOperator::And
                | BinaryOperator::Or
        ),
        Expr::UnaryOp { op, .. } => matches!(
            op,
            UnaryOperator::Plus | UnaryOperator::Minus | UnaryOperator::Not
        ),
        Expr::Value(value) => match &mut value.value {
            Value::Placeholder(name) => {
                let key = name
                    .strip_prefix('$')
                    .ok_or_else(|| invalid("use named $parameters"))?;
                if key.is_empty()
                    || key.bytes().all(|byte| byte.is_ascii_digit())
                    || !parameters.iter().any(|parameter| parameter == key)
                {
                    return Err(invalid(
                        "SQL parameter is missing or uses a reserved numeric name",
                    ));
                }
                let index = if let Some(index) = used.iter().position(|parameter| parameter == key)
                {
                    index
                } else {
                    used.push(key.to_owned());
                    used.len() - 1
                };
                // $1 and $2 are reserved for the authenticated group and machine scope.
                *name = format!("${}", index + 3);
                true
            }
            Value::Number(_, _)
            | Value::SingleQuotedString(_)
            | Value::Boolean(_)
            | Value::Null
            | Value::DollarQuotedString(_)
            | Value::EscapedStringLiteral(_) => true,
            _ => false,
        },
        Expr::Identifier(_)
        | Expr::CompoundIdentifier(_)
        | Expr::IsFalse(_)
        | Expr::IsNotFalse(_)
        | Expr::IsTrue(_)
        | Expr::IsNotTrue(_)
        | Expr::IsNull(_)
        | Expr::IsNotNull(_)
        | Expr::IsUnknown(_)
        | Expr::IsNotUnknown(_)
        | Expr::IsDistinctFrom(_, _)
        | Expr::IsNotDistinctFrom(_, _)
        | Expr::In { .. }
        | Expr::Between { .. }
        | Expr::Like { .. }
        | Expr::ILike { .. }
        | Expr::AtTimeZone { .. }
        | Expr::Extract { .. }
        | Expr::Ceil { .. }
        | Expr::Floor { .. }
        | Expr::Position { .. }
        | Expr::Substring { .. }
        | Expr::Trim { .. }
        | Expr::Nested(_)
        | Expr::Case { .. }
        | Expr::Exists { .. }
        | Expr::Subquery(_)
        | Expr::GroupingSets(_)
        | Expr::Cube(_)
        | Expr::Rollup(_)
        | Expr::Tuple(_)
        | Expr::Interval(_) => true,
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(invalid(
            "unsupported analytical expression, function or type",
        ))
    }
}

/// Whether analytics offers the function as called; an error naming the
/// ones it offers when it does not offer the name at all.
fn offered(function: &sqlparser::ast::Function) -> Result<bool, AppError> {
    let name = identifier(&function.name)?;
    if !FUNCTIONS.contains(&name.as_str()) {
        return Err(unknown_function(&name));
    }
    Ok(!function.uses_odbc_syntax)
}

/// What a query calling a function analytics does not offer is told: the
/// ones it does, and the nearest by name.
fn unknown_function(name: &str) -> AppError {
    let shown: String = name.chars().take(64).collect();
    let closest = crate::history::analytics::failure::closest(name, FUNCTIONS.iter().copied())
        .map_or_default(|function| format!(" Did you mean {function}?"));
    AppError::usage(format!(
        "function {shown}() is not available in analytics.{closest} Available functions: {}",
        FUNCTIONS.join(", ")
    ))
}

fn safe_type(data_type: &DataType) -> bool {
    matches!(
        data_type,
        DataType::Text
            | DataType::Varchar(_)
            | DataType::Char(_)
            | DataType::Character(_)
            | DataType::CharacterVarying(_)
            | DataType::CharVarying(_)
            | DataType::Bool
            | DataType::Boolean
            | DataType::SmallInt(_)
            | DataType::Int2(_)
            | DataType::Int(_)
            | DataType::Int4(_)
            | DataType::Integer(_)
            | DataType::BigInt(_)
            | DataType::Int8(_)
            | DataType::Real
            | DataType::Float4
            | DataType::Float8
            | DataType::Float(_)
            | DataType::Double(_)
            | DataType::DoublePrecision
            | DataType::Numeric(_)
            | DataType::Decimal(_)
            | DataType::Dec(_)
            | DataType::Date
            | DataType::Time(_, _)
            | DataType::Timestamp(_, _)
            | DataType::Interval { .. }
    )
}
