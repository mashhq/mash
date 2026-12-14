//! Built-in report charts use the same prepared scope and revision gate as saved charts.
use super::{Plan, Query, Scalar, analysis, documents};
use crate::AppError;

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
