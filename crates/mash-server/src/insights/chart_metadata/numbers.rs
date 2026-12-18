//! Exact integer leaves in the old orjson output domain, including unsigned IDs.
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use serde_json::value::RawValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::insights) struct Integer(i128);

impl<'de> Deserialize<'de> for Integer {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let raw = Box::<RawValue>::deserialize(decoder)?;
        let value = raw.get().parse::<i128>().map_err(D::Error::custom)?;
        if !(i128::from(i64::MIN)..=i128::from(u64::MAX)).contains(&value) {
            return Err(D::Error::custom(
                "metadata integer exceeds JSON output bounds",
            ));
        }
        Ok(Self(value))
    }
}

impl Serialize for Integer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Ok(value) = i64::try_from(self.0) {
            serializer.serialize_i64(value)
        } else {
            serializer.serialize_u64(
                u64::try_from(self.0).map_err(<S::Error as serde::ser::Error>::custom)?,
            )
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub(in crate::insights) enum Scalar {
    Null,
    Boolean(bool),
    Integer(Integer),
    Number(f64),
    Text(String),
}

impl<'de> Deserialize<'de> for Scalar {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let raw = Box::<RawValue>::deserialize(decoder)?;
        let value = raw.get();
        match value.as_bytes().first() {
            Some(b'n') if value == "null" => Ok(Self::Null),
            Some(b't' | b'f') => serde_json::from_str(value)
                .map(Self::Boolean)
                .map_err(D::Error::custom),
            Some(b'"') => serde_json::from_str(value)
                .map(Self::Text)
                .map_err(D::Error::custom),
            Some(b'-' | b'0'..=b'9') => {
                if value.bytes().any(|byte| matches!(byte, b'.' | b'e' | b'E')) {
                    let number: f64 = serde_json::from_str(value).map_err(D::Error::custom)?;
                    if !number.is_finite() {
                        return Err(D::Error::custom("metadata number must be finite"));
                    }
                    Ok(Self::Number(number))
                } else {
                    serde_json::from_str(value)
                        .map(Self::Integer)
                        .map_err(D::Error::custom)
                }
            }
            _ => Err(D::Error::custom("metadata parameter must be a scalar")),
        }
    }
}
