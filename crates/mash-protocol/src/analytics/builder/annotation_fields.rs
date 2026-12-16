//! The fields of the annotation grains: each chat's annotations and the
//! claims they make. Read with the chat's own fields, as every grain is.
use super::{FieldKind, Grain};

/// Both annotation grains.
const ANNOTATED: &[Grain] = &[Grain::Annotations, Grain::AnnotationFacts];

/// Name, type, grains, unit and meaning of each field.
pub(super) const FIELDS: &[(&str, FieldKind, &[Grain], &str, &str)] = {
    use FieldKind::{Boolean, Integer, Text, Timestamp};
    use Grain::{AnnotationFacts, Annotations};
    &[
        (
            "annotator",
            Text,
            ANNOTATED,
            "annotator",
            "What wrote the annotation: chat_facets.",
        ),
        (
            "annotator_version",
            Integer,
            ANNOTATED,
            "version",
            "The annotator's version; with model, which version wrote the annotation.",
        ),
        (
            "model",
            Text,
            ANNOTATED,
            "model",
            "The model that wrote the annotation.",
        ),
        (
            "source",
            Text,
            ANNOTATED,
            "source",
            "model, or person when the person corrected the annotation; a correction is the chat's latest until the chat changes.",
        ),
        (
            "state",
            Text,
            ANNOTATED,
            "state",
            "current, stale (the chat changed since), failed or excluded.",
        ),
        (
            "latest",
            Boolean,
            ANNOTATED,
            "boolean",
            "Whether this is the chat's most recently written annotation by its annotator.",
        ),
        (
            "written_at",
            Timestamp,
            ANNOTATED,
            "instant",
            "When the annotation was written.",
        ),
        (
            "goal",
            Text,
            &[Annotations],
            "goal",
            "The chat's goal category: build_feature, fix_bug, refactor, investigate, review, test, document, deploy_release, configure_tooling, research, plan_design, analyze_data or other.",
        ),
        (
            "outcome",
            Text,
            &[Annotations],
            "outcome",
            "Where the chat got to: done, partly, abandoned, blocked or unclear.",
        ),
        (
            "friction_count",
            Integer,
            &[Annotations],
            "moments",
            "Friction moments the annotation names.",
        ),
        (
            "choice_count",
            Integer,
            &[Annotations],
            "choices",
            "Choices the annotation names.",
        ),
        (
            "facet",
            Text,
            &[AnnotationFacts],
            "facet",
            "goal, outcome, friction, choice or topic (a short phrase in subject naming what the chat was about).",
        ),
        (
            "value",
            Text,
            &[AnnotationFacts],
            "value",
            "The goal category or outcome, or a choice's kind: design, technology or process.",
        ),
        (
            "subject",
            Text,
            &[AnnotationFacts, Grain::ChatSubjects],
            "text",
            "What a choice is about, such as PostgreSQL: as the annotation spelled it at annotation_facts grain, the subject's canonical name at chat_subjects grain.",
        ),
        (
            "ordinal",
            Integer,
            &[AnnotationFacts],
            "position",
            "The claim's place in its annotation.",
        ),
    ]
};
