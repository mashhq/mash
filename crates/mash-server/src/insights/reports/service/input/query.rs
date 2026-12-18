//! Borrowed old query validation; canonical execution conversion is deferred.
use super::{Error, Result, Work};
use crate::insights::{
    budget,
    chart_metadata::{objects::Fields, selection::Scope},
    chart_wire,
};
use mash_protocol::{
    analytics::{Limits, Scalar},
    insights::Query,
};
use serde_json::value::RawValue;
use std::{borrow::Cow, collections::BTreeMap};

pub(in crate::insights) struct Input {
    raw: Box<RawValue>,
}

pub(super) fn parameters(raw: &RawValue) -> Result<()> {
    let values: BTreeMap<String, &RawValue> =
        serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)?;
    for raw in values.values() {
        let text = raw.get();
        if matches!(text.as_bytes().first(), Some(b'-' | b'0'..=b'9'))
            && !text.bytes().any(|byte| matches!(byte, b'.' | b'e' | b'E'))
        {
            text.parse::<i64>().map_err(|_| Error::InvalidRequest)?;
        }
        let value: Scalar = serde_json::from_str(text).map_err(|_| Error::InvalidRequest)?;
        if matches!(value, Scalar::Number(number) if !number.is_finite()) {
            return Err(Error::InvalidRequest);
        }
    }
    Ok(())
}

pub(super) fn decode(raw: &RawValue, work: &Work<'_>) -> Result<Input> {
    let fields: Fields<'_> = serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)?;
    if fields.0.keys().any(|key| {
        !matches!(
            key.as_str(),
            "nodes" | "selection" | "sql" | "parameters" | "limits" | "chart"
        )
    }) {
        return Err(Error::InvalidRequest);
    }
    let sql: Cow<'_, str> =
        serde_json::from_str(fields.0.get("sql").ok_or(Error::InvalidRequest)?.get())
            .map_err(|_| Error::InvalidRequest)?;
    if !(1..=100_000).contains(&sql.chars().count()) {
        return Err(Error::InvalidRequest);
    }
    if let Some(raw) = fields.0.get("nodes") {
        let _: Option<Vec<String>> =
            serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)?;
    }
    if let Some(raw) = fields.0.get("selection").filter(|raw| raw.get() != "null") {
        let scope: Scope = serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)?;
        scope.validate().map_err(|()| Error::InvalidRequest)?;
    }
    if let Some(raw) = fields.0.get("parameters") {
        parameters(raw)?;
    }
    if let Some(raw) = fields.0.get("limits") {
        let limits: Limits = serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)?;
        if !(1..=100_000).contains(&limits.max_rows)
            || !(1024..=16_000_000).contains(&limits.max_bytes)
            || !(1..=120_000).contains(&limits.timeout_ms)
        {
            return Err(Error::InvalidRequest);
        }
    }
    if let Some(raw) = fields.0.get("chart") {
        let mut decoder = serde_json::Deserializer::from_str(raw.get());
        chart_wire::optional(&mut decoder).map_err(|_| Error::InvalidRequest)?;
    }
    work.allocation(raw.get().len().saturating_mul(2))?;
    Ok(Input {
        raw: raw.to_owned(),
    })
}

impl Input {
    pub(in crate::insights) fn retained_bytes(&self) -> usize {
        size_of::<Self>().saturating_add(self.raw.get().len())
    }
    pub(in crate::insights) fn canonical(&self, work: &Work<'_>) -> Result<Query> {
        work.check()?;
        admission(&self.raw, work)?;
        let Fields(fields) =
            serde_json::from_str(self.raw.get()).map_err(|_| Error::InvalidRequest)?;
        if let Some(raw) = fields.get("selection").filter(|raw| raw.get() != "null") {
            selection(raw)?;
        }
        let mut value: Query =
            serde_json::from_str(self.raw.get()).map_err(|_| Error::InvalidRequest)?;
        if let Some(raw) = fields.get("chart") {
            let mut decoder = serde_json::Deserializer::from_str(raw.get());
            value.chart = chart_wire::optional(&mut decoder).map_err(|_| Error::InvalidRequest)?;
        }
        work.allocation(crate::insights::reports::bounds::query(&value, work)?)?;
        Ok(value)
    }
}

pub(super) fn admission(raw: &RawValue, work: &Work<'_>) -> Result<()> {
    budget::records(raw.get().as_bytes(), work.max_bytes).map_err(|refusal| match refusal {
        budget::Refusal::Invalid => Error::InvalidRequest,
        budget::Refusal::TooLarge => super::super::topics::Error::Budget.into(),
    })
}

pub(super) fn selection(raw: &RawValue) -> Result<()> {
    let Fields(scope) = serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)?;
    if let Some(raw) = scope.get("agents").filter(|raw| raw.get() != "null") {
        let values: Vec<String> =
            serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)?;
        if values.iter().any(|value| {
            <mash_model::provider::Provider as serde::Deserialize>::deserialize(
                serde::de::value::StrDeserializer::<serde::de::value::Error>::new(value),
            )
            .is_err()
        }) {
            return Err(Error::UnknownSelection);
        }
    }
    Ok(())
}
