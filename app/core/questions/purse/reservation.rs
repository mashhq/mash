//! Admission against the question's existing likely estimate. The model's
//! Meter independently reserves each request's worst case. This hold spans
//! the exchange, so simultaneous requests cannot each spend the same room.
use crate::model::spend::Spent;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Debug, Default)]
pub(super) struct Estimate {
    pub cap: Option<u64>,
    pub reduce: u64,
    pub tally: Mutex<Tally>,
}

#[derive(Debug, Default)]
pub(super) struct Tally {
    held: u64,
    over: bool,
}

#[must_use]
pub(in crate::core::questions) struct Reservation {
    estimate: Arc<Estimate>,
    held: u64,
}

impl Estimate {
    fn tally(&self) -> MutexGuard<'_, Tally> {
        self.tally
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn over(&self) -> bool {
        self.tally().over
    }

    pub fn reserve(
        self: &Arc<Self>,
        likely: u64,
        reduce: bool,
        spent: impl FnOnce() -> Spent,
    ) -> Option<Reservation> {
        let mut tally = self.tally();
        // Lock before reading settled use: another exchange cannot release
        // its likely hold between that reading and this admission. Settlement
        // precedes releasing its hold, so the overlap is conservative.
        if let Some(cap) = self.cap {
            let spent = spent();
            let needed = spent
                .input_tokens
                .saturating_add(spent.output_tokens)
                .saturating_add(tally.held)
                .saturating_add(likely)
                .saturating_add(if reduce { 0 } else { self.reduce });
            if (!reduce && tally.over) || needed > cap {
                tally.over = true;
                return None;
            }
        }
        let held = if self.cap.is_some() { likely } else { 0 };
        tally.held = tally.held.saturating_add(held);
        Some(Reservation {
            estimate: Arc::clone(self),
            held,
        })
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut tally = self.estimate.tally();
        tally.held = tally.held.saturating_sub(self.held);
    }
}
