//! Old descriptive inputs are validated even when an action ignores them.
use super::{Error, Result, Work};
use crate::insights::{chart_metadata::objects, chart_rows};
use mash_protocol::{
    analytics::{self, Column, Scalar},
    insights::{Chart, Provenance, ResultSet},
};
use serde::{Deserialize, Deserializer, de::Error as _};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

pub(in crate::insights) struct Input {
    raw: Box<RawValue>,
    query: bool,
}

pub(super) fn decode(raw: &RawValue, work: &Work<'_>) -> Result<Input> {
    let child = super::super::remaining(work, raw.get().len())?;
    let query =
        crate::insights::reports::files::legacy::query(raw, &child).map_err(
            |error| match error {
                crate::insights::reports::Error::Work(error) => Error::from(error),
                _ => Error::InvalidRequest,
            },
        )?;
    Ok(Input {
        raw: raw.to_owned(),
        query,
    })
}

impl Input {
    pub(in crate::insights) fn retained_bytes(&self) -> usize {
        size_of::<Self>().saturating_add(self.raw.get().len())
    }
    pub(in crate::insights) fn canonical(&self, work: &Work<'_>) -> Result<ResultSet> {
        if !self.query {
            return Err(Error::ResultMismatch);
        }
        work.check()?;
        super::query::admission(&self.raw, work)?;
        let objects::Fields(fields) =
            serde_json::from_str(self.raw.get()).map_err(|_| Error::InvalidRequest)?;
        let objects::Fields(provenance) =
            serde_json::from_str(fields.get("provenance").ok_or(Error::InvalidRequest)?.get())
                .map_err(|_| Error::InvalidRequest)?;
        if let Some(raw) = provenance.get("scope").filter(|raw| raw.get() != "null") {
            super::query::selection(raw)?;
        }
        if let Some(raw) = provenance.get("parameters") {
            super::query::parameters(raw)?;
        }
        let value: Canonical =
            serde_json::from_str(self.raw.get()).map_err(|_| Error::InvalidRequest)?;
        let result = ResultSet {
            columns: value.columns,
            rows: value.rows,
            truncated: value.truncated,
            provenance: Provenance::Query(Box::new(value.provenance.0)),
            visualization: value.visualization,
            warnings: value.warnings,
        };
        work.allocation(crate::insights::reports::service::capacity::result_bytes(
            &result, work,
        )?)?;
        Ok(result)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Canonical {
    #[serde(deserialize_with = "objects::many")]
    columns: Vec<Column>,
    #[serde(deserialize_with = "chart_rows::deserialize")]
    rows: Vec<Vec<Scalar>>,
    #[serde(default)]
    truncated: bool,
    provenance: QueryProvenance,
    #[serde(default, deserialize_with = "crate::insights::chart_wire::optional")]
    visualization: Option<Chart>,
    #[serde(default)]
    warnings: Vec<String>,
}

struct QueryProvenance(analytics::Provenance);
impl<'de> Deserialize<'de> for QueryProvenance {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            source_revision: String,
            sources: Vec<Source>,
            sql: String,
            parameters: BTreeMap<String, Scalar>,
            executed_at: String,
            #[serde(default)]
            scope: Option<analytics::QueryScope>,
            #[serde(default)]
            excluded_undated_messages: u64,
            #[serde(default)]
            coverage: Vec<analytics::FieldCoverage>,
        }
        let value = objects::one::<D, Fields>(decoder)?;
        Ok(Self(analytics::Provenance {
            source_revision: value.source_revision,
            sources: value.sources.into_iter().map(|row| row.0).collect(),
            sql: value.sql,
            parameters: value.parameters,
            executed_at: value.executed_at,
            scope: value.scope,
            excluded_undated_messages: value.excluded_undated_messages,
            coverage: value.coverage,
        }))
    }
}
struct Source(analytics::Source);
impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> std::result::Result<Self, D::Error> {
        let raw = <&RawValue>::deserialize(decoder)?;
        let objects::Fields(mut fields) =
            serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
        fields
            .entry("coverage".into())
            .or_insert(serde_json::from_str(r#""unknown""#).map_err(D::Error::custom)?);
        analytics::Source::deserialize(
            serde::de::value::MapDeserializer::<_, serde_json::Error>::new(fields.into_iter()),
        )
        .map(Self)
        .map_err(D::Error::custom)
    }
}
