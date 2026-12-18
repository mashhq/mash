//! Durable paid work precedes canonical reads; only canonical keys select facts.
use super::super::{
    Work, checks,
    execution::{self, Measured},
    input::{Input, Operation},
    lifecycle,
    lifecycle::{Result, scores},
    memory,
    selection::Reading,
    store,
};
use crate::insights::{
    analysis,
    dispatch::{self, Code},
};
use mash_protocol::{
    analytics::{Dataset, SourceQuery},
    insights::reflection::{InterruptedChat, MemoryRows},
};
use serde::Serialize;
use std::{io::Write, path::Path};

pub(super) struct State {
    pub input: Input,
    pub reading: Reading,
    pub first: Option<SourceQuery>,
    pub projected: Option<SourceQuery>,
    store: Option<store::Store>,
    scores: Option<scores::Held>,
    saved_at: String,
}
impl State {
    pub(super) fn open(
        input: Input,
        allowed: &[String],
        reports: Option<&Path>,
        work: &Work<'_>,
    ) -> std::result::Result<Self, Vec<u8>> {
        allowed_nodes(&input, allowed)?;
        Self::opened(input, reports, work).map_err(|error| failure(&error))
    }
    fn opened(mut input: Input, reports: Option<&Path>, work: &Work<'_>) -> Result<Self> {
        let reading = Reading::of(&input, work)?;
        let first = Some(reading.first_source(&input, work)?);
        let projected = Reading::projected_source(&input, work)?;
        let reserved = input.retained_bytes(work)?.saturating_mul(6);
        // Canonical signal queries have independent hard output limits. Admit
        // their concurrent row/decoder buffers before any are read.
        work.allocation(reserved.saturating_add(64 * 1024 * 1024))?;
        let child = lifecycle::remaining(work, reserved)?;
        let store = reports
            .map(|root| store::Store::open(root, input.scope.take(), &child))
            .transpose()?;
        let saved_at = jiff::Timestamp::now().to_string();
        let scores = match &input.operation {
            Operation::Reflection { pushback, .. } => scores::kept(
                store.as_ref(),
                input.nodes.as_ref(),
                &input.period,
                pushback.as_deref(),
                &saved_at,
                &child,
            )?,
            _ => None,
        };
        Ok(Self {
            input,
            reading,
            first,
            projected,
            store,
            scores,
            saved_at,
        })
    }
    pub(super) fn reserved(&self, work: &Work<'_>) -> Result<usize> {
        Ok(size_of::<Self>()
            .saturating_add(self.input.retained_bytes(work)?.saturating_mul(6))
            .saturating_add(
                self.store
                    .as_ref()
                    .map_or(Ok(0), |value| value.retained_bytes(work))?,
            )
            .saturating_add(
                self.scores
                    .as_ref()
                    .map_or(Ok(0), |value| value.retained_bytes(work))?,
            )
            .saturating_add(self.saved_at.capacity())
            .saturating_add(16 * 1024))
    }
    pub(super) fn needs_signals(&self) -> bool {
        !matches!(self.input.operation, Operation::Prompts { .. })
    }
    pub(super) fn facts_only(&self) -> bool {
        matches!(self.input.operation, Operation::Facts { .. })
    }
    pub(super) fn may_cache(&self) -> bool {
        matches!(
            self.input.operation,
            Operation::Facts { .. }
                | Operation::Reflection {
                    writeup: None,
                    pushback: None,
                    ..
                }
        )
    }
    pub(super) fn cached(&self, key: Option<&str>, work: &Work<'_>) -> Result<Option<Vec<u8>>> {
        work.check()?;
        let (Some(store), Some(key), Some(code)) = (&self.store, key, code()) else {
            return Ok(None);
        };
        let held = self
            .input
            .retained_bytes(work)?
            .saturating_mul(4)
            .saturating_add(
                self.scores
                    .as_ref()
                    .map_or(Ok(0), |value| value.retained_bytes(work))?,
            );
        let Some(result) = (lifecycle::Cache {
            store,
            nodes: self.input.nodes.as_ref(),
            period: &self.input.period,
            fingerprint: key,
            code: &code,
        })
        .read(&lifecycle::remaining(work, held)?)?
        else {
            return Ok(None);
        };
        let bytes = execution::response_bytes(&result, work)?;
        let result =
            mash_protocol::insights::analysis_result::Result::ReflectionResult(Box::new(result));
        Ok(Some(
            analysis::output::encode(
                &result,
                &lifecycle::remaining(work, held.saturating_add(bytes))?,
                Code::Deadline,
            )
            .unwrap_or_else(|error| error),
        ))
    }
    pub(super) fn finish(
        self,
        dataset: Dataset,
        memory: Option<MemoryRows>,
        interruptions: Option<Vec<InterruptedChat>>,
        before: Option<&str>,
        after_history: Option<String>,
        work: &Work<'_>,
    ) -> Result<Vec<u8>> {
        let after = identity(after_history, memory.as_ref(), work)?;
        let fingerprint = after.filter(|value| Some(value.as_str()) == before);
        let Input {
            operation,
            period,
            nodes,
            scope,
            claim,
        } = self.input;
        drop(scope);
        drop(claim);
        let mut measured = Measured {
            dataset,
            period,
            nodes,
            store: self.store,
            scores: self.scores,
            settle_incoming: false,
            memory,
            interruptions,
            exclude_subagents: self.reading.exclude_subagents,
            writeup: None,
            fingerprint,
            code: code(),
            saved_at: self.saved_at,
        };
        // Selectors and the body claim have been consumed. They do not coexist
        // with the measured execution's canonical rows and numerical workspace.
        drop(self.reading);
        drop(self.first);
        drop(self.projected);
        match operation {
            Operation::Reflection {
                writeup,
                pushback,
                fingerprint: _,
            } => {
                measured.writeup = writeup;
                measured.settle_incoming = pushback.is_some();
                drop(pushback);
                let result = measured.reflect(work)?;
                let bytes = execution::response_bytes(&result, work)?;
                let result = mash_protocol::insights::analysis_result::Result::ReflectionResult(
                    Box::new(result),
                );
                Ok(analysis::output::encode(
                    &result,
                    &lifecycle::remaining(work, bytes)?,
                    Code::Deadline,
                )
                .unwrap_or_else(|error| error))
            }
            Operation::Prompts { limit, scorer } => {
                let result = measured.prompts(limit, scorer.as_deref(), work)?;
                let mut bytes = size_of_val(&result);
                bytes = bytes.saturating_add(result.candidates.capacity().saturating_mul(
                    size_of::<mash_protocol::insights::reflection::CandidatePrompt>(),
                ));
                for item in &result.candidates {
                    work.check()?;
                    bytes = bytes
                        .saturating_add(item.agent_said.capacity())
                        .saturating_add(item.person_wrote.capacity())
                        .saturating_add(item.input.as_ref().map_or(0, String::capacity))
                        .saturating_add(item.reference.source_id.capacity())
                        .saturating_add(item.reference.chat_id.capacity())
                        .saturating_add(item.reference.message_id.capacity());
                }
                Ok(encoded(&result, &lifecycle::remaining(work, bytes)?))
            }
            Operation::Facts { .. } => Ok(missing()),
        }
    }
}

