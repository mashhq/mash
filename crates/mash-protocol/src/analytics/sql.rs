//! Validate SQL syntax before introducing authenticated logical relations.
//!
//! The executor must also set `search_path` to `pg_catalog`, use a read-only
//! transaction, bind its own group/machine filters, and impose execution limits.
use crate::AppError;
use sqlparser::{
    ast::{
        Ident, ObjectName, Query, Select, SetExpr, Statement, TableFactor, VisitMut, VisitorMut,
    },
    dialect::PostgreSqlDialect,
    parser::{Parser, ParserError},
    tokenizer::Tokenizer,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::ControlFlow,
};

mod expressions;
/// The nearest of `candidates` to `name` by edit distance, when it is near
/// enough to be a likely misspelling.
pub fn closest<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let name = name.to_ascii_lowercase();
    let allowed = (name.chars().count() / 3).max(1);
    candidates
        .map(|candidate| (distance(&name, candidate), candidate))
        .filter(|(distance, _)| *distance <= allowed && *distance > 0)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// Edit distance counting a swap of neighbouring characters as one edit.
fn distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut rows = vec![(0..=right.len()).collect::<Vec<usize>>()];
    for row in 1..=left.len() {
        let mut current = vec![row];
        for column in 1..=right.len() {
            let mut best = (rows[row - 1][column - 1]
                + usize::from(left[row - 1] != right[column - 1]))
            .min(rows[row - 1][column] + 1)
            .min(current[column - 1] + 1);
            if row > 1
                && column > 1
                && left[row - 1] == right[column - 2]
                && left[row - 2] == right[column - 1]
            {
                best = best.min(rows[row - 2][column - 2] + 1);
            }
            current.push(best);
        }
        rows.push(current);
    }
    rows[left.len()][right.len()]
}

#[cfg(test)]
mod tests;

pub const TABLES: [&str; 34] = [
    "references",
    "sessions",
    "activity_spans",
    "coverage",
    "annotations",
    "annotation_facts",
    "annotation_runs",
    "chapter_notes",
    "chat_summaries",
    "topics",
    "chat_topics",
    "topic_phrases",
    "subjects",
    "subject_mentions",
    "chat_subjects",
    "sources",
    "chats",
    "messages",
    "turns",
    "tool_calls",
    "memories",
    "evidence",
    "usage",
    "usage_client",
    "usage_client_results",
    "usage_results",
    "memory_records",
    "memory_events",
    "memory_links",
    "memory_reviews",
    "memory_reads",
    "memory_misses",
    "graph_edges",
    "graph_nodes",
];

/// A checked query whose relation names refer exclusively to generated CTEs.
/// This value must be wrapped with service-owned scoped CTE definitions.
pub struct CheckedQuery {
    pub sql: String,
    pub parameters: Vec<String>,
    pub uses_tool_calls: bool,
    /// The query's own CTE names, by the generated names that replaced them.
    pub ctes: BTreeMap<String, String>,
    /// The logical tables the query reads.
    pub tables: BTreeSet<String>,
}

pub fn check(sql: &str, parameter_names: &[String]) -> Result<CheckedQuery, AppError> {
    if sql.len() > 100_000 {
        return Err(invalid("analytical SQL exceeds 100,000 bytes"));
    }
    let tokens = Tokenizer::new(&PostgreSqlDialect {}, sql)
        .tokenize_with_location()
        .map_err(|error| AppError::usage(syntax(&error.to_string())))?;
    if tokens.len() > 2048 {
        return Err(invalid(
            "analytical SQL exceeds the statement complexity limit",
        ));
    }
    let mut statements = Parser::new(&PostgreSqlDialect {})
        .with_recursion_limit(32)
        .with_tokens_with_locations(tokens)
        .parse_statements()
        .map_err(|error| match error {
            ParserError::RecursionLimitExceeded => {
                invalid("the query is nested too deeply for analytics; flatten its subqueries")
            }
            ParserError::TokenizerError(message) | ParserError::ParserError(message) => {
                AppError::usage(syntax(&message))
            }
        })?;
    if statements.len() != 1 || !matches!(statements[0], Statement::Query(_)) {
        return Err(invalid("provide one read-only SELECT query"));
    }
    let mut guard = Guard {
        ctes: BTreeMap::new(),
        tables: BTreeSet::new(),
        parameters: parameter_names,
        used_parameters: Vec::new(),
        uses_tool_calls: false,
    };
    if let ControlFlow::Break(error) = statements.visit(&mut guard) {
        return Err(error);
    }
    if guard.used_parameters.len() != parameter_names.len() {
        return Err(invalid("every supplied SQL parameter must be used"));
    }
    Ok(CheckedQuery {
        sql: statements[0].to_string(),
        parameters: guard.used_parameters,
        uses_tool_calls: guard.uses_tool_calls,
        ctes: guard
            .ctes
            .into_iter()
            .map(|(name, mapped)| (mapped, name))
            .collect(),
        tables: guard.tables,
    })
}

