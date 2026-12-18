//! Dashboard wiring for independently validated report sections.
mod conversation;
mod scoring;
#[cfg(test)]
pub(in crate::insights) mod tests;
pub(in crate::insights) use conversation::{FreshConversation, write, write_bounded};
pub(in crate::insights) use mash_app::model::reflection::correctable;
