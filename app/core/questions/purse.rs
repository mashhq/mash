//! The spending limit model work runs under: tokens are reserved before
//! each request, at its largest (input plus the reply's cap), and the
//! request is not sent when the reservation would pass the ceiling. The
//! service's reported use replaces the reservation once it answers. A
//! budget is split into phases so testing cannot starve reading. Work run
//! on its estimate rather than an approved budget is also capped: a
//! request is admitted only while what was spent, its own likely use and
//! what the answer likely needs stay within the estimate plus the margin.
use super::answer::Spend;
use crate::model::{Written, spend::Spent};

pub(super) use crate::model::spend::CHARACTERS_PER_TOKEN;

/// Tokens a request of `characters` input with a reply cap of `reply`
/// would take at most.
pub(super) fn tokens(characters: usize, reply: u32) -> u64 {
    characters as u64 / CHARACTERS_PER_TOKEN + u64::from(reply)
}

/// One phase's share of a ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Test,
    Read,
    Reduce,
}

impl Phase {
    /// Per cent of the ceiling: relevance tests 20, reading 65, the
    /// reduce 15.
    const fn share(self) -> u64 {
        match self {
            Self::Test => 20,
            Self::Read => 65,
            Self::Reduce => 15,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Purse {
    /// The ceiling, in tokens; none spends nothing on models.
    ceiling: u64,
    /// Whether phases have shares of their own.
    phased: bool,
    spent: [u64; 3],
    /// The model's reported use, summed.
    pub(super) spend: Spend,
    /// What the service reported each request spent, charges included.
    pub(super) charged: Spent,
    /// The likely estimate plus the margin, and the reduce's likely share
    /// of it, held back from the steps before it.
    cap: Option<u64>,
    held: u64,
}

impl Purse {
    /// A purse for work priced in full beforehand.
    pub(super) fn priced(ceiling: u64) -> Self {
        Self {
            ceiling,
            ..Self::default()
        }
    }

    /// A purse for an approved chapter search, split into phases.
    pub(super) fn phased(ceiling: u64) -> Self {
        Self {
            ceiling,
            phased: true,
            ..Self::default()
        }
    }

    /// This purse, also capped at `cap` with `held` kept for the reduce.
    pub(super) const fn capped(mut self, cap: u64, held: u64) -> Self {
        self.cap = Some(cap);
        self.held = held;
        self
    }

    /// Whether a request likely to use `likely` tokens may be sent: what
    /// was spent, it, and unless it is the reduce what the reduce likely
    /// needs, within the cap. One that may not marks the spend as stopped
    /// at its estimate.
    pub(super) fn admits(&mut self, likely: u64, reduce: bool) -> bool {
        let Some(cap) = self.cap else {
            return true;
        };
        let spent = self.spend.input_tokens + self.spend.output_tokens;
        let held = if reduce { 0 } else { self.held };
        let fits = spent + likely + held <= cap;
        self.spend.over_estimate |= !fits;
        fits
    }

    const fn index(phase: Phase) -> usize {
        match phase {
            Phase::Test => 0,
            Phase::Read => 1,
            Phase::Reduce => 2,
        }
    }

    fn limit(&self, phase: Phase) -> u64 {
        if self.phased {
            self.ceiling * phase.share() / 100
        } else {
            self.ceiling
        }
    }

    fn used(&self, phase: Phase) -> u64 {
        if self.phased {
            self.spent[Self::index(phase)]
        } else {
            self.spent.iter().sum()
        }
    }

    /// Whether a request of at most `tokens` fits; when it does, it is
    /// reserved until [`Purse::settle`].
    pub(super) fn reserve(&mut self, phase: Phase, tokens: u64) -> bool {
        if !crate::model::spend::fits(Some(self.limit(phase)), self.used(phase), 0, tokens) {
            return false;
        }
        self.spent[Self::index(phase)] += tokens;
        true
    }

    /// Replace a reservation with what the service reported, or keep it
    /// whole when the service reported nothing.
    pub(super) fn settle(
        &mut self,
        phase: Phase,
        reserved: u64,
        input: Option<u64>,
        output: Option<u64>,
        requests: u32,
    ) {
        let used = match (input, output) {
            (None, None) => reserved,
            (input, output) => input.unwrap_or(0) + output.unwrap_or(0),
        };
        let slot = &mut self.spent[Self::index(phase)];
        *slot = slot.saturating_sub(reserved) + used.min(reserved);
        self.spend.input_tokens += input.unwrap_or(0);
        self.spend.output_tokens += output.unwrap_or(0);
        self.spend.requests += requests;
    }

    /// Settle a reservation with an exchange's reported use, keeping what
    /// the service charged.
    pub(super) fn settle_written<T>(&mut self, phase: Phase, reserved: u64, written: &Written<T>) {
        self.settle(
            phase,
            reserved,
            written.input_tokens,
            written.output_tokens,
            written.requests,
        );
        self.charged.add(Spent::of_all(&written.used));
    }

    /// Whether the phase has room for one more request of `tokens`.
    pub(super) fn has_room(&self, phase: Phase, tokens: u64) -> bool {
        self.used(phase) + tokens <= self.limit(phase)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_reserved_before_it_is_sent_and_phases_keep_their_shares() {
        let mut purse = Purse::phased(10_000);
        assert!(purse.reserve(Phase::Test, 1_500));
        assert!(
            !purse.reserve(Phase::Test, 600),
            "tests have 2,000 of 10,000"
        );
        assert!(purse.reserve(Phase::Read, 6_000));
        purse.settle(Phase::Read, 6_000, Some(3_000), Some(500), 1);
        assert!(purse.has_room(Phase::Read, 3_000));
        assert!(!purse.has_room(Phase::Read, 3_100));
        assert_eq!(purse.spend.requests, 1);
        // A service that reports more than reserved is held to the
        // reservation for the ceiling, and its report kept in the spend.
        let mut purse = Purse::priced(1_000);
        assert!(purse.reserve(Phase::Reduce, 800));
        purse.settle(Phase::Reduce, 800, Some(900), Some(100), 1);
        assert!(!purse.has_room(Phase::Read, 300));
        assert_eq!(purse.spend.input_tokens, 900);
    }

    #[test]
    fn work_on_its_estimate_stops_at_the_margin_keeping_room_for_the_answer() {
        let mut purse = Purse::priced(100_000).capped(12_000, 3_000);
        assert!(purse.admits(4_000, false));
        purse.settle(Phase::Read, 8_000, Some(4_500), Some(1_500), 1);
        // 6,000 spent: another 4,000 would leave no room for the answer.
        assert!(!purse.admits(4_000, false));
        assert!(purse.spend.over_estimate);
        // The answer itself still fits.
        assert!(purse.admits(3_000, true));
        assert!(!purse.admits(6_500, true));
        // Without a cap, an approved budget is the only limit.
        let mut approved = Purse::phased(10_000);
        assert!(approved.admits(1_000_000, false));
        assert!(!approved.spend.over_estimate);
    }
}
