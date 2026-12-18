//! A late scoring response cannot restore IDs removed by canonical forget.
use super::{Request, Work, state};
use crate::{
    ApiError,
    insights::{
        budget,
        reflection::input::{Input, Operation},
    },
};

/// execute retains its original admission slot across this read and the later
/// blocking save. If forget commits after this check, its cleanup drains that
/// writer; a request admitted after cleanup sees the committed tombstones.
pub(super) async fn current(
    request: &Request<'_>,
    input: &mut Input,
    allowed: &[String],
) -> Result<Option<Vec<u8>>, ApiError> {
    if let Err(error) = state::allowed_nodes(input, allowed) {
        return Ok(Some(error));
    }
    let Operation::Reflection {
        pushback: Some(incoming),
        ..
    } = &input.operation
    else {
        return Ok(None);
    };
    if request.reports.is_none() || incoming.scores.is_empty() {
        return Ok(None);
    }
    let work = Work {
        deadline: request.deadline,
        cancelled: &request.cancelled,
        max_bytes: budget::DECODED_BYTES,
    };
    // Reuse the opening phase's existing input reservation. Its independent
    // 64MiB read allowance also bounds the at-most12000 borrowed ID slots,
    // SQLx array/result scratch and returned numeric positions here. No input
    // strings are cloned and no history text is returned by this lookup.
    let admitted = input.retained_bytes(&work).and_then(|held| {
        work.allocation(held.saturating_mul(6).saturating_add(64 * 1024 * 1024))?;
        Ok(())
    });
    if let Err(error) = admitted {
        return Ok(Some(state::failure(&error.into())));
    }
    let ids: Vec<_> = incoming
        .scores
        .iter()
        .map(|score| score.reference.chat_id.as_str())
        .collect();
    let positions = request
        .app
        .store
        .history()
        .forgotten_chat_positions(request.identity, &ids)
        .await?;
    drop(ids);
    let Operation::Reflection {
        pushback: Some(incoming),
        ..
    } = &mut input.operation
    else {
        return Ok(None);
    };
    let mut positions = positions.into_iter().peekable();
    let mut position = 0;
    incoming.scores.retain(|_| {
        let forgotten = positions.peek() == Some(&position);
        if forgotten {
            positions.next();
        }
        position += 1;
        !forgotten
    });
    // Token cost and all unrelated paid entries retain their original values;
    // persistence still precedes later source-claim validation.
    Ok(None)
}
