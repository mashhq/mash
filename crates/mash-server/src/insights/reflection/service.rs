//! Authenticated request orchestration; uploads describe selections, never facts.
mod canonical;
mod paid;
mod state;
pub(super) use state::failure;
#[cfg(test)]
mod tests;
use super::{Work, input::Input, reads::Reader};
use crate::insights::{analysis, budget, dispatch};
use crate::{ApiError, App, Identity, usage::Asking, window::Client};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};
use tokio::sync::OwnedSemaphorePermit;

pub(in crate::insights) struct Request<'a> {
    pub app: &'a App,
    pub identity: &'a Identity,
    pub client: Option<&'a Client>,
    pub asking: Asking,
    /// Existing configured reports root, before the authenticated group hash.
    pub reports: Option<&'a Path>,
    pub deadline: Instant,
    pub cancelled: Arc<AtomicBool>,
}
impl Request<'_> {
    fn reader<'a>(&'a self, state: &'a state::State) -> Reader<'a> {
        Reader {
            app: self.app,
            identity: self.identity,
            client: self.client,
            asking: self.asking.clone(),
            nodes: state.input.nodes.clone(),
            period: &state.input.period.original,
            deadline: self.deadline,
        }
    }
    /// The caller already owns global admission. Blocking work keeps it even
    /// when this future is cancelled, and every I/O shares the same deadline.
    pub(in crate::insights) async fn run(
        self,
        input: Input,
        permit: OwnedSemaphorePermit,
    ) -> Result<Vec<u8>, ApiError> {
        let remaining = self.remaining();
        match tokio::time::timeout(remaining, Box::pin(self.execute(input, permit))).await {
            Ok(result) => result,
            Err(_) => Ok(dispatch::deadline()),
        }
    }
    #[expect(
        clippy::too_many_lines,
        reason = "one request keeps its explicit admission across awaited and blocking stages"
    )]
    async fn execute(
        self,
        mut input: Input,
        mut permit: OwnedSemaphorePermit,
    ) -> Result<Vec<u8>, ApiError> {
        let allowed = crate::analytics::nodes(self.app, self.identity);
        if let Some(error) = paid::current(&self, &mut input, &allowed).await? {
            return Ok(error);
        }
        let reports = self.reports.map(|root| {
            root.join(
                blake3::hash(self.identity.group_id.as_bytes())
                    .to_hex()
                    .as_str(),
            )
        });
        let signal = self.cancelled.clone();
        let deadline = self.deadline;
        let opened = dispatch::task(permit, self.remaining(), move || {
            state::State::open(
                input,
                &allowed,
                reports.as_deref(),
                &Work {
                    deadline,
                    cancelled: &signal,
                    max_bytes: budget::DECODED_BYTES,
                },
            )
        })
        .await?;
        let Some((opened, returned)) = opened else {
            return Ok(dispatch::deadline());
        };
        permit = returned;
        let mut state = match opened {
            Ok(value) => value,
            Err(error) => return Ok(error),
        };
        let before = if state.needs_signals() {
            let Some((before, returned)) = self.identity(&state, permit).await? else {
                return Ok(dispatch::deadline());
            };
            permit = returned;
            match before {
                Ok(value) => value,
                Err(error) => return Ok(error),
            }
        } else {
            None
        };
        // Facts requests and ordinary reads may reuse only a service-computed
        // identity. An uploaded cache key never chooses a file or a hit.
        if state.may_cache() {
            let signal = self.cancelled.clone();
            let key = before.clone();
            let cached = dispatch::task(permit, self.remaining(), move || {
                let work = Work {
                    deadline,
                    cancelled: &signal,
                    max_bytes: budget::DECODED_BYTES,
                };
                let hit = state
                    .cached(key.as_deref(), &work)
                    .map_err(|error| state::failure(&error));
                (state, hit)
            })
            .await?;
            let Some(((returned_state, cached), returned)) = cached else {
                return Ok(dispatch::deadline());
            };
            state = returned_state;
            permit = returned;
            let cached = match cached {
                Ok(value) => value,
                Err(error) => return Ok(error),
            };
            if let Some(cached) = cached {
                let Some((current, _returned)) = self.identity(&state, permit).await? else {
                    return Ok(dispatch::deadline());
                };
                let current = match current {
                    Ok(value) => value,
                    Err(error) => return Ok(error),
                };
                if current == before {
                    return Ok(cached);
                }
                return Ok(dispatch::failure(
                    dispatch::Code::SourceChanged,
                    "History changed during reflection. Run it again for current results.",
                ));
            }
            if state.facts_only() {
                return Ok(state::missing());
            }
        }
        let Some((canonical, returned)) = canonical::read(&self, state, permit).await? else {
            return Ok(dispatch::deadline());
        };
        permit = returned;
        let (state, canonical) = match canonical {
            Ok(data) => data,
            Err(error) => return Ok(error),
        };
        let (memory, interruptions, after) = if state.needs_signals() {
            let reader = self.reader(&state);
            let (memory, interruptions, after) = tokio::join!(
                reader.memory(state.reading.memory.clone()),
                reader.interruptions(Some(state.reading.period.clone())),
                reader.fingerprint(state.reading.period.clone()),
            );
            let interruptions = match interruptions {
                Ok(value) => value,
                Err(error) => return Ok(analysis::source_failure(&error)),
            };
            (memory, interruptions, after)
        } else {
            (None, None, None)
        };
        let signal = self.cancelled.clone();
        let finished = dispatch::task(permit, self.remaining(), move || {
            let work = Work {
                deadline,
                cancelled: &signal,
                max_bytes: budget::DECODED_BYTES,
            };
            state
                .finish(
                    canonical,
                    memory,
                    interruptions,
                    before.as_deref(),
                    after,
                    &work,
                )
                .unwrap_or_else(|error| state::failure(&error))
        })
        .await?;
        Ok(finished.map_or_else(dispatch::deadline, |(answer, _permit)| answer))
    }
    fn remaining(&self) -> std::time::Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }
    async fn identity(
        &self,
        state: &state::State,
        permit: OwnedSemaphorePermit,
    ) -> Result<Option<(Result<Option<String>, Vec<u8>>, OwnedSemaphorePermit)>, ApiError> {
        let reader = self.reader(state);
        let (history, memory) = tokio::join!(
            reader.fingerprint(state.reading.period.clone()),
            reader.memory(state.reading.memory.clone()),
        );
        // Bounded rows were read by the authenticated service. This hash is
        // small CPU work, but serializing their text must remain off async I/O.
        let signal = self.cancelled.clone();
        let deadline = self.deadline;
        dispatch::task(permit, self.remaining(), move || {
            state::identity(
                history,
                memory.as_ref(),
                &Work {
                    deadline,
                    cancelled: &signal,
                    max_bytes: budget::DECODED_BYTES,
                },
            )
            .map_err(|error| state::failure(&error))
        })
        .await
    }
}
