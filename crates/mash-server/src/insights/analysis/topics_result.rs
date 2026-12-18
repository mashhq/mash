//! Existing supplied-category assembly; learned discovery stays retired.
pub(super) mod categories;
pub(super) mod metadata;
use super::topics::{Error, Work};

pub(super) struct Run {
    pub executed_at: String,
    pub id: String,
}
