//! Re-read the released source projection and verify its complete typed claim.
use super::{Request, state::State};
use crate::insights::reflection::Work;
use crate::{
    ApiError,
    insights::{analysis, budget, dispatch, source},
};
use mash_protocol::analytics::Dataset;
use tokio::sync::OwnedSemaphorePermit;

type Attempt = Result<(State, Dataset), Vec<u8>>;
pub(super) async fn read(
    request: &Request<'_>,
    mut state: State,
    mut permit: OwnedSemaphorePermit,
) -> Result<Option<(Attempt, OwnedSemaphorePermit)>, ApiError> {
    let mut query = state.first.take();
    let mut projected = state.projected.take();
    while let Some(selected) = query.take() {
        let mut data = match source::read(
            request.app,
            request.identity,
            request.client,
            request.asking.clone(),
            &selected,
        )
        .await
        {
            Ok(data) => data,
            Err(error) => return Ok(Some((Err(analysis::source_failure(&error)), permit))),
        };
        let deadline = request.deadline;
        let signal = request.cancelled.clone();
        let checked = dispatch::task(permit, request.remaining(), move || {
            let work = Work {
                deadline,
                cancelled: &signal,
                max_bytes: budget::DECODED_BYTES,
            };
            let checked = state
                .reserved(&work)
                .map_err(|error| {
                    source::Failure::Work(match error {
                        super::super::lifecycle::Error::History(super::super::Error::Work(
                            error,
                        ))
                        | super::super::lifecycle::Error::Store(
                            super::super::store::Error::Work(error),
                        ) => error,
                        _ => analysis::topics::Error::Budget,
                    })
                })
                .and_then(|held| {
                    let child = Work {
                        max_bytes: work.max_bytes.saturating_sub(held),
                        ..work
                    };
                    state
                        .input
                        .claim
                        .as_ref()
                        .map_or(Ok(true), |claim| claim.matches(&mut data, &child))
                });
            (state, data, checked)
        })
        .await?;
        let Some(((returned_state, data, checked), returned)) = checked else {
            return Ok(None);
        };
        state = returned_state;
        permit = returned;
        match checked {
            Ok(true) => return Ok(Some((Ok((state, data)), permit))),
            Ok(false) => query = projected.take(),
            Err(source::Failure::Changed) => {
                return Ok(Some((
                    Err(dispatch::failure(
                        dispatch::Code::SourceChanged,
                        "History changed before reflection. Run it again for current results.",
                    )),
                    permit,
                )));
            }
            Err(source::Failure::Work(error)) => {
                return Ok(Some((
                    Err(analysis::work_failure(error, dispatch::Code::Deadline)),
                    permit,
                )));
            }
        }
    }
    Ok(Some((
        Err(dispatch::failure(
            dispatch::Code::InvalidDataset,
            "Reflection dataset does not match canonical history.",
        )),
        permit,
    )))
}
