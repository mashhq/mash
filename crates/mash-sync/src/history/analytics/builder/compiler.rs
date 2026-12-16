use super::{
    Direction, FieldKind, Grain, Request, arithmetic, dimensions, fields, filters, measures,
    validate,
};
use crate::AppError;
use sea_query::{
    Asterisk, Cond, Expr, Func, JoinType, NullOrdering, Order, Query, SelectStatement,
};
use std::collections::BTreeMap;

pub(super) struct Compiled {
    pub query: SelectStatement,
    pub measures: Vec<measures::Compiled>,
    pub dimensions: Vec<dimensions::Column>,
    pub aliases: BTreeMap<String, FieldKind>,
}

pub(super) fn table(grain: Grain) -> &'static str {
    match grain {
        Grain::Chats => "chats",
        Grain::Messages => "messages",
        Grain::Turns => "turns",
        Grain::ToolCalls => "tool_calls",
        Grain::Sessions => "activity_sessions",
        Grain::Annotations => "annotations",
        Grain::AnnotationFacts => "annotation_facts",
        Grain::ChatTopics => "chat_topics",
        Grain::ChatSubjects => "chat_subjects",
    }
}

pub(super) fn base(request: &Request, grain: Grain) -> Result<SelectStatement, AppError> {
    let mut query = Query::select()
        .from_as(table(grain), "r")
        .join_as(JoinType::InnerJoin, "chats", "c", fields::chat_join(grain))
        .to_owned();
    if let Some(filter) = &request.filter {
        query.cond_where(measures::row_filter(filter, grain)?);
    }
    Ok(query)
}

pub(super) fn compile(
    request: &Request,
    grain: Grain,
    limit: Option<u32>,
) -> Result<Compiled, AppError> {
    let mut query = base(request, grain)?;
    let mut measures = request
        .measures
        .iter()
        .map(|measure| measures::named(measure, grain))
        .collect::<Result<Vec<_>, _>>()?;
    for aggregate in &request.aggregates {
        measures.push(measures::generic(aggregate, grain)?);
    }
    let mut aliases = BTreeMap::new();
    let dimensions = dimensions::compile(&request.group_by, grain)?;
    if measures.is_empty() {
        if !request.group_by.is_empty()
            || request.having.is_some()
            || !request.calculations.is_empty()
        {
            return Err(AppError::usage(
                "grouping, having and calculations require an aggregate",
            ));
        }
        for field in &request.select {
            let mut column = dimensions::field(field, grain)?;
            if grain == Grain::Sessions && field == "elapsed_minutes" {
                column.expression = Func::cast_as(column.expression, "double precision").into();
            }
            insert_alias(&mut aliases, field, column.kind)?;
            query.expr_as(column.expression, field.clone());
        }
    } else {
        let mut population = Cond::any();
        for measure in &measures {
            population = population.add(measure.population.clone());
        }
        query.cond_where(population);
        for (index, column) in dimensions.iter().enumerate() {
            insert_alias(&mut aliases, &column.alias, column.kind)?;
            query.expr_as(column.expression.clone(), column.alias.clone());
            // Reuse the selected expression, including its exact bound values.
            query.add_group_by([Expr::cust((index + 1).to_string())]);
        }
        for measure in &measures {
            insert_alias(&mut aliases, &measure.metadata.alias, measure.kind)?;
            query.expr_as(measure.expression.clone(), measure.metadata.alias.clone());
        }
    }
    if let Some(having) = &request.having {
        query = Query::select()
            .column(Asterisk)
            .from_subquery(query, "aggregate_values")
            .cond_where(filters::compile(having, &|name| {
                alias_expression(name, &aliases)
            })?)
            .take();
    }
    for calculation in &request.calculations {
        let expression = arithmetic::compile(&calculation.expression, &aliases)?;
        insert_alias(&mut aliases, &calculation.alias, FieldKind::Number)?;
        query = Query::select()
            .column(Asterisk)
            .expr_as(expression, calculation.alias.clone())
            .from_subquery(query, "calculated_values")
            .take();
    }
    apply_order_limit(&mut query, request, limit, &aliases)?;
    Ok(Compiled {
        query,
        measures,
        dimensions,
        aliases,
    })
}

pub(super) fn project(compiled: &Compiled, request: &Request) -> Result<SelectStatement, AppError> {
    if request.select.is_empty() || compiled.measures.is_empty() {
        return Ok(compiled.query.clone());
    }
    let mut seen = std::collections::BTreeSet::new();
    for name in &request.select {
        alias_expression(name, &compiled.aliases)?;
        if !seen.insert(name) {
            return Err(AppError::usage("selected output aliases must be unique"));
        }
    }
    let mut query = Query::select()
        .columns(request.select.clone())
        .from_subquery(compiled.query.clone(), "selected_values")
        .to_owned();
    // Ordering at the outer boundary makes projection order deterministic too.
    for order in &request.order_by {
        query.order_by_with_nulls(
            ("selected_values", order.field.clone()),
            direction(order.direction),
            NullOrdering::Last,
        );
    }
    Ok(query)
}

pub(super) fn insert_alias(
    aliases: &mut BTreeMap<String, FieldKind>,
    alias: &str,
    kind: FieldKind,
) -> Result<(), AppError> {
    validate::alias(alias)?;
    if aliases.insert(alias.into(), kind).is_some() {
        return Err(AppError::usage(format!("duplicate output alias {alias:?}")));
    }
    Ok(())
}

fn alias_expression(
    name: &str,
    aliases: &BTreeMap<String, FieldKind>,
) -> Result<(Expr, FieldKind), AppError> {
    aliases
        .get(name)
        .copied()
        .map(|kind| (Expr::col(name.to_owned()), kind))
        .ok_or_else(|| {
            AppError::usage(format!(
                "unknown output alias {name:?}; choose from {}",
                aliases.keys().cloned().collect::<Vec<_>>().join(", ")
            ))
        })
}

fn apply_order_limit(
    query: &mut SelectStatement,
    request: &Request,
    limit: Option<u32>,
    aliases: &BTreeMap<String, FieldKind>,
) -> Result<(), AppError> {
    for order in &request.order_by {
        alias_expression(&order.field, aliases)?;
        query.order_by_with_nulls(
            order.field.clone(),
            direction(order.direction),
            NullOrdering::Last,
        );
    }
    if let Some(limit) = limit {
        query.limit(u64::from(limit));
    }
    Ok(())
}

fn direction(direction: Direction) -> Order {
    match direction {
        Direction::Asc => Order::Asc,
        Direction::Desc => Order::Desc,
    }
}
