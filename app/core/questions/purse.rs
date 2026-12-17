//! The spending limit a question's model work runs under, held by the same
//! meters every piece of Mash's model work uses (`model::spend::Meter`):
//! each request's worst case (its input and its whole reply allowance) is
//! held before it is sent, nothing is sent that could pass the ceiling,
//! and the service's reported use replaces the hold once it answers. A
//! budget is split into phases, each its own meter, so testing cannot
//! starve reading. Work run on its estimate rather than an approved budget
//! is also capped: a request is admitted only while what was spent, its
//! own likely use and what the answer likely needs stay within the
//! estimate plus the margin.
use crate::model::Failed;
use crate::model::spend::{Limit, Meter, Spent, Worst};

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

    const fn index(self) -> usize {
        match self {
            Self::Test => 0,
            Self::Read => 1,
            Self::Reduce => 2,
        }
    }
}

#[derive(Debug)]
pub(super) struct Purse {
    /// One meter for the whole ceiling, or one for each phase's share.
    meters: Vec<Meter>,
    /// The likely estimate plus the margin, and the reduce's likely share
    /// of it, held back from the steps before it.
    cap: Option<u64>,
    held: u64,
    /// Whether the work stopped at its estimate plus the margin.
    pub(super) over_estimate: bool,
}

impl Default for Purse {
    /// A purse that spends nothing on models.
    fn default() -> Self {
        Self::priced(0)
    }
}

fn tokens_meter(limit: u64) -> Meter {
    Meter::new(None, vec![Limit::Tokens(limit)])
}

impl Purse {
    /// A purse for work priced in full beforehand.
    pub(super) fn priced(ceiling: u64) -> Self {
        Self {
            meters: vec![tokens_meter(ceiling)],
            cap: None,
            held: 0,
            over_estimate: false,
        }
    }

    /// A purse for an approved chapter search, split into phases.
    pub(super) fn phased(ceiling: u64) -> Self {
        Self {
            meters: [Phase::Test, Phase::Read, Phase::Reduce]
                .map(|phase| tokens_meter(ceiling * phase.share() / 100))
                .into(),
            ..Self::priced(0)
        }
    }

    /// This purse, also capped at `cap` with `held` kept for the reduce.
    pub(super) const fn capped(mut self, cap: u64, held: u64) -> Self {
        self.cap = Some(cap);
        self.held = held;
        self
    }

    /// The meter `phase`'s requests are sent within.
    pub(super) fn meter(&self, phase: Phase) -> &Meter {
        let index = if self.meters.len() > 1 {
            phase.index()
        } else {
            0
        };
        &self.meters[index]
    }

    /// Everything the purse's requests spent, as the service reported it.
    pub(super) fn spent(&self) -> Spent {
        let mut spent = Spent::default();
        for meter in &self.meters {
            spent.add(meter.spent());
        }
        spent
    }

    /// Whether a request likely to use `likely` tokens may be sent: what
    /// was spent, it, and unless it is the reduce what the reduce likely
    /// needs, within the cap. One that may not marks the spend as stopped
    /// at its estimate.
    pub(super) fn admits(&mut self, likely: u64, reduce: bool) -> bool {
        let Some(cap) = self.cap else {
            return true;
        };
        let spent = self.spent();
        let spent = spent.input_tokens + spent.output_tokens;
        let held = if reduce { 0 } else { self.held };
        let fits = spent + likely + held <= cap;
        self.over_estimate |= !fits;
        fits
    }

    /// Whether `phase` has room for requests of at most `tokens` in all.
    pub(super) fn has_room(&self, phase: Phase, tokens: u64) -> bool {
        self.meter(phase).has_room(Worst { tokens, usd: 0.0 })
    }
}

/// Whether a failed exchange was one its meter did not send.
pub(super) fn unsent(failed: &Failed) -> bool {
    failed.failure == crate::model::Failure::Limit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Accounting, Used};

    fn send(purse: &Purse, phase: Phase, worst: u64, input: u64, output: u64) -> bool {
        let Ok(ticket) = purse.meter(phase).admit(Worst {
            tokens: worst,
            usd: 0.0,
        }) else {
            return false;
        };
        ticket.settle(Spent::of(&Used {
            input_tokens: Some(input),
            output_tokens: Some(output),
            accounting: Accounting::default(),
        }));
        true
    }

    #[test]
    fn a_request_is_held_before_it_is_sent_and_phases_keep_their_shares() {
        let purse = Purse::phased(10_000);
        assert!(purse.has_room(Phase::Test, 1_500));
        assert!(
            !purse.has_room(Phase::Test, 2_100),
            "tests have 2,000 of 10,000"
        );
        assert!(send(&purse, Phase::Read, 6_000, 3_000, 500));
        assert!(purse.has_room(Phase::Read, 3_000));
        assert!(!purse.has_room(Phase::Read, 3_100));
        assert_eq!(purse.spent().requests, 1);
        // The service's report replaces the hold, and counts in full.
        let purse = Purse::priced(1_000);
        assert!(send(&purse, Phase::Reduce, 800, 900, 100));
        assert!(!purse.has_room(Phase::Read, 1));
        assert_eq!(purse.spent().input_tokens, 900);
        // Nothing is sent from a purse with no ceiling.
        assert!(!Purse::default().has_room(Phase::Read, 1));
    }

    #[test]
    fn work_on_its_estimate_stops_at_the_margin_keeping_room_for_the_answer() {
        let mut purse = Purse::priced(100_000).capped(12_000, 3_000);
        assert!(purse.admits(4_000, false));
        assert!(send(&purse, Phase::Read, 8_000, 4_500, 1_500));
        // 6,000 spent: another 4,000 would leave no room for the answer.
        assert!(!purse.admits(4_000, false));
        assert!(purse.over_estimate);
        // The answer itself still fits.
        assert!(purse.admits(3_000, true));
        assert!(!purse.admits(6_500, true));
        // Without a cap, an approved budget is the only limit.
        let mut approved = Purse::phased(10_000);
        assert!(approved.admits(1_000_000, false));
        assert!(!approved.over_estimate);
    }
}
