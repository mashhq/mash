//! The fields of the `chat_topics` grain: each chat's topics at every level.
//! Read with the chat's own fields, as every grain is.
use super::{FieldKind, Grain};

/// Name, type, grains, unit and meaning of each field.
pub(super) const FIELDS: &[(&str, FieldKind, &[Grain], &str, &str)] = {
    use FieldKind::{Boolean, Integer, Text};
    use Grain::ChatTopics;
    &[
        (
            "topic",
            Text,
            &[ChatTopics],
            "topic",
            "The topic's title, written by the annotation service from its phrases; Unnamed topic until it is named.",
        ),
        (
            "topic_id",
            Text,
            &[ChatTopics],
            "topic",
            "The topic's identity: group with it beside topic, since titles need not be unique. Kept across rebuilds while the topic keeps most of its phrases.",
        ),
        (
            "topic_level",
            Integer,
            &[ChatTopics],
            "level",
            "0 for a base topic of similar phrases; each level above groups the one below.",
        ),
        (
            "topic_top",
            Boolean,
            &[ChatTopics],
            "boolean",
            "Whether the topic is a broadest one, with no topic above it.",
        ),
        (
            "parent_topic_id",
            Text,
            &[ChatTopics],
            "topic",
            "The topic one level up, if any.",
        ),
        (
            "topic_phrases",
            Integer,
            &[ChatTopics],
            "phrases",
            "The chat's topic phrases under the topic.",
        ),
    ]
};
