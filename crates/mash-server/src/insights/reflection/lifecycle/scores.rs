//! Paid scores are durably kept before canonical work; plain reads never prune.
mod bounds;
mod joined;
#[cfg(test)]
mod tests;

use super::super::{
    Work, friction,
    period::Resolved,
    store::{self, Error, SavedScores, Store},
};
pub(in super::super) use joined::join;
use mash_protocol::insights::reflection::Pushback;

pub(in super::super) struct Held {
    pub pushback: Pushback,
    pub digest: Option<String>,
}
impl Held {
    /// Includes this header and actual capacities; no borrowed caller inputs.
    pub fn retained_bytes(&self, work: &Work<'_>) -> store::Result<usize> {
        let mut size = super::super::context_size::Size::new(size_of::<Self>(), work)?;
        size.add(friction::input_bytes(&self.pushback, work)? - size_of::<Pushback>())?;
        size.optional(self.digest.as_ref())?;
        Ok(size.bytes)
    }
}

/// Completes persistence before returning; has no canonical-history dependency.
/// The caller reserves unrelated live inputs outside this operation's Work.
pub(in super::super) fn kept(
    store: Option<&Store>,
    nodes: Option<&Vec<String>>,
    period: &Resolved,
    incoming: Option<&Pushback>,
    saved_at: &String,
    work: &Work<'_>,
) -> store::Result<Option<Held>> {
    let base = bounds::base(store, nodes, period, saved_at, work)?;
    let incoming_bytes = incoming
        .map(|value| friction::input_bytes(value, work))
        .transpose()?
        .unwrap_or(0);
    let read_work = bounds::remaining(work, bounds::add(base, incoming_bytes)?)?;
    let Some(store) = store else {
        return incoming
            .map(|value| -> store::Result<_> {
                Ok(Held {
                    pushback: join(None, value, &bounds::remaining(work, base)?)?,
                    digest: None,
                })
            })
            .transpose();
    };
    let earlier = match store.scores(nodes.map(Vec::as_slice), period, &read_work) {
        Err(Error::InvalidReflection(_)) if incoming.is_some() => None,
        other => other?,
    };
    let Some(incoming) = incoming else {
        return Ok(earlier.map(|value| Held {
            pushback: value.pushback,
            digest: Some(value.digest),
        }));
    };
    let earlier_bytes = earlier
        .as_ref()
        .map(|value| value.retained_bytes(work))
        .transpose()?
        .unwrap_or(0);
    // join counts both borrowed Pushbacks itself; reserve other inputs only.
    let mut extra = base;
    if let Some(value) = &earlier {
        extra = bounds::add(
            extra,
            earlier_bytes - friction::input_bytes(&value.pushback, work)?,
        )?;
    }
    let joining = bounds::remaining(work, extra)?;
    let joined = join(
        earlier.as_ref().map(|value| &value.pushback),
        incoming,
        &joining,
    )?;
    drop(earlier);
    let save_work = bounds::remaining(work, bounds::add(base, incoming_bytes)?)?;
    Ok(Some(persist(
        store, nodes, period, joined, saved_at, &save_work,
    )?))
}

/// Only after incoming scores were kept and canonical history was verified.
/// Pure reads must never call this transition.
#[expect(
    clippy::float_cmp,
    reason = "Python compares copied paid probabilities exactly before rewriting the file"
)]
pub(in super::super) fn settle_incoming(
    store: &Store,
    nodes: Option<&Vec<String>>,
    period: &Resolved,
    mut held: Held,
    found: &friction::Found<'_, '_>,
    saved_at: &String,
    work: &Work<'_>,
) -> store::Result<Held> {
    // Found's actual ancestor counter already admits its borrowed period.
    let base = bounds::storage(Some(store), nodes, saved_at, work)?;
    // standing already counts borrowed History, Core, Found and Pushback.
    let digest_bytes = held.digest.as_ref().map_or(0, String::capacity);
    let standing_work = bounds::remaining(
        work,
        bounds::add(
            base,
            size_of::<Held>() - size_of::<Pushback>() + digest_bytes,
        )?,
    )?;
    let left = friction::standing(found, &held.pushback, &standing_work)?;
    let mut unchanged = left.len() == held.pushback.scores.len();
    for (a, b) in left.iter().zip(&held.pushback.scores) {
        work.check()?;
        unchanged &= a.reference == b.reference && a.score == b.score && a.input == b.input;
    }
    if unchanged {
        return Ok(held);
    }
    held.pushback.scores = left;
    let ancestors = bounds::add(found.ancestors(work)?, found.retained_bytes(work)?)?;
    let saved_work = bounds::remaining(work, bounds::add(base, ancestors)?)?;
    // The superseded digest is no longer needed while saving the new envelope.
    drop(held.digest);
    persist(store, nodes, period, held.pushback, saved_at, &saved_work)
}

fn persist(
    store: &Store,
    nodes: Option<&Vec<String>>,
    period: &Resolved,
    pushback: Pushback,
    saved_at: &String,
    work: &Work<'_>,
) -> store::Result<Held> {
    let estimate = bounds::envelope(nodes, period, &pushback, saved_at, work)?;
    work.allocation(estimate)?;
    let saved = SavedScores {
        format_version: 1,
        nodes: nodes.cloned(),
        period: period.original.clone(),
        saved_at: saved_at.clone(),
        pushback,
    };
    let retained = saved.retained_bytes(work)?;
    let save_work = bounds::remaining(work, retained)?;
    let digest = store.save_scores(&saved, &save_work)?;
    Ok(Held {
        pushback: saved.pushback,
        digest: Some(digest),
    })
}
