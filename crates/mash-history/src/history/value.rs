//! Lossless canonical values across PostgreSQL's text and JSONB NUL restriction.
use serde::Serialize;
use sqlx::{
    Decode, Encode, Postgres, Type,
    encode::IsNull,
    error::BoxDynError,
    postgres::{PgArgumentBuffer, PgTypeInfo, PgValueRef},
    types::Json,
};

pub(super) struct Utf8(pub String);

impl Type<Postgres> for Utf8 {
    fn type_info() -> PgTypeInfo {
        <Vec<u8> as Type<Postgres>>::type_info()
    }
}

impl<'r> Decode<'r, Postgres> for Utf8 {
    fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
        let bytes = <Vec<u8> as Decode<Postgres>>::decode(value)?;
        Ok(Self(String::from_utf8(bytes)?))
    }
}

impl From<Utf8> for String {
    fn from(value: Utf8) -> Self {
        value.0
    }
}

pub(super) struct OptionalUtf8(pub Option<String>);

impl Type<Postgres> for OptionalUtf8 {
    fn type_info() -> PgTypeInfo {
        Utf8::type_info()
    }
}

impl<'r> Decode<'r, Postgres> for OptionalUtf8 {
    fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
        Ok(Self(Option::<Utf8>::decode(value)?.map(|value| value.0)))
    }
}

impl From<OptionalUtf8> for Option<String> {
    fn from(value: OptionalUtf8) -> Self {
        value.0
    }
}

/// PostgreSQL `json` preserves escaped NUL in opaque canonical payloads.
/// Giving `SQLx` the exact parameter type avoids its usual JSONB preference.
pub(super) struct JsonText<T>(pub T);

impl<T> Type<Postgres> for JsonText<T> {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_name("json")
    }
}

impl<T: Serialize> Encode<'_, Postgres> for JsonText<T> {
    fn encode_by_ref(&self, buffer: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        Json(&self.0).encode_by_ref(buffer)
    }
}

/// Analytical text shows NUL as the visible Unicode control picture.
/// Exact strings remain available through canonical reads and archive export.
pub(super) fn analytical(text: &str) -> String {
    text.replace('\0', "␀")
}

pub(super) fn analytical_json<T: Serialize>(
    value: &T,
) -> Result<serde_json::Value, crate::AppError> {
    let mut value = serde_json::to_value(value)
        .map_err(|_| crate::AppError::internal("canonical JSON could not be encoded"))?;
    normalize(&mut value);
    Ok(value)
}

pub(super) fn contains_nul<T: Serialize>(value: &T) -> Result<bool, crate::AppError> {
    let value = serde_json::to_value(value)
        .map_err(|_| crate::AppError::internal("canonical JSON could not be encoded"))?;
    Ok(json_contains_nul(&value))
}

fn json_contains_nul(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains('\0'),
        serde_json::Value::Array(items) => items.iter().any(json_contains_nul),
        serde_json::Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| key.contains('\0') || json_contains_nul(value)),
        _ => false,
    }
}

fn normalize(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => *text = analytical(text),
        serde_json::Value::Array(items) => items.iter_mut().for_each(normalize),
        serde_json::Value::Object(fields) => {
            let previous = std::mem::take(fields);
            for (key, mut value) in previous {
                normalize(&mut value);
                fields.insert(key.replace('\\', "\\\\").replace('\0', "\\0"), value);
            }
        }
        _ => {}
    }
}

pub(super) fn attachment_digests(message: &mash_silver::NormalizedMessage) -> Vec<&str> {
    message
        .attachments
        .iter()
        .filter_map(|source| match source {
            crate::attachments::Source::Retained { metadata } => metadata.digest.as_deref(),
            _ => None,
        })
        .collect()
}
