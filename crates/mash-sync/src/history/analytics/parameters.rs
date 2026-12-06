use super::{Query, Scalar, sql};
use crate::AppError;
use sqlparser::{
    ast::{Expr, Value, VisitMut, VisitorMut},
    dialect::PostgreSqlDialect,
    parser::Parser,
};
use sqlx::{
    Arguments, Postgres, Type,
    postgres::{PgArguments, PgTypeInfo},
    types::Json,
};
use std::ops::ControlFlow;

/// NULL is a typed SQL literal, allowing PostgreSQL to infer its surrounding
/// expression. All non-null values remain bound parameters.
pub(super) fn check(request: &Query) -> Result<sql::CheckedQuery, AppError> {
    let names = request.parameters.keys().cloned().collect::<Vec<_>>();
    let mut checked = sql::check(&request.sql, &names)?;
    let mut statements = Parser::parse_sql(&PostgreSqlDialect {}, &checked.sql)
        .map_err(|_| AppError::internal("validated analytical SQL could not be parsed"))?;
    let mut rewrite = NullParameters {
        mapping: Vec::new(),
    };
    let mut bound = Vec::new();
    for name in &checked.parameters {
        if matches!(request.parameters.get(name), Some(Scalar::Null)) {
            rewrite.mapping.push(None);
        } else {
            rewrite.mapping.push(Some(bound.len() + 3));
            bound.push(name.clone());
        }
    }
    let ControlFlow::Continue(()) = statements.visit(&mut rewrite);
    checked.sql = statements[0].to_string();
    checked.parameters = bound;
    Ok(checked)
}

struct NullParameters {
    mapping: Vec<Option<usize>>,
}

impl VisitorMut for NullParameters {
    type Break = std::convert::Infallible;

    fn pre_visit_expr(&mut self, expression: &mut Expr) -> ControlFlow<Self::Break> {
        if let Expr::Value(value) = expression
            && let Value::Placeholder(name) = &value.value
            && let Some(index) = name
                .strip_prefix('$')
                .and_then(|name| name.parse::<usize>().ok())
            && let Some(mapped) = index
                .checked_sub(3)
                .and_then(|index| self.mapping.get(index))
        {
            value.value =
                mapped.map_or(Value::Null, |index| Value::Placeholder(format!("${index}")));
        }
        ControlFlow::Continue(())
    }
}

pub(super) fn arguments(
    group: &str,
    context: &serde_json::Value,
    checked: &sql::CheckedQuery,
    request: &Query,
) -> Result<(PgArguments, Vec<PgTypeInfo>), AppError> {
    let mut arguments = PgArguments::default();
    let mut types = vec![
        <String as Type<Postgres>>::type_info(),
        <Json<serde_json::Value> as Type<Postgres>>::type_info(),
    ];
    arguments.add(group).map_err(encoding)?;
    arguments.add(Json(context)).map_err(encoding)?;
    for name in &checked.parameters {
        let value = request
            .parameters
            .get(name)
            .ok_or_else(|| AppError::internal("validated SQL parameter is missing"))?;
        let kind = match value {
            Scalar::Null => return Err(AppError::internal("NULL parameter was not rewritten")),
            Scalar::Boolean(value) => {
                arguments.add(*value).map_err(encoding)?;
                <bool as Type<Postgres>>::type_info()
            }
            Scalar::Integer(value) => {
                arguments.add(*value).map_err(encoding)?;
                <i64 as Type<Postgres>>::type_info()
            }
            Scalar::Number(value) => {
                arguments.add(*value).map_err(encoding)?;
                <f64 as Type<Postgres>>::type_info()
            }
            Scalar::Text(value) => {
                arguments.add(value).map_err(encoding)?;
                <String as Type<Postgres>>::type_info()
            }
        };
        types.push(kind);
    }
    Ok((arguments, types))
}

fn encoding(_: sqlx::error::BoxDynError) -> AppError {
    AppError::usage("SQL parameter could not be encoded")
}
