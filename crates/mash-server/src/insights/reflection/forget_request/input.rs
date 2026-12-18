//! Validate released ID bounds before allocating their decoded strings.
use super::super::Work;
use crate::insights::{budget, chart_metadata::objects::Fields, dispatch};
use serde::{
    Deserialize, Deserializer,
    de::{Error, SeqAccess, Visitor},
};
use serde_json::value::RawValue;
use std::fmt;

pub(in crate::insights) struct Input {
    pub(super) chats: Vec<String>,
    pub(super) records: Vec<String>,
}
impl Input {
    pub(super) fn retained(&self) -> usize {
        [&self.chats, &self.records]
            .into_iter()
            .map(|ids| {
                ids.capacity()
                    .saturating_mul(size_of::<String>())
                    .saturating_add(ids.iter().map(String::capacity).sum::<usize>())
                    // Borrowed-ID BTreeSet nodes coexist with these owned strings.
                    .saturating_add(ids.len().saturating_mul(128))
            })
            .sum()
    }
}

struct Ids(Vec<String>);
impl<'de> Deserialize<'de> for Ids {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct List;
        impl<'de> Visitor<'de> for List {
            type Value = Ids;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("at most 1000 nonempty IDs of at most 512 characters")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<Ids, A::Error> {
                let mut ids = Vec::new();
                while let Some(raw) = values.next_element::<&RawValue>()? {
                    // A non-BMP character can use two six-byte JSON escapes.
                    // RawValue borrows without expanding an oversized string.
                    if ids.len() == 1000 || raw.get().len() > 12 * 512 + 2 {
                        return Err(A::Error::custom("forgotten ID limit"));
                    }
                    let id: String = serde_json::from_str(raw.get()).map_err(A::Error::custom)?;
                    if id.is_empty() || id.chars().take(513).count() > 512 {
                        return Err(A::Error::custom("forgotten ID length"));
                    }
                    ids.push(id);
                }
                Ok(Ids(ids))
            }
        }
        decoder.deserialize_seq(List)
    }
}

pub(in crate::insights) fn decode(body: &[u8], work: &Work<'_>) -> Result<Input, Vec<u8>> {
    work.check().map_err(super::work_error)?;
    budget::records(body, work.max_bytes.min(budget::DECODED_BYTES)).map_err(|refusal| {
        match refusal {
            budget::Refusal::Invalid => dispatch::invalid_request(),
            budget::Refusal::TooLarge => dispatch::failure(
                dispatch::Code::InputTooLarge,
                "Forgotten IDs exceed the decoded allocation bound.",
            ),
        }
    })?;
    let fields: Fields<'_> =
        serde_json::from_slice(body).map_err(|_| dispatch::invalid_request())?;
    if fields
        .0
        .keys()
        .any(|key| !matches!(key.as_str(), "operation" | "chat_ids" | "record_ids"))
    {
        return Err(dispatch::invalid_request());
    }
    let operation = fields
        .0
        .get("operation")
        .ok_or_else(dispatch::invalid_request)?;
    if dispatch::tag(operation, "reflection_forget".len())
        .map_err(|()| dispatch::invalid_request())?
        != "reflection_forget"
    {
        return Err(dispatch::invalid_request());
    }
    let ids = |name| -> Result<Vec<String>, Vec<u8>> {
        fields.0.get(name).map_or_else(
            || Ok(Vec::new()),
            |raw| {
                serde_json::from_str::<Ids>(raw.get())
                    .map(|ids| ids.0)
                    .map_err(|_| dispatch::invalid_request())
            },
        )
    };
    let input = Input {
        chats: ids("chat_ids")?,
        records: ids("record_ids")?,
    };
    if input.chats.is_empty() && input.records.is_empty() {
        return Err(dispatch::invalid_request());
    }
    work.check().map_err(super::work_error)?;
    if input.retained() > work.max_bytes {
        return Err(super::work_error(
            crate::insights::analysis::topics::Error::Budget,
        ));
    }
    Ok(input)
}
