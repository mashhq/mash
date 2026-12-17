//! Answers and their evidence; no executable plan is stored or returned.
use crate::AppError;
use mash_app::{
    analytics::{QueryScope, ResultSet},
    core::evidence::{self, dialogue},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "DirectQuestionState")]
pub(super) enum State {
    Answered,
    Clarify,
    Unanswerable,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    pub state: State,
    pub parts: Vec<DraftPart>,
    pub limitations: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct DraftPart {
    pub text: String,
    /// Evidence handle, such as r1/e1, r2/m0, r3/f1, or r4 for a SQL result.
    pub citations: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "DirectQuestionAnswer")]
pub(super) struct Answer {
    pub question: String,
    pub state: State,
    pub scope: QueryScope,
    pub parts: Vec<Part>,
    pub lookups: Vec<Observation>,
    pub limitations: Vec<String>,
    pub spend: Spend,
    pub elapsed_ms: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "DirectQuestionPart")]
pub(super) struct Part {
    pub text: String,
    pub citations: Vec<Citation>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "DirectQuestionCitation")]
pub(super) struct Citation {
    pub handle: String,
    pub source_id: Option<String>,
    pub node: Option<String>,
    pub chat_id: Option<String>,
    pub message_id: Option<String>,
    pub record_id: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "DirectQuestionObservation")]
pub(super) struct Observation {
    pub handle: String,
    pub result: Finding,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
#[schemars(rename = "DirectQuestionFinding")]
pub(super) enum Finding {
    Evidence(evidence::Evidence),
    Dialogue(Box<dialogue::Page>),
    Query(Box<ResultSet>),
}

impl Observation {
    fn citation(&self, handle: &str) -> Option<Citation> {
        let mut citation = Citation {
            handle: handle.into(),
            source_id: None,
            node: None,
            chat_id: None,
            message_id: None,
            record_id: None,
        };
        match &self.result {
            Finding::Evidence(found) => {
                let local = handle.strip_prefix(&format!("{}/", self.handle))?;
                if found.figures.iter().any(|figure| figure.handle == local) {
                    return Some(citation);
                }
                let item = found.items.iter().find(|item| item.handle == local)?;
                citation.source_id = Some(item.source_id.clone());
                citation.node.clone_from(&item.node);
                citation.chat_id.clone_from(&item.chat_id);
                citation.message_id.clone_from(&item.message_id);
                citation.record_id.clone_from(&item.record_id);
            }
            Finding::Dialogue(page) => {
                let index = handle
                    .strip_prefix(&format!("{}/m", self.handle))?
                    .parse::<usize>()
                    .ok()?;
                let message = page.messages.get(index)?;
                citation.source_id = Some(message.source_id.clone());
                citation.node.clone_from(&message.node);
                citation.chat_id = Some(message.chat_id.clone());
                citation.message_id = Some(message.message_id.clone());
            }
            Finding::Query(_) if handle == self.handle => {}
            Finding::Query(_) => return None,
        }
        Some(citation)
    }
}

impl Draft {
    pub(super) fn check(
        &self,
        observations: &[Observation],
        masking: crate::redaction::Policy,
    ) -> Result<Vec<Part>, AppError> {
        if self.parts.is_empty()
            || self.parts.len() > 12
            || self.limitations.len() > 12
            || self.limitations.iter().any(|text| text.len() > 2_000)
        {
            return Err(AppError::usage(
                "The answer must contain 1–12 bounded parts and at most 12 limitations.",
            ));
        }
        self.parts
            .iter()
            .map(|part| {
                if part.text.trim().is_empty()
                    || part.text.len() > 8_000
                    || part.citations.len() > 20
                    || (self.state == State::Answered && part.citations.is_empty())
                {
                    return Err(AppError::usage(
                        "Every answered part needs text and citations to returned evidence.",
                    ));
                }
                let citations = part
                    .citations
                    .iter()
                    .map(|handle| {
                        observations
                            .iter()
                            .find_map(|observation| observation.citation(handle))
                            .ok_or_else(|| {
                                AppError::usage("An answer cited evidence that was not returned.")
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Part {
                    text: masking.text(&part.text),
                    citations,
                })
            })
            .collect()
    }
}

#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "DirectQuestionSpend")]
pub(super) struct Spend {
    pub requests: u32,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cost_usd: Option<f64>,
}

impl Default for Spend {
    fn default() -> Self {
        Self {
            requests: 0,
            input_tokens: Some(0),
            output_tokens: Some(0),
            cost_usd: Some(0.0),
        }
    }
}

impl Spend {
    pub(super) fn add(&mut self, usage: &rig_core::completion::Usage) {
        self.requests += 1;
        self.input_tokens = self
            .input_tokens
            .zip(usage.input_tokens)
            .map(|(a, b)| a.saturating_add(b));
        self.output_tokens = self
            .output_tokens
            .zip(usage.output_tokens)
            .map(|(a, b)| a.saturating_add(b));
        self.cost_usd = self
            .cost_usd
            .zip(
                usage
                    .cost
                    .as_ref()
                    .filter(|cost| cost.total.is_finite() && cost.total >= 0.0)
                    .map(|cost| cost.total),
            )
            .map(|(a, b)| a + b);
    }
}
