//! Which derived or annotated fields a query read, and how many of its selected chats
//! have each from the current rule, read in the query's own snapshot.
use super::{FieldCoverage, SCOPE, sql::CheckedQuery};
use crate::{AppError, history::database};
use sqlx::{AssertSqlSafe, PgConnection, types::Json};

/// The derived fields a checked query reads: the relations stored per chat,
/// and the program fields of tool calls when it names them.
pub(super) fn used(checked: &CheckedQuery) -> Vec<&'static str> {
    let mut fields = Vec::new();
    for (table, field) in [
        ("sessions", "sessions"),
        ("activity_spans", "activity_spans"),
        ("references", "references"),
    ] {
        if checked.tables.contains(table) {
            fields.push(field);
        }
    }
    if checked.tables.contains("annotations") || checked.tables.contains("annotation_facts") {
        fields.push("annotations");
    }
    if checked.tables.contains("chapter_notes") || checked.tables.contains("chat_summaries") {
        fields.push("chapter_notes");
    }
    if checked.tables.contains("annotation_facts")
        && checked.sql.to_ascii_lowercase().contains("topic")
    {
        fields.push("topics");
    }
    if ["topics", "chat_topics", "topic_phrases"]
        .iter()
        .any(|table| checked.tables.contains(*table))
    {
        fields.push("topic_hierarchy");
    }
    if ["subjects", "subject_mentions", "chat_subjects"]
        .iter()
        .any(|table| checked.tables.contains(*table))
    {
        fields.push("subjects");
    }
    if checked.tables.contains("graph_edges") {
        // Its links come from references, chapter notes, topics and subjects.
        for field in ["references", "chapter_notes", "topic_hierarchy", "subjects"] {
            if !fields.contains(&field) {
                fields.push(field);
            }
        }
    }
    let lower = checked.sql.to_ascii_lowercase();
    if checked.tables.contains("tool_calls")
        && (lower.contains("program") || lower.contains("exit_status"))
    {
        fields.push("programs");
    }
    fields
}

pub(super) async fn read(
    connection: &mut PgConnection,
    group: &str,
    context: &serde_json::Value,
    fields: &[&'static str],
) -> Result<Vec<FieldCoverage>, AppError> {
    if fields.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "{SCOPE} SELECT jsonb_build_object('field',field,'chats',count(*),
            'current',count(*) FILTER (WHERE state='current'),'stale',count(*) FILTER (WHERE state='stale'),
            'missing',count(*) FILTER (WHERE state='missing'),'excluded',count(*) FILTER (WHERE state='excluded'),
            'failed',count(*) FILTER (WHERE state='failed'))
         FROM mash_query_data_coverage WHERE field=ANY($3) GROUP BY field ORDER BY field"
    );
    let rows: Vec<Json<FieldCoverage>> = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(group)
        .bind(Json(context))
        .bind(fields)
        .fetch_all(&mut *connection)
        .await
        .map_err(database)?;
    Ok(rows.into_iter().map(|Json(row)| row).collect())
}
