//! How far an index pass has got through one agent's sources, and how long
//! the rest should take at the rate seen so far. The first index after an
//! upgrade that changes how history is read reads every source again, which
//! can take as long as the first index did; this is what it reports.
use crate::progress::{self, Estimate, EtaScope, Event, IndexSummary, Phase};
use std::time::{Duration, Instant};

/// At most this often a report between the first and the last.
const EVERY: Duration = Duration::from_secs(1);

pub(super) struct Sources {
    started: Instant,
    total: u64,
    done: u64,
    estimate: Estimate,
    reported: Option<Instant>,
}

impl Sources {
    /// One agent's `total` discovered sources, none read yet. Reports it.
    pub(super) fn start(started: Instant, total: u64) -> Self {
        let mut sources = Self {
            started,
            total,
            done: 0,
            estimate: Estimate::new(),
            reported: None,
        };
        let eta = sources.observe();
        sources.emit(eta);
        sources
    }

    /// One more source read, uploaded or found unchanged.
    pub(super) fn advance(&mut self) {
        self.done = self.done.saturating_add(1).min(self.total);
        let last = self.done == self.total;
        let due = self
            .reported
            .is_none_or(|reported| reported.elapsed() >= EVERY);
        // Every source feeds the rate; only some are reported.
        let eta = self.observe();
        if last || due {
            self.emit(eta);
        }
    }

    fn observe(&mut self) -> Option<u64> {
        let elapsed = progress::milliseconds(self.started);
        self.estimate.observe(self.done, self.total, elapsed)
    }

    fn emit(&mut self, eta: Option<u64>) {
        self.reported = Some(Instant::now());
        progress::emit(&self.event(eta));
    }

    pub(super) fn event(&self, eta: Option<u64>) -> Event {
        let summary = IndexSummary {
            scanned_files: self.total,
            processed_files: self.done,
            ..IndexSummary::default()
        };
        Event::files(
            Phase::Indexing,
            &summary,
            progress::milliseconds(self.started),
            eta,
            EtaScope::ProviderIngestion,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_progress_counts_against_the_discovered_total_and_finishes_at_zero() {
        let started = Instant::now();
        let mut sources = Sources::start(started, 3);
        assert_eq!(sources.event(None).processed_files, Some(0));
        assert_eq!(sources.event(None).scanned_files, Some(3));
        for _ in 0..5 {
            sources.advance();
        }
        // Never more than the total, and nothing left to wait for.
        let eta = sources.estimate.observe(3, 3, 0);
        let event = sources.event(eta);
        assert_eq!(event.processed_files, Some(3));
        assert_eq!(event.eta_seconds, Some(0));
        assert!(matches!(event.eta_scope, EtaScope::ProviderIngestion));
        let shown = progress::display(&event);
        assert!(shown.contains("indexing · 3/3 files"), "{shown}");
    }
}
