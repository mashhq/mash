//! Holding work to its limits one request at a time. Before a request is
//! sent its worst case is held: its input and its whole reply allowance, in
//! tokens and, where prices are listed, in dollars at the prompt and
//! completion prices. It is sent only when what the work spent (charged
//! where the service said so, else at listed prices), what requests in
//! flight hold and its own worst case stay within every limit; its hold is
//! replaced by what the service reported once it answers. The first refusal
//! stops the work: every later request is refused with it.
use super::{Pricing, Spent};
use std::sync::Mutex;

/// One limit on what work may spend, beyond what it already spent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Limit {
    Tokens(u64),
    Dollars(f64),
}

/// What one request may cost at most: its input and its whole reply
/// allowance in tokens, and in dollars where prices are listed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Worst {
    pub tokens: u64,
    pub usd: f64,
}

impl Worst {
    /// `input` tokens at the prompt price and `allowance` reply tokens at
    /// the completion price.
    pub fn of(input: u64, allowance: u64, pricing: Option<Pricing>) -> Self {
        Self {
            tokens: input.saturating_add(allowance),
            usd: pricing.map_or(0.0, |price| price.cost(input, allowance)),
        }
    }

    fn add(&mut self, other: Self) {
        self.tokens = self.tokens.saturating_add(other.tokens);
        self.usd += other.usd;
    }

    fn remove(&mut self, other: Self) {
        self.tokens = self.tokens.saturating_sub(other.tokens);
        self.usd = (self.usd - other.usd).max(0.0);
    }
}

/// Why a request was not sent: the limit it would have passed (its place
/// among the meter's limits, and the limit), what the work had spent in
/// tokens and dollars, what requests in flight held, and the request's
/// own worst case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Refusal {
    pub index: usize,
    pub limit: Limit,
    pub spent_tokens: u64,
    pub spent_usd: f64,
    pub held: Worst,
    pub request: Worst,
}

#[derive(Debug, Default)]
struct Tally {
    spent: Spent,
    held: Worst,
    refused: Option<Refusal>,
}

/// The limits one piece of work runs within, and what it spent and holds.
#[derive(Debug)]
pub struct Meter {
    pricing: Option<Pricing>,
    limits: Vec<Limit>,
    tally: Mutex<Tally>,
}

/// A request's hold, released when it is dropped unless it was settled
/// with what the request spent.
#[must_use]
#[derive(Debug)]
pub struct Ticket<'a> {
    meter: &'a Meter,
    worst: Worst,
}

impl Meter {
    pub fn new(pricing: Option<Pricing>, limits: Vec<Limit>) -> Self {
        Self {
            pricing,
            limits,
            tally: Mutex::new(Tally::default()),
        }
    }

    pub const fn pricing(&self) -> Option<Pricing> {
        self.pricing
    }

    fn tally(&self) -> std::sync::MutexGuard<'_, Tally> {
        self.tally
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Hold `request` when it fits every limit with what was spent and is
    /// held; else the first limit it would pass, which stops the work.
    pub fn admit(&self, request: Worst) -> Result<Ticket<'_>, Refusal> {
        let mut tally = self.tally();
        if let Some(refused) = tally.refused {
            return Err(refused);
        }
        let spent_tokens = tally.spent.input_tokens + tally.spent.output_tokens;
        let spent_usd = tally.spent.cost(self.pricing).0.unwrap_or(0.0);
        let held = tally.held;
        let passes = |limit: &Limit| match *limit {
            Limit::Tokens(limit) => {
                spent_tokens >= limit
                    || spent_tokens
                        .saturating_add(held.tokens)
                        .saturating_add(request.tokens)
                        > limit
            }
            Limit::Dollars(limit) => {
                spent_usd >= limit || spent_usd + held.usd + request.usd > limit
            }
        };
        if let Some((index, limit)) = self
            .limits
            .iter()
            .enumerate()
            .find(|(_, limit)| passes(limit))
        {
            let refusal = Refusal {
                index,
                limit: *limit,
                spent_tokens,
                spent_usd,
                held,
                request,
            };
            tally.refused = Some(refusal);
            return Err(refusal);
        }
        tally.held.add(request);
        Ok(Ticket {
            meter: self,
            worst: request,
        })
    }

    /// Whether `request` would be admitted now, without holding it: work
    /// that sends several requests together asks before sending the first.
    pub fn has_room(&self, request: Worst) -> bool {
        let tally = self.tally();
        if tally.refused.is_some() {
            return false;
        }
        let spent_tokens = tally.spent.input_tokens + tally.spent.output_tokens;
        let spent_usd = tally.spent.cost(self.pricing).0.unwrap_or(0.0);
        self.limits.iter().all(|limit| match *limit {
            Limit::Tokens(limit) => {
                spent_tokens < limit
                    && spent_tokens
                        .saturating_add(tally.held.tokens)
                        .saturating_add(request.tokens)
                        <= limit
            }
            Limit::Dollars(limit) => {
                spent_usd < limit && spent_usd + tally.held.usd + request.usd <= limit
            }
        })
    }

    /// The first request refused, once one was.
    pub fn refused(&self) -> Option<Refusal> {
        self.tally().refused
    }

    /// Everything the work's requests spent.
    pub fn spent(&self) -> Spent {
        self.tally().spent
    }

    /// What the work cost, and whether any of it is at listed prices.
    pub fn cost(&self) -> (Option<f64>, bool) {
        self.spent().cost(self.pricing)
    }
}

