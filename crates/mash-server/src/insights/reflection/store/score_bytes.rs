//! Preserve the original paid-file member order and explicit optional nulls.
use mash_protocol::insights::reflection::Skipped;
use mash_protocol::insights::reflection::{DecisionService, MessageRef, PromptScore, Pushback};
use serde::{Serialize, Serializer, ser::SerializeSeq};

#[derive(Serialize)]
struct WireValue<'a> {
    #[serde(rename = "ref")]
    reference: &'a MessageRef,
    score: f64,
    input: &'a Option<String>,
}
struct Scores<'a>(&'a [PromptScore]);
impl Serialize for Scores<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
        for score in self.0 {
            sequence.serialize_element(&WireValue {
                reference: &score.reference,
                score: score.score,
                input: &score.input,
            })?;
        }
        sequence.end()
    }
}
#[derive(Serialize)]
struct Kept<'a> {
    service: DecisionService,
    model: &'a str,
    scorer: &'a str,
    threshold: f64,
    input_tokens: u64,
    scores: Scores<'a>,
    skipped: &'a Option<Skipped>,
}
pub(super) fn serialize<S: Serializer>(value: &Pushback, serializer: S) -> Result<S::Ok, S::Error> {
    Kept {
        service: value.service,
        model: &value.model,
        scorer: &value.scorer,
        threshold: value.threshold,
        input_tokens: value.input_tokens,
        scores: Scores(&value.scores),
        skipped: &value.skipped,
    }
    .serialize(serializer)
}
