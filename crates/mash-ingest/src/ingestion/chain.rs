//! Chain values over a source's messages, in the order the client sends them.
//!
//! The value after `n` messages is BLAKE3 of the value after `n - 1` and of
//! the BLAKE3 of the `n`th message's JSON exactly as it is sent, so two equal
//! values at the same position mean two equal prefixes. The client computes
//! them from the messages it prepares and the service from the messages it
//! receives; the upload digest already requires that a command encodes to the
//! same bytes on both sides.
use crate::{AppError, NormalizedMessage};

/// The chain value of an empty prefix.
const START: &[u8] = b"mash source chain 1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chain([u8; 32]);

impl Chain {
    pub fn start() -> Self {
        Self(*blake3::hash(START).as_bytes())
    }

    /// The digest one message contributes: BLAKE3 of its JSON.
    pub fn message_digest(message: &NormalizedMessage) -> Result<String, AppError> {
        let bytes = serde_json::to_vec(message)
            .map_err(|_| AppError::internal("could not encode a source message"))?;
        Ok(blake3::hash(&bytes).to_hex().to_string())
    }

    /// The value after one more message whose [`Self::message_digest`] is
    /// `digest`.
    pub fn next(self, digest: &str) -> Result<Self, AppError> {
        let digest = blake3::Hash::from_hex(digest)
            .map_err(|_| AppError::database_data("invalid source message digest"))?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.0);
        hasher.update(digest.as_bytes());
        Ok(Self(*hasher.finalize().as_bytes()))
    }

    pub fn push(self, message: &NormalizedMessage) -> Result<Self, AppError> {
        self.next(&Self::message_digest(message)?)
    }

    pub fn parse(value: &str) -> Result<Self, AppError> {
        blake3::Hash::from_hex(value)
            .map(|hash| Self(*hash.as_bytes()))
            .map_err(|_| AppError::usage("invalid source chain value"))
    }

    pub fn hex(self) -> String {
        blake3::Hash::from_bytes(self.0).to_hex().to_string()
    }
}

/// A digest of a whole Claude lineage, entry by entry in key order.
pub fn lineage(lineage: &crate::claude::Lineage) -> String {
    let mut hasher = blake3::Hasher::new();
    for (message, parent) in lineage {
        hasher.update(&(message.len() as u64).to_le_bytes());
        hasher.update(message.as_bytes());
        match parent {
            Some(parent) => {
                hasher.update(&[1]);
                hasher.update(&(parent.len() as u64).to_le_bytes());
                hasher.update(parent.as_bytes());
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    hasher.finalize().to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::Chain;

    #[test]
    fn equal_values_mean_equal_prefixes_and_order_matters() {
        let a = blake3::hash(b"a").to_hex().to_string();
        let b = blake3::hash(b"b").to_hex().to_string();
        let ab = Chain::start().next(&a).unwrap().next(&b).unwrap();
        let ba = Chain::start().next(&b).unwrap().next(&a).unwrap();
        assert_ne!(ab, ba);
        assert_eq!(Chain::parse(&ab.hex()).unwrap(), ab);
        assert_ne!(Chain::start().next(&a).unwrap(), Chain::start());
    }
}