impl Ticket<'_> {
    /// Replace the hold with what the request spent.
    pub fn settle(mut self, spent: Spent) {
        let meter = self.meter;
        let mut tally = meter.tally();
        tally.spent.add(spent);
        tally.held.remove(std::mem::take(&mut self.worst));
    }
}

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        self.meter.tally().held.remove(self.worst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Accounting, Used};

    fn charged(input: u64, output: u64, usd: f64) -> Spent {
        Spent::of(&Used {
            input_tokens: Some(input),
            output_tokens: Some(output),
            accounting: Accounting {
                charged_usd: Some(usd),
                ..Accounting::default()
            },
        })
    }

    const PRICE: Pricing = Pricing {
        prompt: 0.000_001,
        completion: 0.000_01,
        cached_read: None,
    };

    #[test]
    fn a_request_is_sent_only_when_its_worst_case_fits_with_what_is_held() {
        let meter = Meter::new(Some(PRICE), vec![Limit::Dollars(0.10)]);
        // 1,000 in and 3,000 out at most: $0.031.
        let worst = Worst::of(1_000, 3_000, Some(PRICE));
        assert!((worst.usd - 0.031).abs() < 1e-9);
        let first = meter.admit(worst).unwrap();
        let second = meter.admit(worst).unwrap();
        let third = meter.admit(worst).unwrap();
        // A fourth would hold $0.124 with the three in flight; asking does
        // not stop the work, sending does.
        assert!(!meter.has_room(worst));
        assert!(meter.has_room(Worst::of(100, 100, Some(PRICE))));
        let refused = meter.admit(worst).unwrap_err();
        assert!(!meter.has_room(Worst::default()));
        assert_eq!(refused.index, 0);
        assert!((refused.held.usd - 0.093).abs() < 1e-9);
        // Once refused, the work stops: nothing more is admitted.
        first.settle(charged(1_000, 500, 0.006));
        drop(second);
        drop(third);
        assert_eq!(meter.admit(worst).unwrap_err(), refused);
        assert_eq!(meter.spent().requests, 1);
        assert_eq!(meter.cost(), (Some(0.006), false));
    }

    #[test]
    fn charged_dollars_count_and_tokens_hold_their_own_limit() {
        let meter = Meter::new(
            Some(PRICE),
            vec![Limit::Tokens(10_000), Limit::Dollars(0.05)],
        );
        let worst = Worst::of(1_000, 2_000, Some(PRICE));
        meter
            .admit(worst)
            .unwrap()
            .settle(charged(1_000, 2_000, 0.04));
        // $0.04 charged, and the next could add $0.021: dollars stop it,
        // though its tokens would fit.
        let refused = meter.admit(worst).unwrap_err();
        assert_eq!(refused.limit, Limit::Dollars(0.05));
        assert_eq!(refused.spent_tokens, 3_000);
        let tokens = Meter::new(None, vec![Limit::Tokens(5_000)]);
        tokens
            .admit(worst)
            .unwrap()
            .settle(charged(1_000, 2_000, 1.0));
        assert_eq!(tokens.admit(worst).unwrap_err().limit, Limit::Tokens(5_000));
        // Without prices a dollar limit still stops once it is reached.
        let unpriced = Meter::new(None, vec![Limit::Dollars(0.01)]);
        unpriced
            .admit(Worst::of(10, 10, None))
            .unwrap()
            .settle(charged(10, 10, 0.02));
        assert!(unpriced.admit(Worst::of(10, 10, None)).is_err());
    }
}
