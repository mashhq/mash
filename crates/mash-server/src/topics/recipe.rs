//! What builds a group's topics or subjects, kept with them: Mash's way of
//! building them (`VERSION` and the parameters), the embedding recipe, the
//! prompts and the model. A change to any of them builds them again; so
//! does drift: a name lost to a forgotten chat, or enough unplaced phrases.
use super::build;
use super::embed::Embedder;
use super::{merging, naming, subjects};
use mash_app::topic_history::{HierarchyRow, StoredTopics, TopicKind};

/// Bumped whenever how topics or subjects are built changes: every group's
/// are built again.
pub(crate) const VERSION: i32 = 1;
/// A new topic phrase joins the nearest base topic at least this similar.
pub(crate) const JOIN: f32 = 0.55;
/// Unplaced phrases that start a rebuild at least.
pub(crate) const MIN_UNPLACED: usize = 12;

/// A digest of the parameters `kind` is built with.
pub(crate) fn parameters(kind: TopicKind) -> String {
    let text = match kind {
        TopicKind::Topic => format!(
            "topic\0{VERSION}\0{}\0{}\0{}\0{}\0{JOIN}\0{MIN_UNPLACED}\0{}\0{}\0{}",
            build::BASE_SIZE,
            build::TOP,
            build::NEIGHBOURHOOD,
            build::MERGE,
            naming::PER_REQUEST,
            naming::INSIDE,
            naming::NEARBY
        ),
        TopicKind::Subject => format!(
            "subject\0{VERSION}\0{}\0{}\0{MIN_UNPLACED}",
            build::NEIGHBOURHOOD,
            subjects::JOIN
        ),
    };
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// A digest of what the service is asked for `kind`.
pub(crate) fn prompt_digest(kind: TopicKind) -> String {
    match kind {
        TopicKind::Topic => naming::prompt_digest(),
        TopicKind::Subject => merging::prompt_digest(),
    }
}

/// Whether what built them is what would build them now.
pub(crate) fn same_recipe(hierarchy: &HierarchyRow, model: &str, kind: TopicKind) -> bool {
    hierarchy.version == VERSION
        && hierarchy.parameters == parameters(kind)
        && hierarchy.prompt_digest == prompt_digest(kind)
        && hierarchy.model == model
        && hierarchy.recipe == Embedder::recipe()
}

/// Whether they need building again.
pub(crate) fn needs_rebuild(
    stored: &StoredTopics,
    model: &str,
    kind: TopicKind,
    unplaced: usize,
    placed: usize,
) -> bool {
    match &stored.hierarchy {
        None => unplaced > 0,
        Some(hierarchy) => {
            (unplaced + placed > 0)
                && (!same_recipe(hierarchy, model, kind)
                    || stored.topics.iter().any(|topic| topic.title.is_none())
                    || unplaced >= MIN_UNPLACED.max(placed / 10))
        }
    }
}
