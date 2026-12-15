//! The person's correction of a chat's annotation: a typed decision about
//! the annotation as the page showed it, never text. It changes the outcome
//! or the goal's category, removes a friction moment or a choice, or marks
//! the whole annotation wrong. The service keeps the result as the person's
//! annotation of that chat content, which the model writing it again does
//! not replace; it calls no model.
use super::{ChatAnnotation, Goal, Outcome};
use serde::{Deserialize, Serialize};

/// Why an annotation the person marked wrong has no notes.
pub const WRONG: &str = "You marked these notes wrong.";

/// One correction.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "AnnotationCorrection")]
pub enum Correction {
    /// The chat set out to do something else.
    Goal { category: Goal },
    /// It ended otherwise.
    Outcome { value: Outcome },
    /// This friction moment or choice, by its place in the annotation's
    /// facts, does not hold.
    Remove { fact: u32 },
    /// None of the annotation holds.
    Wrong {},
}

/// Correct one chat's annotation as the page read it.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotationCorrect")]
pub struct Correct {
    /// Made once for a click and sent again unchanged after an unknown
    /// outcome, so the same correction is never written twice.
    pub operation_id: String,
    pub node_id: String,
    pub chat_id: String,
    /// The annotation's `revision` the page read.
    pub revision: String,
    pub correction: Correction,
}

/// The chat's annotation once corrected.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "AnnotationCorrected")]
pub struct Corrected {
    /// The operation's receipt: the same for a request repeated with its ID.
    pub operation_id: String,
    /// The revision the correction wrote.
    pub revision: String,
    /// The chat's annotation as it now stands.
    #[serde(flatten)]
    pub chat: ChatAnnotation,
}

/// Names one stored annotation: who wrote it, for which content, and when.
pub fn revision(
    annotator: &str,
    version: i64,
    model: &str,
    input_digest: &str,
    source: &str,
    written_at: i64,
) -> String {
    blake3::hash(
        format!("{annotator}\0{version}\0{model}\0{input_digest}\0{source}\0{written_at}")
            .as_bytes(),
    )
    .to_hex()
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_correction_is_a_typed_decision_and_never_text() {
        let goal: Correction =
            serde_json::from_str(r#"{"kind":"goal","category":"fix_bug"}"#).unwrap();
        assert_eq!(
            goal,
            Correction::Goal {
                category: Goal::FixBug
            }
        );
        let removed: Correction = serde_json::from_str(r#"{"kind":"remove","fact":2}"#).unwrap();
        assert_eq!(removed, Correction::Remove { fact: 2 });
        for refused in [
            r#"{"kind":"goal","category":"invented"}"#,
            r#"{"kind":"remove","fact":2,"statement":"text"}"#,
            r#"{"kind":"rewrite","statement":"text"}"#,
            r#"{"kind":"wrong","reason":"text"}"#,
        ] {
            assert!(
                serde_json::from_str::<Correction>(refused).is_err(),
                "{refused}"
            );
        }
        assert_ne!(
            revision("chat_facets", 1, "m", "d", "model", 1),
            revision("chat_facets", 1, "m", "d", "person", 1)
        );
    }
}