pub(super) fn allowed_nodes(input: &Input, allowed: &[String]) -> std::result::Result<(), Vec<u8>> {
    if input
        .nodes
        .as_ref()
        .is_some_and(|nodes| nodes.len() > 1024 || nodes.iter().any(|node| !allowed.contains(node)))
    {
        Err(dispatch::failure(
            Code::UnknownSelection,
            "Selected reflection machines are unavailable.",
        ))
    } else {
        Ok(())
    }
}

pub(super) fn missing() -> Vec<u8> {
    br#"{"ok":true,"result":null}"#.to_vec()
}

fn code() -> Option<String> {
    let revision = mash_model::build::revision();
    (revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| format!("rust-reflection-v1:{revision}"))
}
fn encoded(value: &impl Serialize, work: &Work<'_>) -> Vec<u8> {
    #[derive(Serialize)]
    struct Success<'a, T> {
        ok: bool,
        result: &'a T,
    }
    analysis::output::bounded(
        &Success {
            ok: true,
            result: value,
        },
        mash_protocol::shared::client::analytics::RUNTIME_RESPONSE_BYTES,
        work,
        Code::Deadline,
    )
    .unwrap_or_else(|error| error)
}

/// Same BLAKE3 JSON row term as the released caller, including optional reads;
/// no allocation of another serialized copy of the memory's sensitive text.
pub(super) fn identity(
    history: Option<String>,
    memory: Option<&MemoryRows>,
    work: &Work<'_>,
) -> Result<Option<String>> {
    work.check()?;
    let Some(history) = history else {
        return Ok(None);
    };
    let term = match memory {
        None => "-".to_owned(),
        Some(rows) => {
            work.allocation(
                memory::input_bytes(rows, work)?
                    .saturating_add(history.capacity())
                    .saturating_add(1024),
            )?;
            let mut digest = Digest {
                hash: blake3::Hasher::new(),
                work,
            };
            let result = serde_json::to_writer(&mut digest, rows);
            work.check()?;
            result.map_err(|_| {
                super::super::Error::InvalidDataset("invalid reflection memory identity")
            })?;
            digest.hash.finalize().to_hex()[..32].to_owned()
        }
    };
    Ok(Some(format!("{history}:{term}")))
}

pub(in crate::insights::reflection) fn failure(error: &lifecycle::Error) -> Vec<u8> {
    use lifecycle::Error;
    let (code, message) = match error {
        Error::History(super::super::Error::Work(error))
        | Error::Store(store::Error::Work(error))
        | Error::Checks(checks::Error::History(super::super::Error::Work(error))) => {
            return analysis::work_failure(*error, Code::Deadline);
        }
        Error::Checks(checks::Error::InvalidWriteup(message)) => {
            (Code::InvalidWriteup, message.as_str())
        }
        Error::ReportsUnavailable => (
            Code::ReportsUnavailable,
            "Saved report storage is not configured.",
        ),
        Error::Store(store::Error::ReflectionLimit(message)) => (Code::ReflectionLimit, *message),
        Error::Store(store::Error::LockTimeout) => {
            (Code::ReportsBusy, "Reflection storage is busy.")
        }
        Error::Store(_) => (
            Code::InvalidReflection,
            "Saved reflection storage is unavailable or invalid.",
        ),
        _ => (
            Code::InvalidDataset,
            "Canonical reflection history is invalid.",
        ),
    };
    dispatch::failure(code, message)
}

struct Digest<'a, 'b> {
    hash: blake3::Hasher,
    work: &'a Work<'b>,
}
impl Write for Digest<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        for chunk in bytes.chunks(4096) {
            self.work
                .check()
                .map_err(|_| std::io::Error::other("reflection identity interrupted"))?;
            self.hash.update(chunk);
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
