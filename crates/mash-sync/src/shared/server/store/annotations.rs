//! The store's side of annotation: a chat's dialogue as an annotator reads
//! it (masked under the service's policy, chapter by chapter, within one
//! budget), the plan for a selection, keeping what passed the checks again,
//! and reading a chat's annotation back, masked like every other read.
use super::{Identity, Store};
use crate::AppError;
use crate::history::{KeptAnnotation, PlanRow};
use crate::shared::protocol::annotations::{
    Annotator, BUDGET, ChatAnnotation, ChatRef, ChatRequest, Correct, Corrected, Dialogue, Fact,
    Line, Section, Speaker, State, check_facts, collapse, select,
};
use crate::shared::protocol::chapters::Chapters;

/// A chat as one annotator request reads it.
pub struct Prepared {
    /// The machine that holds the chat.
    pub scope: Identity,
    /// The chat's fingerprint when its dialogue was read.
    pub fingerprint: String,
    /// The lines chosen from each chapter.
    pub sections: Vec<Section>,
    /// Every line of its dialogue, masked, for checking citations.
    pub dialogue: Vec<Line>,
}

impl Prepared {
    /// The dialogue the citations are checked against.
    pub fn lines(&self) -> Dialogue<'_> {
        Dialogue::new(
            self.dialogue
                .iter()
                .map(|line| (line.message_id.as_str(), line.by, line.text.as_str())),
        )
    }

    /// Whether the person wrote anything in it.
    pub fn person_spoke(&self) -> bool {
        self.dialogue.iter().any(|line| line.by == Speaker::Person)
    }
}

/// What to keep for one chat.
pub struct Keep<'a> {
    pub prepared: &'a Prepared,
    pub chat: &'a str,
    pub annotator: Annotator,
    pub annotator_version: u32,
    pub model: &'a str,
    pub prompt_digest: &'a str,
    pub run_id: Option<&'a str>,
    pub outcome: Result<&'a [Fact], (State, &'a str)>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

impl Store {
    fn member(&self, identity: &Identity, node: &str) -> Result<Identity, AppError> {
        crate::shared::validation::valid_id(node)?;
        if !self
            .nodes(&identity.group_id)
            .iter()
            .any(|known| known == node)
        {
            return Err(AppError::not_found(format!(
                "machine {node:?} is not in this group"
            )));
        }
        Ok(Identity {
            node_id: node.to_owned(),
            ..identity.clone()
        })
    }

    /// What a run over `chats` of the caller's group would read.
    pub async fn annotation_plan(
        &self,
        identity: &Identity,
        chats: &[ChatRef],
        annotator: Annotator,
        version: u32,
        model: &str,
    ) -> Result<Vec<PlanRow>, AppError> {
        for chat in chats {
            self.member(identity, &chat.node_id)?;
        }
        self.history
            .annotation_plan(&identity.group_id, chats, annotator, version, model)
            .await
    }

    /// One chat's dialogue as an annotator reads it, or nothing when the
    /// chat is gone.
    pub async fn annotation_input(
        &self,
        identity: &Identity,
        chat: &ChatRef,
    ) -> Result<Option<Prepared>, AppError> {
        let scope = self.member(identity, &chat.node_id)?;
        let found = self
            .found_chapters(
                identity,
                &Chapters {
                    node_id: chat.node_id.clone(),
                    chat_id: chat.chat_id.clone(),
                },
            )
            .await;
        let (fingerprint, chapters) = match found {
            Ok((_, fingerprint, found)) => (Some(fingerprint), found.chapters),
            Err(error) if error.error.kind == crate::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let Some((stored, rows)) = self
            .history
            .annotation_dialogue(&scope, &chat.chat_id)
            .await?
        else {
            return Ok(None);
        };
        if fingerprint.as_deref() != Some(stored.as_str()) {
            return Err(AppError::conflict(
                "The chat changed while it was being read; it was not sent.",
            ));
        }
        let responses = self.responses;
        let dialogue: Vec<Line> = rows
            .into_iter()
            .filter_map(|row| {
                let by = match (row.role.as_str(), row.origin.as_str()) {
                    ("assistant", _) => Speaker::Agent,
                    ("user", "person") => Speaker::Person,
                    _ => Speaker::Prompt,
                };
                let text = collapse(&responses.text(&row.text));
                (!text.is_empty()).then_some(Line {
                    message_id: row.id,
                    ordinal: row.ordinal,
                    by,
                    text,
                })
            })
            .collect();
        let starts: Vec<i64> = chapters
            .iter()
            .map(|chapter| chapter.first_ordinal)
            .collect();
        let sections = select(&dialogue, &starts, BUDGET);
        Ok(Some(Prepared {
            scope,
            fingerprint: stored,
            sections,
            dialogue,
        }))
    }

    /// Keep one chat's annotation after checking its facts again against
    /// the dialogue it was read from. False when the chat changed or went.
    pub async fn keep_annotation(&self, keep: Keep<'_>) -> Result<bool, AppError> {
        if let Ok(facts) = keep.outcome {
            let problems = check_facts(facts, &keep.prepared.lines(), &|index| {
                format!("facts[{index}]")
            });
            if !problems.is_empty() {
                return Err(AppError::usage(format!(
                    "invalid annotation: {}",
                    problems.join(" ")
                )));
            }
        }
        self.history
            .keep_annotation(
                &keep.prepared.scope,
                KeptAnnotation {
                    chat: keep.chat,
                    annotator: keep.annotator,
                    annotator_version: keep.annotator_version,
                    model: keep.model,
                    fingerprint: &keep.prepared.fingerprint,
                    prompt_digest: keep.prompt_digest,
                    run_id: keep.run_id,
                    outcome: keep.outcome,
                    input_tokens: keep.input_tokens,
                    output_tokens: keep.output_tokens,
                },
            )
            .await
    }

    /// Correct a chat's annotation as the person decided, and answer with
    /// it as it now stands, masked like every read.
    pub async fn correct_annotation(
        &self,
        identity: &Identity,
        input: &Correct,
    ) -> Result<Corrected, AppError> {
        if input.chat_id.is_empty() || input.chat_id.len() > 4096 {
            return Err(AppError::usage("invalid annotation correction"));
        }
        let scope = self.member(identity, &input.node_id)?;
        let revision = self.history.correct_annotation(&scope, input).await?;
        let chat = self
            .chat_annotation(
                identity,
                &ChatRequest {
                    node_id: input.node_id.clone(),
                    chat_id: input.chat_id.clone(),
                },
            )
            .await?;
        Ok(Corrected {
            operation_id: input.operation_id.clone(),
            revision,
            chat,
        })
    }

    /// A chat's latest annotation, masked under the service's policy.
    pub async fn chat_annotation(
        &self,
        identity: &Identity,
        input: &ChatRequest,
    ) -> Result<ChatAnnotation, AppError> {
        let scope = self.member(identity, &input.node_id)?;
        let mut annotation = self
            .history
            .chat_annotation(&scope, &input.chat_id, Annotator::ChatFacets)
            .await?;
        if let Some(annotation) = &mut annotation {
            let responses = self.responses;
            annotation.reason = annotation
                .reason
                .as_deref()
                .map(|text| responses.text(text));
            for fact in &mut annotation.facts {
                fact.statement = responses.text(&fact.statement);
                fact.quote = responses.text(&fact.quote);
                if let crate::shared::protocol::annotations::Claim::Choice { subject, .. } =
                    &mut fact.claim
                {
                    *subject = responses.text(subject);
                }
            }
        }
        Ok(ChatAnnotation {
            chat_id: input.chat_id.clone(),
            annotation,
        })
    }
}
