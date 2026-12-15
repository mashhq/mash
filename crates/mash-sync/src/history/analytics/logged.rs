//! What the service's usage log keeps of an analytics request: which
//! measures or relations it read and over what window, never its text. The
//! log's latency and outcome then show which questions are slow, and so
//! which derived table to add next.
use super::{Query, QueryScope, SourceQuery, builder};
use serde_json::{Map, Value, json};

/// The selected period: its bounds and length in days, or the whole history.
fn window(scope: Option<&QueryScope>) -> Value {
    let (start, end) = scope.map_or((None, None), |scope| (scope.start, scope.end));
    if start.is_none() && end.is_none() {
        return json!("all");
    }
    let mut window = Map::new();
    if let Some(start) = start {
        window.insert("start".into(), start.into());
    }
    if let Some(end) = end {
        window.insert("end".into(), end.into());
    }
    if let (Some(start), Some(end)) = (start, end) {
        window.insert("days".into(), ((end - start) / 86_400_000).into());
    }
    Value::Object(window)
}

/// Whether the request narrowed history beyond a period.
fn narrowed(scope: Option<&QueryScope>) -> bool {
    scope.is_some_and(|scope| {
        scope.chats.is_some()
            || scope.turns.is_some()
            || scope.projects.is_some()
            || scope.agents.is_some()
            || scope.exporters.is_some()
            || scope.sources.is_some()
            || scope.exclude_subagents
    })
}

/// A builder request: its grain, named measures, aggregates, groupings and
/// window.
pub fn builder_parameters(request: &builder::Request) -> Value {
    let grain = request.grain.or_else(|| {
        let name = &request.measures.first()?.name;
        builder::catalog()
            .measures
            .into_iter()
            .find(|measure| &measure.name == name)
            .map(|measure| measure.grain)
    });
    let group_by: Vec<String> = request
        .group_by
        .iter()
        .map(|dimension| match dimension {
            builder::Dimension::Field(field) => field.clone(),
            builder::Dimension::Computed(builder::ComputedDimension::Time {
                field,
                bucket,
                ..
            }) => format!(
                "{field} by {}",
                serde_json::to_value(bucket)
                    .ok()
                    .and_then(|bucket| bucket.as_str().map(str::to_owned))
                    .unwrap_or_default()
            ),
            builder::Dimension::Computed(builder::ComputedDimension::Duration {
                field, ..
            }) => format!("{field} in ranges"),
        })
        .collect();
    let mut parameters = json!({
        "kind": "measures",
        "grain": grain.map(builder::Grain::name),
        "measures": request.measures.iter().map(|measure| measure.name.clone()).collect::<Vec<_>>(),
        "aggregates": request
            .aggregates
            .iter()
            .map(|aggregate| {
                let op = serde_json::to_value(aggregate.op)
                    .ok()
                    .and_then(|op| op.as_str().map(str::to_owned))
                    .unwrap_or_default();
                match &aggregate.field {
                    Some(field) => format!("{op} {field}"),
                    None => op,
                }
            })
            .collect::<Vec<_>>(),
        "group_by": group_by,
        "window": window(request.selection.as_ref()),
        "narrowed": narrowed(request.selection.as_ref()),
        "evidence": request.evidence.is_some(),
    });
    if let Some(session) = &request.session {
        parameters["idle_minutes"] = session.idle_minutes.into();
    }
    parameters
}

/// A SQL request: the relations it reads and its window. An unreadable
/// statement is logged as such; its text never is.
pub fn query_parameters(request: &Query) -> Value {
    let names: Vec<String> = request.parameters.keys().cloned().collect();
    let tables = super::sql::check(&request.sql, &names)
        .map(|checked| checked.tables.into_iter().collect::<Vec<_>>())
        .ok();
    json!({
        "kind": "sql",
        "tables": tables,
        "window": window(request.selection.as_ref()),
        "narrowed": narrowed(request.selection.as_ref()),
    })
}

/// A source request, which reports and reflections read their facts from:
/// its window and the text it carries.
pub fn source_parameters(request: &SourceQuery) -> Value {
    let scope = request.selection.as_ref().map(super::Selection::scope);
    json!({
        "kind": "source",
        "text": request.selection.as_ref().and_then(|selection| selection.text).map(|text| match text {
            super::Text::User => "user",
            super::Text::Dialogue => "dialogue",
        }),
        "window": window(scope.as_ref()),
        "narrowed": narrowed(scope.as_ref()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytics_usage_keeps_names_and_windows_never_text() {
        let request: builder::Request = serde_json::from_value(json!({
            "version": 1,
            "measures": [{"name": "sessions"}, {"name": "session_duration_mean_minutes"}],
            "group_by": ["agent", {"kind": "time", "field": "started_at", "bucket": "day", "timezone": "UTC", "alias": "day"}],
            "selection": {"start": 0, "end": 7 * 86_400_000, "agents": ["codex"]}
        }))
        .unwrap();
        let logged = builder_parameters(&request);
        assert_eq!(logged["grain"], "sessions");
        assert_eq!(
            logged["measures"],
            json!(["sessions", "session_duration_mean_minutes"])
        );
        assert_eq!(logged["group_by"], json!(["agent", "started_at by day"]));
        assert_eq!(logged["window"]["days"], 7);
        assert_eq!(logged["narrowed"], true);
        let query: Query = serde_json::from_value(json!({
            "sql": "SELECT count(*) FROM messages m JOIN chats c ON c.id = m.chat_id WHERE c.title = 'secret plan'"
        }))
        .unwrap();
        let logged = query_parameters(&query);
        assert_eq!(logged["tables"], json!(["chats", "messages"]));
        assert_eq!(logged["window"], "all");
        assert!(!logged.to_string().contains("secret"));
        let broken: Query = serde_json::from_value(json!({"sql": "SELEC secret"})).unwrap();
        assert!(query_parameters(&broken)["tables"].is_null());
    }
}
