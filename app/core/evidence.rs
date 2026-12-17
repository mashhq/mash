//! Direct, bounded lookups over stored evidence. No model or execution plan.
pub(crate) mod context;
pub mod dialogue;
pub(crate) mod lookups;
pub(crate) mod measure;
pub(crate) mod measured;
pub mod search;
pub(crate) mod statements;
pub(crate) mod statements_search;
pub(crate) mod tallies;
mod types;

use crate::{AppError, analytics::QueryScope, config::ResolvedConfig};
use context::Context;
pub use lookups::Found as Evidence;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub use types::{Aggregate, AggregateOp, Facet, FieldFilter, Figure, Item, Measure, NoteKind};

pub const MAX_WORDS: usize = 12;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Lookup {
    Facts {
        facet: Facet,
        value: Option<String>,
        words: Vec<String>,
    },
    Tally {
        facet: Facet,
        value: Option<String>,
        words: Vec<String>,
    },
    Notes {
        note: Option<NoteKind>,
        words: Vec<String>,
    },
    Summaries {
        words: Vec<String>,
    },
    Topics {
        words: Vec<String>,
    },
    References {
        reference: Option<String>,
        words: Vec<String>,
    },
    Measure(Measure),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub nodes: Option<Vec<String>>,
    #[serde(default)]
    pub scope: QueryScope,
    #[serde(default)]
    pub time_zone: Option<String>,
    pub lookup: Lookup,
}

impl Request {
    pub fn validate(&self) -> Result<(), AppError> {
        self.scope.validate()?;
        self.lookup.validate()?;
        let zone = self.time_zone.as_deref().unwrap_or("UTC");
        if jiff::tz::db().get(zone).is_err() {
            return Err(AppError::usage("Choose an IANA time zone."));
        }
        if let Lookup::Measure(measure) = &self.lookup {
            measure::request(measure, self.nodes.clone(), &self.scope, zone)
                .map_err(AppError::usage)?;
        }
        Ok(())
    }
}

impl Lookup {
    pub fn validate(&self) -> Result<(), AppError> {
        let words = match self {
            Self::Facts { words, .. }
            | Self::Tally { words, .. }
            | Self::Notes { words, .. }
            | Self::Summaries { words }
            | Self::Topics { words }
            | Self::References { words, .. } => words,
            Self::Measure(measure) => {
                if measure.limit == 0
                    || measure.limit > 50
                    || [
                        measure.measures.len(),
                        measure.aggregates.len(),
                        measure.group_by.len(),
                        measure.filters.len(),
                    ]
                    .into_iter()
                    .any(|length| length > 4)
                    || measure
                        .filters
                        .iter()
                        .any(|filter| filter.values.len() > MAX_WORDS)
                {
                    return Err(AppError::usage(
                        "A measure has at most four measures, aggregates, groups and filters, and returns 1–50 rows.",
                    ));
                }
                return Ok(());
            }
        };
        if words.len() > MAX_WORDS
            || words
                .iter()
                .any(|word| word.trim().is_empty() || word.chars().count() > 40)
        {
            return Err(AppError::usage(
                "Use at most twelve nonblank words, each at most forty characters.",
            ));
        }
        let value = match self {
            Self::Facts { value, .. } | Self::Tally { value, .. } => value,
            Self::References { reference, .. } => reference,
            _ => return Ok(()),
        };
        if value
            .as_ref()
            .is_some_and(|value| value.trim().is_empty() || value.chars().count() > 100)
        {
            return Err(AppError::usage("A lookup value has 1–100 characters."));
        }
        Ok(())
    }
}

/// Run one lookup immediately. The caller chooses its next tool from the result.
pub async fn lookup(
    configuration: &ResolvedConfig,
    request: Request,
) -> Result<Evidence, AppError> {
    request.validate()?;
    let zone = request.time_zone.unwrap_or_else(|| "UTC".into());
    let mut context = Context::new(configuration, request.nodes, request.scope, zone);
    match request.lookup {
        Lookup::Facts {
            facet,
            value,
            words,
        } => lookups::facts(&mut context, facet, value.as_deref(), &words, None).await,
        Lookup::Tally {
            facet,
            value,
            words,
        } => tallies::facts(&mut context, facet, value.as_deref(), &words).await,
        Lookup::Notes { note, words } => lookups::notes(&mut context, note, &words, None).await,
        Lookup::Summaries { words } => lookups::summaries(&mut context, &words, None).await,
        Lookup::Topics { words } => lookups::topics(&mut context, &words).await,
        Lookup::References { reference, words } => {
            tallies::references(&mut context, reference.as_deref(), &words).await
        }
        Lookup::Measure(measure) => measured::run(&mut context, &measure).await,
    }
}

pub async fn coverage(
    configuration: &ResolvedConfig,
    scope: QueryScope,
) -> Result<BTreeMap<String, BTreeMap<String, f64>>, AppError> {
    scope.validate()?;
    let context = Context::new(configuration, None, scope, "UTC".into());
    let result = context
        .query(
            statements::COVERAGE.into(),
            BTreeMap::new(),
            Some(context.scope.clone()),
            50,
        )
        .await?;
    let mut found: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    for row in &result.rows {
        if let (Some(field), Some(state), Some(chats)) = (
            lookups::text(&result, row, "field"),
            lookups::text(&result, row, "state"),
            lookups::number(&result, row, "chats"),
        ) {
            found.entry(field).or_default().insert(state, chats);
        }
    }
    Ok(found)
}

pub async fn source_of(
    configuration: &ResolvedConfig,
    node: &str,
) -> Result<Option<String>, AppError> {
    let context = Context::new(configuration, None, QueryScope::default(), "UTC".into());
    let result = context
        .query(statements::SOURCES.into(), BTreeMap::new(), None, 1024)
        .await?;
    Ok(result.rows.iter().find_map(|row| {
        (lookups::text(&result, row, "node").as_deref() == Some(node))
            .then(|| lookups::text(&result, row, "id"))
            .flatten()
    }))
}

/// Execute a bounded read-only query inside an already chosen scope.
pub async fn query(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    scope: QueryScope,
    sql: String,
    parameters: BTreeMap<String, crate::analytics::Scalar>,
) -> Result<crate::analytics::ResultSet, AppError> {
    scope.validate()?;
    let mut request = lookups::query_of(nodes, sql, parameters, Some(scope), 50);
    request.limits.max_bytes = 96 * 1024;
    request.validate()?;
    crate::shared::client::analytics::query(crate::core::required_shared(configuration)?, &request)
        .await
}
