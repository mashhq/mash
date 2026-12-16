//! What builds a group's topics or subjects, kept with them: Mash's way of
//! building them (`VERSION` and the parameters), the embedding recipe, the
//! prompts and the model. A change to any of them builds them again; so
//! does drift: a name lost to a forgotten chat, or enough phrases waiting
//! for a topic. A phrase the last build left in no topic is not waiting.
use super::build;
use super::embed::Embedder;
use super::{merging, naming, subjects};
use mash_history::history::{HierarchyRow, StoredPhrase, StoredTopics, TopicKind};

/// Bumped whenever how topics or subjects are built changes: every group's
/// are built again. Version 2 joins base groups of one subject, leaves
/// phrases no subject fits in no topic, and carries a lone member up in
/// place of a broader topic. Version 3 splits base groups of two subjects,
/// refuses names in another language, unfinished descriptions and titles
/// joining two subjects of loosely alike phrases, joins siblings the
/// grouping names as one subject, and leaves no topic of a lower level at
/// the top beside broader ones where a broader one is alike.
pub(crate) const VERSION: i32 = 3;
/// A new topic phrase joins the nearest base topic at least this similar.
pub(crate) const JOIN: f32 = 0.52;
/// Unplaced phrases that start a rebuild at least.
pub(crate) const MIN_UNPLACED: usize = 12;

/// A digest of the parameters `kind` is built with.
pub(crate) fn parameters(kind: TopicKind) -> String {
    let text = match kind {
        TopicKind::Topic => format!(
            "topic\0{VERSION}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{JOIN}\0{MIN_UNPLACED}\0{}\0{}\0{}",
            build::BASE_SIZE,
            build::COHESION,
            build::OUTLIER,
            build::SPLIT,
            build::LOOSE,
            build::SAME,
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

/// Whether a stored phrase is one the last build left in no topic, as no
/// subject fit it: it was there when they were built, and is not waiting.
pub(crate) fn left_out(stored: &StoredTopics, phrase: &StoredPhrase) -> bool {
    phrase.topic_id.is_none()
        && stored
            .hierarchy
            .as_ref()
            .is_some_and(|hierarchy| phrase.added_at <= hierarchy.built_at)
}

/// Whether they need building again: `unplaced` counts the phrases waiting
/// for a topic, not those the last build left out.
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
