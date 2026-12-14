//! Built-in report charts use the same prepared scope and revision gate as saved charts.
use super::{Plan, Query, Scalar, analysis, documents};
use crate::AppError;

pub(super) fn hour(
    prepared: &documents::PreparedDocument,
    cell: super::ActivityHour,
) -> Result<Plan, AppError> {
    if !(1..=7).contains(&cell.weekday) || cell.hour > 23 {
        return Err(AppError::usage(
            "Choose a weekday from 1 to 7 and an hour from 0 to 23.",
        ));
    }
    let Plan::Sql(mut query) = plan(prepared, documents::ReportSectionKind::Activity)? else {
        return Err(AppError::internal("Activity must use an analytical query."));
    };
    query.sql = "SELECT c.id AS chat_id, c.node AS node_id, c.title, c.agent, count(*) AS hour_prompts\nFROM messages m\nJOIN chats c ON c.source_id = m.source_id AND c.id = m.chat_id\nWHERE m.role = 'user' AND m.has_dialogue AND m.origin = 'person'\n  AND m.created_at IS NOT NULL\n  AND extract(isodow FROM timezone($tz, m.created_at)) = $weekday\n  AND extract(hour FROM timezone($tz, m.created_at)) = $hour\nGROUP BY 1, 2, 3, 4\nORDER BY hour_prompts DESC, max(m.created_at) DESC\nLIMIT 50".into();
    query
        .parameters
        .insert("weekday".into(), Scalar::Integer(i64::from(cell.weekday)));
    query
        .parameters
        .insert("hour".into(), Scalar::Integer(i64::from(cell.hour)));
    Ok(Plan::Sql(query))
}

pub(super) fn plan(
    prepared: &documents::PreparedDocument,
    kind: documents::ReportSectionKind,
) -> Result<Plan, AppError> {
    let definition = &prepared.report.definition;
    let nodes = definition.scope.nodes.clone();
    match kind {
        documents::ReportSectionKind::Activity => Ok(Plan::Sql(Query {
            nodes,
            selection: Some(definition.scope.query_scope(&prepared.period)?),
            sql: "SELECT extract(isodow FROM timezone($tz, m.created_at))::int AS weekday,\n       extract(hour FROM timezone($tz, m.created_at))::int AS hour,\n       count(*) AS prompts\nFROM messages m\nWHERE m.role = 'user' AND m.has_dialogue AND m.origin = 'person'\n  AND m.created_at IS NOT NULL\nGROUP BY 1, 2\nORDER BY 1, 2".into(),
            parameters: [("tz".into(), Scalar::Text(prepared.period.time_zone.clone()))].into(),
            limits: super::super::Limits::default(),
            chart: None,
        })),
        documents::ReportSectionKind::ChatMap => Ok(Plan::Analysis(analysis::Query {
            nodes,
            request: analysis::Options {
                action: analysis::Action::Clusters,
                unit: analysis::Unit::Chat,
                text: analysis::Text::User,
                selection: definition.scope.selection(&prepared.period),
                sample_size: None,
                seed: 0,
                limits: analysis::Limits {
                    max_response_bytes: 16_000_000,
                    ..analysis::Limits::default()
                },
                topic_count: analysis::GroupCount::Fixed(8),
                group_count: analysis::GroupCount::default(),
                embeddings: analysis::Embeddings::default(),
                controls: analysis::Controls {
                    projection: analysis::ProjectionMethod::Umap,
                    ..analysis::Controls::default()
                },
                timeline: None,
                time_zone: Some(prepared.period.time_zone.clone()),
            },
        })),
        _ => Err(AppError::usage("This report section is not a chart.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::insights::document_sections_tests::prepared;

    #[test]
    fn hourly_chats_keep_report_scope_and_reject_invalid_cells() {
        let prepared = prepared();
        let Plan::Sql(query) = hour(
            &prepared,
            super::super::ActivityHour {
                weekday: 7,
                hour: 23,
            },
        )
        .unwrap() else {
            panic!("expected query")
        };
        assert_eq!(query.nodes, prepared.report.definition.scope.nodes);
        assert_eq!(
            query.selection,
            Some(
                prepared
                    .report
                    .definition
                    .scope
                    .query_scope(&prepared.period)
                    .unwrap()
            )
        );
        assert_eq!(
            query.parameters["tz"],
            Scalar::Text(prepared.period.time_zone.clone())
        );
        assert_eq!(query.parameters["weekday"], Scalar::Integer(7));
        assert_eq!(query.parameters["hour"], Scalar::Integer(23));
        assert!(
            query
                .sql
                .contains("c.source_id = m.source_id AND c.id = m.chat_id")
        );
        assert!(query.sql.contains("m.origin = 'person'"));
        assert!(query.sql.ends_with("LIMIT 50"));
        for (weekday, clock_hour) in [(0, 0), (8, 0), (1, 24)] {
            assert!(
                hour(
                    &prepared,
                    super::super::ActivityHour {
                        weekday,
                        hour: clock_hour
                    }
                )
                .is_err()
            );
        }
    }

    #[test]
    fn both_builtin_charts_use_the_prepared_report_scope_and_calendar_period() {
        let prepared = prepared();
        let scope = &prepared.report.definition.scope;
        let Plan::Sql(activity) = plan(&prepared, documents::ReportSectionKind::Activity).unwrap()
        else {
            panic!("expected activity query");
        };
        assert_eq!(activity.nodes, scope.nodes);
        assert_eq!(
            activity.selection,
            Some(scope.query_scope(&prepared.period).unwrap())
        );
        assert_eq!(
            activity.parameters["tz"],
            Scalar::Text(prepared.period.time_zone.clone())
        );
        assert!(activity.sql.contains("m.origin = 'person'"));
        let Plan::Analysis(map) = plan(&prepared, documents::ReportSectionKind::ChatMap).unwrap()
        else {
            panic!("expected chat map");
        };
        assert_eq!(map.nodes, scope.nodes);
        assert_eq!(map.request.selection.projects, scope.projects);
        assert_eq!(map.request.selection.agents, scope.agents);
        assert_eq!(map.request.selection.exporters, scope.exporters);
        assert_eq!(map.request.selection.sources, scope.sources);
        assert_eq!(
            map.request.selection.exclude_subagents,
            scope.exclude_subagents
        );
        assert_eq!(
            map.request.selection.start.as_deref(),
            Some(prepared.period.start.as_str())
        );
        assert_eq!(
            map.request.selection.end.as_deref(),
            Some(prepared.period.end.as_str())
        );
        assert_eq!(
            map.request.time_zone.as_deref(),
            Some(prepared.period.time_zone.as_str())
        );
        assert!(plan(&prepared, documents::ReportSectionKind::Summary).is_err());
    }
}
