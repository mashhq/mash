//! Written documents re-read authorized history and signals before using saved prose.
pub(in crate::insights) mod input;
pub(in crate::insights) mod native;
pub(in crate::insights) mod scoring;
mod state;
pub(in crate::insights) mod writer;

use super::{Work, reads::Reader};
use crate::insights::{analysis, budget, dispatch, source};
use crate::{ApiError, App, Identity, usage::Asking, window::Client};
use mash_protocol::analytics::Dataset;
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
    pub reports: Option<&'a Path>,
    pub deadline: Instant,
    pub cancelled: Arc<AtomicBool>,
}

impl Request<'_> {
    pub(in crate::insights) async fn run(
        self,
        input: input::Input,
        permit: OwnedSemaphorePermit,
    ) -> Result<Vec<u8>, ApiError> {
        match tokio::time::timeout(self.remaining(), Box::pin(self.execute(input, permit))).await {
            Ok(result) => result,
            Err(_) => Ok(dispatch::deadline()),
        }
    }
    fn remaining(&self) -> std::time::Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }
    fn reader<'a>(&'a self, state: &'a state::State) -> Reader<'a> {
        Reader {
            app: self.app,
            identity: self.identity,
            client: self.client,
            asking: self.asking.clone(),
            nodes: state.input.definition.scope.nodes.clone(),
            period: &state.input.period.original,
            deadline: self.deadline,
        }
    }
    #[expect(
        clippy::too_many_lines,
        reason = "one authenticated request retains admission across canonical reads and durable section work"
    )]
    async fn execute(
        &self,
        input: input::Input,
        mut permit: OwnedSemaphorePermit,
    ) -> Result<Vec<u8>, ApiError> {
        let lookup = matches!(input.operation, input::Operation::Lookup(_));
        if !lookup && self.reports.is_none() {
            return Ok(dispatch::failure(
                dispatch::Code::ReportsUnavailable,
                "Saved report storage is not configured.",
            ));
        }
        let allowed = crate::analytics::nodes(self.app, self.identity);
        if input
            .definition
            .scope
            .nodes
            .as_ref()
            .is_some_and(|nodes| nodes.iter().any(|node| !allowed.contains(node)))
        {
            return Ok(dispatch::failure(
                dispatch::Code::UnknownSelection,
                "Selected report machines are unavailable.",
            ));
        }
        let directory = self.reports.filter(|_| !lookup).map(|reports| {
            reports.join(
                blake3::hash(self.identity.group_id.as_bytes())
                    .to_hex()
                    .as_str(),
            )
        });
        let deadline = self.deadline;
        let signal = self.cancelled.clone();
        let Some((opened, returned)) = dispatch::task(permit, self.remaining(), move || {
            state::State::open(
                input,
                directory,
                &Work {
                    deadline,
                    cancelled: &signal,
                    max_bytes: budget::DECODED_BYTES,
                },
            )
        })
        .await?
        else {
            return Ok(dispatch::deadline());
        };
        permit = returned;
        let mut state = match opened {
            Ok(state) => state,
            Err(error) => return Ok(error),
        };
        let mut query = state.first.take();
        let mut fallback = state.projected.take();
        let mut selected: Option<Dataset> = None;
        while let Some(querying) = query.take() {
            let mut data = match source::read(
                self.app,
                self.identity,
                self.client,
                self.asking.clone(),
                &querying,
            )
            .await
            {
                Ok(data) => data,
                Err(error) => return Ok(analysis::source_failure(&error)),
            };
            let signal = self.cancelled.clone();
            let Some(((returned_state, data, matched), returned)) =
                dispatch::task(permit, self.remaining(), move || {
                    let work = Work {
                        deadline,
                        cancelled: &signal,
                        max_bytes: budget::DECODED_BYTES,
                    };
                    let matched = state.matches(&mut data, &work);
                    (state, data, matched)
                })
                .await?
            else {
                return Ok(dispatch::deadline());
            };
            state = returned_state;
            permit = returned;
            match matched {
                Ok(true) => {
                    selected = Some(data);
                    break;
                }
                Ok(false) => query = fallback.take(),
                Err(error) => return Ok(error),
            }
        }
        let Some(data) = selected else {
            return Ok(dispatch::failure(
                dispatch::Code::InvalidDataset,
                "Report dataset does not match canonical history.",
            ));
        };
        let (memory, interruptions) = if let Some(reading) = &state.reading {
            let reader = self.reader(&state);
            tokio::join!(reader.memory(reading.memory.clone()), async {
                if state.needs_interruptions() {
                    reader.interruptions(Some(reading.period.clone())).await
                } else {
                    Ok(None)
                }
            })
        } else {
            (None, Ok(None))
        };
        let interruptions = match interruptions {
            Ok(rows) => rows,
            Err(error) => return Ok(analysis::source_failure(&error)),
        };
        let nodes = state.input.definition.scope.nodes.clone();
        let revision = data.source_revision.clone();
        if !lookup
            && let Err(error) =
                source::current(self.app, self.identity, nodes.clone(), &revision).await
        {
            return Ok(analysis::source_failure(&error));
        }
        let signal = self.cancelled.clone();
        let Some((answer, _permit)) = dispatch::task(permit, self.remaining(), move || {
            state.finish(
                data,
                memory,
                interruptions,
                &Work {
                    deadline,
                    cancelled: &signal,
                    max_bytes: budget::DECODED_BYTES,
                },
            )
        })
        .await?
        else {
            return Ok(dispatch::deadline());
        };
        if lookup
            && answer.is_ok()
            && let Err(error) = source::current(self.app, self.identity, nodes, &revision).await
        {
            return Ok(analysis::source_failure(&error));
        }
        Ok(answer.unwrap_or_else(|error| error))
    }
}
