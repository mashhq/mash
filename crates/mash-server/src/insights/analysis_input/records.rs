//! Map-only legacy records decoded into the actual shared types.
use super::super::chart_metadata::objects::{self, Fields};
use mash_protocol::analytics::{Dataset, Source, ToolCall};
use serde::{
    Deserialize, Deserializer,
    de::{Error, MapAccess, Visitor},
};
use serde_json::value::RawValue;
use std::{collections::BTreeSet, fmt};

pub(super) fn object(raw: &RawValue) -> Result<(), serde_json::Error> {
    serde_json::from_str::<Fields<'_>>(raw.get()).map(|_| ())
}

pub(super) struct Many<T>(pub Vec<T>);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Many<T> {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        objects::many(decoder).map(Self)
    }
}

struct SourceRecord(Source);
impl<'de> Deserialize<'de> for SourceRecord {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let raw = <&RawValue>::deserialize(decoder)?;
        let Fields(mut fields) = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
        fields.entry("coverage".to_owned()).or_insert(
            serde_json::from_str::<&RawValue>(r#""unknown""#).map_err(D::Error::custom)?,
        );
        Source::deserialize(
            serde::de::value::MapDeserializer::<_, serde_json::Error>::new(fields.into_iter()),
        )
        .map(Self)
        .map_err(D::Error::custom)
    }
}

struct ToolRecord(ToolCall);
impl<'de> Deserialize<'de> for ToolRecord {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let raw = <&RawValue>::deserialize(decoder)?;
        let Fields(fields) = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
        for field in ["call_execution", "result_execution"] {
            if let Some(raw) = fields.get(field)
                && raw.get() != "null"
            {
                object(raw).map_err(D::Error::custom)?;
            }
        }
        serde_json::from_str(raw.get())
            .map(Self)
            .map_err(D::Error::custom)
    }
}

/// No alternate owning Dataset schema: fill the actual struct, using only the
/// old runtime's real defaults. Required source identity/revision stay required.
pub(in crate::insights) fn dataset<'de, D: Deserializer<'de>>(
    decoder: D,
) -> Result<Dataset, D::Error> {
    struct Input;
    impl<'de> Visitor<'de> for Input {
        type Value = Dataset;
        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("an analytical dataset object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Dataset, A::Error> {
            let mut result = Dataset {
                format_version: 1,
                source_revision: String::new(),
                sources: Vec::new(),
                warnings: Vec::new(),
                chats: Vec::new(),
                messages: Vec::new(),
                tool_calls: Vec::new(),
                turns: Vec::new(),
                memories: Vec::new(),
                evidence: Vec::new(),
                scope: None,
                excluded_undated_messages: 0,
                excluded_automated_messages: 0,
            };
            let mut seen = BTreeSet::new();
            while let Some(field) = map.next_key::<String>()? {
                if !seen.insert(field.clone()) {
                    return Err(A::Error::custom("duplicate dataset field"));
                }
                match field.as_str() {
                    "format_version" => result.format_version = map.next_value()?,
                    "source_revision" => result.source_revision = map.next_value()?,
                    "sources" => {
                        result.sources = map
                            .next_value::<Vec<SourceRecord>>()?
                            .into_iter()
                            .map(|record| record.0)
                            .collect();
                    }
                    "warnings" => result.warnings = map.next_value()?,
                    "chats" => result.chats = map.next_value::<Many<_>>()?.0,
                    "messages" => result.messages = map.next_value::<Many<_>>()?.0,
                    "tool_calls" => {
                        result.tool_calls = map
                            .next_value::<Vec<ToolRecord>>()?
                            .into_iter()
                            .map(|record| record.0)
                            .collect();
                    }
                    "turns" => result.turns = map.next_value::<Many<_>>()?.0,
                    "memories" => result.memories = map.next_value::<Many<_>>()?.0,
                    "evidence" => result.evidence = map.next_value::<Many<_>>()?.0,
                    "scope" => {
                        let raw = map.next_value::<Option<&RawValue>>()?;
                        result.scope = raw
                            .map(|raw| {
                                scope_records(raw)?;
                                serde_json::from_str(raw.get())
                            })
                            .transpose()
                            .map_err(A::Error::custom)?;
                    }
                    "excluded_undated_messages" => {
                        result.excluded_undated_messages = map.next_value()?;
                    }
                    "excluded_automated_messages" => {
                        result.excluded_automated_messages = map.next_value()?;
                    }
                    _ => return Err(A::Error::custom("unknown dataset field")),
                }
            }
            if !seen.contains("source_revision")
                || !seen.contains("sources")
                || result.format_version != 1
            {
                return Err(A::Error::custom(
                    "dataset requires version 1 and source identities",
                ));
            }
            Ok(result)
        }
    }
    decoder.deserialize_map(Input)
}

pub(super) fn scope_records(raw: &RawValue) -> Result<(), serde_json::Error> {
    let Fields(fields) = serde_json::from_str(raw.get())?;
    for field in ["chats", "turns"] {
        if let Some(raw) = fields.get(field)
            && raw.get() != "null"
        {
            let values: Vec<&RawValue> = serde_json::from_str(raw.get())?;
            for value in values {
                object(value)?;
            }
        }
    }
    Ok(())
}
