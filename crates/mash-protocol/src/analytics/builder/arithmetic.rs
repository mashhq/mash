use super::super::Scalar;
use super::{Arithmetic, FieldKind, filters};
use crate::AppError;
use sea_query::{Expr, ExprTrait, Func};
use std::collections::BTreeMap;

pub(super) fn compile(
    expression: &Arithmetic,
    aliases: &BTreeMap<String, FieldKind>,
) -> Result<Expr, AppError> {
    match expression {
        Arithmetic::Alias { name } | Arithmetic::Total { name } => {
            if !aliases
                .get(name)
                .is_some_and(|kind| matches!(kind, FieldKind::Integer | FieldKind::Number))
            {
                return Err(AppError::usage(format!(
                    "arithmetic alias {name:?} must name an earlier numeric output"
                )));
            }
            let column = Expr::col(name.clone());
            if matches!(expression, Arithmetic::Total { .. }) {
                Ok(Expr::cust_with_expr("sum($1) OVER ()", column))
            } else {
                Ok(column)
            }
        }
        Arithmetic::Literal { value } => {
            if !matches!(value, Scalar::Integer(_) | Scalar::Number(_)) {
                return Err(AppError::usage("arithmetic literals must be numeric"));
            }
            filters::value(value)
        }
        Arithmetic::Add { left, right } => {
            Ok(compile(left, aliases)?.add(compile(right, aliases)?))
        }
        Arithmetic::Subtract { left, right } => {
            Ok(compile(left, aliases)?.sub(compile(right, aliases)?))
        }
        Arithmetic::Multiply { left, right } => {
            Ok(compile(left, aliases)?.mul(compile(right, aliases)?))
        }
        Arithmetic::Divide { left, right } => {
            let numerator = Func::cast_as(compile(left, aliases)?, "numeric");
            let denominator = Func::cust("nullif").args([compile(right, aliases)?, Expr::val(0)]);
            Ok(Expr::from(numerator).div(denominator))
        }
    }
}
