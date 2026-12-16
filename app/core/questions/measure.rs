//! Rung 1's numbers: a plan's measure step, compiled into a typed builder
//! request (the `SeaQuery` path) within the question's scope, checked here by
//! compiling it before it is sent. Every number an answer gives comes from
//! one of these, or from a lookup's count.
use super::plan::{AggregateOp, Measure};
use crate::analytics::builder::{
    self, ComputedDimension, Dimension, FieldKind, Filter, Grain, Order, Request,
};
use crate::analytics::{Limits, QueryScope, Scalar};

/// The builder request a measure step runs, or why it cannot.
pub(super) fn request(
    measure: &Measure,
    nodes: Option<Vec<String>>,
    scope: &QueryScope,
    time_zone: &str,
) -> Result<(Request, Vec<(String, String)>), String> {
    let catalog = builder::catalog();
    let grain = match measure.grain {
        Some(grain) => grain,
        None => measure
            .measures
            .first()
            .and_then(|name| catalog.measures.iter().find(|m| &m.name == name))
            .map(|definition| definition.grain)
            .ok_or_else(|| "a measure names its grain or a catalogue measure".to_owned())?,
    };
    let mut group_by: Vec<Dimension> = measure
        .group_by
        .iter()
        .map(|field| Dimension::Field(field.clone()))
        .collect();
    if let Some(bucket) = measure.per {
        group_by.insert(
            0,
            Dimension::Computed(ComputedDimension::Time {
                field: time_field(grain).into(),
                bucket,
                timezone: time_zone.into(),
                alias: "period".into(),
            }),
        );
    }
    let mut filters = filters(measure, grain, &catalog)?;
    let aggregates = aggregates(measure);
    let first = measure
        .measures
        .first()
        .cloned()
        .or_else(|| measure.aggregates.first().map(|a| a.alias.clone()));
    let request = Request {
        nodes,
        selection: Some(scope.clone()),
        limits: Limits {
            max_rows: measure.limit,
            max_bytes: 1_000_000,
            timeout_ms: 30_000,
        },
        grain: Some(grain),
        measures: measure
            .measures
            .iter()
            .map(|name| builder::Measure {
                name: name.clone(),
                alias: None,
                filter: None,
            })
            .collect(),
        aggregates,
        group_by,
        filter: match filters.len() {
            0 => None,
            1 => filters.pop(),
            _ => Some(Filter::And { filters }),
        },
        order_by: if measure.per.is_some() {
            vec![Order {
                field: "period".into(),
                direction: builder::Direction::Asc,
            }]
        } else {
            first
                .map(|field| Order {
                    field,
                    direction: builder::Direction::Desc,
                })
                .into_iter()
                .collect()
        },
        limit: Some(measure.limit),
        ..Request::default()
    };
    let inspection = builder::compile(&request).map_err(|error| error.error.message)?;
    let units = inspection
        .measures
        .into_iter()
        .map(|resolved| (resolved.alias, resolved.unit))
        .collect();
    Ok((request, units))
}

/// Each filter as the builder's `in`, its values typed as its field.
fn filters(
    measure: &Measure,
    grain: Grain,
    catalog: &builder::Catalog,
) -> Result<Vec<Filter>, String> {
    let kind = |field: &str| {
        catalog
            .fields
            .iter()
            .find(|definition| definition.name == field && definition.grains.contains(&grain))
            .map(|definition| definition.kind)
    };
    let mut filters = Vec::new();
    for filter in &measure.filters {
        let Some(field_kind) = kind(&filter.field) else {
            return Err(format!(
                "{} is not a field of {}",
                filter.field,
                grain.name()
            ));
        };
        let values = filter
            .values
            .iter()
            .map(|value| scalar(field_kind, value))
            .collect::<Result<Vec<_>, _>>()?;
        filters.push(Filter::In {
            field: filter.field.clone(),
            values,
        });
    }
    Ok(filters)
}

fn aggregates(measure: &Measure) -> Vec<builder::Aggregate> {
    measure
        .aggregates
        .iter()
        .map(|aggregate| builder::Aggregate {
            op: match aggregate.op {
                AggregateOp::Count => builder::AggregateOp::Count,
                AggregateOp::CountDistinct => builder::AggregateOp::CountDistinct,
                AggregateOp::Sum => builder::AggregateOp::Sum,
                AggregateOp::Mean => builder::AggregateOp::Mean,
                AggregateOp::Max => builder::AggregateOp::Max,
                AggregateOp::Min => builder::AggregateOp::Min,
            },
            field: aggregate.field.clone(),
            alias: aggregate.alias.clone(),
            percentile: None,
            filter: None,
        })
        .collect()
}

/// The time a grain's rows are grouped by.
const fn time_field(grain: Grain) -> &'static str {
    match grain {
        Grain::Messages | Grain::Turns => "created_at",
        Grain::Annotations | Grain::AnnotationFacts => "written_at",
        Grain::Chats
        | Grain::ToolCalls
        | Grain::Sessions
        | Grain::ChatTopics
        | Grain::ChatSubjects => "started_at",
    }
}

fn scalar(kind: FieldKind, value: &str) -> Result<Scalar, String> {
    Ok(match kind {
        FieldKind::Integer => Scalar::Integer(
            value
                .parse()
                .map_err(|_| format!("{value:?} is not a whole number"))?,
        ),
        FieldKind::Number => Scalar::Number(
            value
                .parse()
                .map_err(|_| format!("{value:?} is not a number"))?,
        ),
        FieldKind::Boolean => Scalar::Boolean(
            value
                .parse()
                .map_err(|_| format!("{value:?} is not true or false"))?,
        ),
        FieldKind::Text | FieldKind::Timestamp => Scalar::Text(value.to_owned()),
    })
}