/// The parser's account of a syntax error, which names what it expected and
/// the line and column in the query as written.
fn syntax(message: &str) -> String {
    let mut message = message.trim().to_owned();
    if message.len() > 300 {
        let mut end = 300;
        while !message.is_char_boundary(end) {
            end -= 1;
        }
        message.truncate(end);
        message.push('…');
    }
    format!("invalid analytical SQL syntax: {message}")
}

/// What a query naming no known table is told: the views it can read.
fn unknown_table(name: &str) -> AppError {
    let shown: String = name.chars().take(64).collect();
    let closest = closest(name, TABLES.iter().copied())
        .map_or_default(|table| format!(" Did you mean {table}?"));
    AppError::usage(format!(
        "unknown table {shown}.{closest} Analytics reads these views, and the query's own WITH names: {}",
        TABLES.join(", ")
    ))
}

fn invalid(message: &str) -> AppError {
    AppError::usage(message)
}

fn identifier(name: &ObjectName) -> Result<String, AppError> {
    let [part] = name.0.as_slice() else {
        return Err(invalid(
            "qualified database objects are unavailable in analytics",
        ));
    };
    let Some(ident) = part.as_ident() else {
        return Err(invalid(
            "dynamic database objects are unavailable in analytics",
        ));
    };
    Ok(normalized(ident))
}

fn normalized(ident: &Ident) -> String {
    if ident.quote_style.is_some() {
        ident.value.clone()
    } else {
        ident.value.to_ascii_lowercase()
    }
}

struct Guard<'a> {
    ctes: BTreeMap<String, String>,
    tables: BTreeSet<String>,
    parameters: &'a [String],
    used_parameters: Vec<String>,
    uses_tool_calls: bool,
}

impl VisitorMut for Guard<'_> {
    type Break = AppError;

    fn pre_visit_statement(&mut self, statement: &mut Statement) -> ControlFlow<AppError> {
        if matches!(statement, Statement::Query(_)) {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(invalid("analytics permits SELECT statements only"))
        }
    }

    fn pre_visit_query(&mut self, query: &mut Query) -> ControlFlow<AppError> {
        if !query.locks.is_empty()
            || query.for_clause.is_some()
            || query.settings.is_some()
            || query.format_clause.is_some()
            || !query.pipe_operators.is_empty()
            || !select_body(&query.body)
        {
            return ControlFlow::Break(invalid("unsupported analytical query clause"));
        }
        if let Some(with) = &mut query.with {
            if with.recursive {
                return ControlFlow::Break(invalid("recursive analytical queries are unavailable"));
            }
            for cte in &mut with.cte_tables {
                let name = normalized(&cte.alias.name);
                if TABLES.contains(&name.as_str()) {
                    return ControlFlow::Break(invalid(
                        "CTEs cannot shadow logical history tables",
                    ));
                }
                let next = format!("mash_query_cte_{}", self.ctes.len());
                let mapped = self.ctes.entry(name).or_insert(next);
                cte.alias.name = Ident::new(mapped.as_str());
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, select: &mut Select) -> ControlFlow<AppError> {
        if select.into.is_some() || !select.lateral_views.is_empty() {
            return ControlFlow::Break(invalid(
                "analytical SELECT cannot create tables or lateral views",
            ));
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, table: &mut TableFactor) -> ControlFlow<AppError> {
        match table {
            TableFactor::Table {
                name,
                alias,
                args,
                with_hints,
                version,
                with_ordinality,
                partitions,
                json_path,
                sample,
                index_directives,
                inheritance,
            } if args.is_none()
                && with_hints.is_empty()
                && version.is_none()
                && !*with_ordinality
                && partitions.is_empty()
                && json_path.is_none()
                && sample.is_none()
                && index_directives.is_empty()
                && inheritance.is_none() =>
            {
                let original = match identifier(name) {
                    Ok(value) => value,
                    Err(error) => return ControlFlow::Break(error),
                };
                let mapped = if TABLES.contains(&original.as_str()) {
                    self.uses_tool_calls |= original == "tool_calls";
                    self.tables.insert(original.clone());
                    format!("mash_query_data_{original}")
                } else if let Some(mapped) = self.ctes.get(&original) {
                    mapped.clone()
                } else {
                    return ControlFlow::Break(unknown_table(&original));
                };
                if alias.is_none() {
                    *alias = Some(sqlparser::ast::TableAlias {
                        name: Ident::with_quote('"', original),
                        columns: Vec::new(),
                        at: None,
                        explicit: true,
                    });
                }
                *name = ObjectName::from(vec![Ident::new(mapped)]);
            }
            TableFactor::Derived { sample: None, .. } | TableFactor::NestedJoin { .. } => {}
            _ => {
                return ControlFlow::Break(invalid(
                    "table functions and external relations are unavailable",
                ));
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expression: &mut sqlparser::ast::Expr) -> ControlFlow<AppError> {
        match expressions::check(expression, self.parameters, &mut self.used_parameters) {
            Ok(()) => ControlFlow::Continue(()),
            Err(error) => ControlFlow::Break(error),
        }
    }
}

fn select_body(body: &SetExpr) -> bool {
    match body {
        SetExpr::Select(_) | SetExpr::Query(_) | SetExpr::Values(_) => true,
        SetExpr::SetOperation { left, right, .. } => select_body(left) && select_body(right),
        _ => false,
    }
}
