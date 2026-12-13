//! A filter compiled to SQL over the history database's columns.
use super::Filter;

impl Filter {
    /// Native message predicates over the `m` and `c` aliases.
    pub fn sql(&self, local_node: Option<&str>) -> String {
        self.compile(&Columns::NATIVE, local_node)
    }

    /// Identifiers come only from these fixed column maps; literals are SQL quoted.
    /// COALESCE preserves the filter tree's Boolean semantics for absent metadata.
    fn compile(&self, columns: &Columns, local_node: Option<&str>) -> String {
        match self {
            Self::All(v) => join_sql(v, " AND ", "TRUE", columns, local_node),
            Self::Any(v) => join_sql(v, " OR ", "FALSE", columns, local_node),
            Self::Not(v) => format!("(NOT {})", v.compile(columns, local_node)),
            Self::After(v) => format!("COALESCE({} >= {}, FALSE)", columns.created_at, v * 1000),
            Self::InProject(_) => "FALSE".to_owned(),
            Self::Before(v) => format!("COALESCE({} < {}, FALSE)", columns.created_at, v * 1000),
            _ => {
                let column = match self {
                    Self::Node(_) => local_node.map_or_else(|| columns.node.to_owned(), quote),
                    Self::Provider(_) => columns.provider.to_owned(),
                    Self::Exporter(_) => format!(
                        "CASE WHEN {}='custom' THEN split_part({},':',2) END",
                        columns.provider, columns.chat
                    ),
                    Self::Role(_) => columns.role.to_owned(),
                    Self::Chat(_) => columns.chat.to_owned(),
                    Self::Project(_) => columns.project.to_owned(),
                    Self::Repository(_) => columns.repository.to_owned(),
                    _ => unreachable!(),
                };
                let values = self.values();
                if values.is_empty() {
                    return "FALSE".to_owned();
                }
                format!(
                    "COALESCE({column} IN ({}), FALSE)",
                    values
                        .iter()
                        .map(|v| quote(v))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            }
        }
    }
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// SQL expressions for each predicate field; `NULL` where a row has no such field.
struct Columns {
    node: &'static str,
    provider: &'static str,
    role: &'static str,
    chat: &'static str,
    project: &'static str,
    repository: &'static str,
    created_at: &'static str,
}

impl Columns {
    const NATIVE: Self = Self {
        node: "m.node_id",
        provider: "c.provider",
        role: "m.role",
        chat: "m.chat_id",
        project: "c.project",
        repository: "c.repository",
        created_at: "m.created_at",
    };
}

fn join_sql(
    children: &[Filter],
    join: &str,
    empty: &str,
    columns: &Columns,
    node: Option<&str>,
) -> String {
    if children.is_empty() {
        empty.to_owned()
    } else {
        format!(
            "({})",
            children
                .iter()
                .map(|f| f.compile(columns, node))
                .collect::<Vec<_>>()
                .join(join)
        )
    }
}
