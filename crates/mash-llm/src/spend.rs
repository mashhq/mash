//! What model work spends, in one place for every kind of work the service
//! sends: annotation, background annotation, topics and questions, and the
//! assistant's requests. An estimate is counted in tokens from characters
//! with a reply each request is likely to take, calibrated by what replies
//! measured; a request is reserved before it is sent and the service's
//! report replaces the reservation; work run on an approved estimate stops
//! at that estimate plus the group's margin, in dollars as well as tokens,
//! one request at a time (`Meter`); and what was spent is counted from what
//! the service charged where it says so, else from listed prices.
use super::{Used, pricing::Pricing};

mod meter;
pub use meter::{Limit, Meter, Refusal, Ticket, Worst};

/// Characters a token stands for in every estimate.
pub const CHARACTERS_PER_TOKEN: u64 = 4;

/// The margin over a service's listed prices that an estimate carries
/// until the service reports its charge, in percent.
pub const DEFAULT_MARGIN_PERCENT: u32 = 20;

/// A size as a count of tokens or characters.
pub fn count(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

/// Tokens `characters` of input take, rounded up.
pub const fn input_tokens(characters: u64) -> u64 {
    characters.div_ceil(CHARACTERS_PER_TOKEN)
}

/// Characters a request's instructions and reply schema add to its input.
pub fn overhead(instructions: &str, schema: &schemars::Schema) -> u64 {
    count(instructions.len() + serde_json::to_string(schema).map_or(0, |s| s.len()))
}

/// The reply a request is counted on: its typical length, or what replies
/// measured where that is more (a reasoning model's run longer).
pub fn reply_tokens(typical: u64, measured: Option<u64>) -> u64 {
    typical.max(measured.unwrap_or(0))
}

/// `tokens` with `margin_percent` more.
pub const fn with_margin(tokens: u64, margin_percent: u32) -> u64 {
    tokens.saturating_add(tokens.saturating_mul(margin_percent as u64) / 100)
}

/// A token total as input and output, four fifths and one fifth, where only
/// the total is known.
pub const fn split(total: u64) -> (u64, u64) {
    (total * 4 / 5, total - total * 4 / 5)
}

/// What a token total would cost at listed prices, split as [`split`] does.
pub fn cost_of_total(pricing: Pricing, total: u64) -> f64 {
    let (input, output) = split(total);
    pricing.cost(input, output)
}

/// Whether `cost` more tokens fit under `limit` with what was `spent` and
/// what requests in flight hold back.
pub const fn fits(limit: Option<u64>, spent: u64, reserved: u64, cost: u64) -> bool {
    match limit {
        Some(limit) => spent + reserved + cost <= limit,
        None => true,
    }
}

/// An estimate as the person approved it, with its margin added.
#[derive(Debug, Clone, Copy)]
pub struct Approved {
    pub tokens: u64,
    pub cost_usd: Option<f64>,
    pub margin_percent: u32,
}

impl Approved {
    /// The estimate's tokens and dollars, `margin_percent` more.
    pub fn of(tokens: u64, cost_usd: Option<f64>, margin_percent: u32) -> Self {
        let factor = 1.0 + f64::from(margin_percent) / 100.0;
        Self {
            tokens: with_margin(tokens, margin_percent),
            cost_usd: cost_usd.map(|cost| cost * factor),
            margin_percent,
        }
    }

    /// The estimate before its margin, as the person saw it.
    pub fn estimated_tokens(self) -> u64 {
        self.tokens * 100 / (100 + u64::from(self.margin_percent))
    }

    /// The estimate's dollars before its margin, as the person saw them.
    pub fn estimated_cost_usd(self) -> Option<f64> {
        let factor = 1.0 + f64::from(self.margin_percent) / 100.0;
        self.cost_usd.map(|cost| cost / factor)
    }
}

/// What requests spent: their tokens, the input tokens among them the
/// service read from its prompt cache, the amount the service charged for
/// those that reported one, and the tokens of those that did not, whose
/// cost can only be estimated from listed prices.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spent {
    pub requests: u64,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub charged_usd: f64,
    pub uncharged_requests: u64,
    pub uncharged_input: u64,
    /// Of `uncharged_input`, the tokens read from the prompt cache.
    pub uncharged_cached: u64,
    pub uncharged_output: u64,
}

impl Spent {
    /// One request, as the service reported it.
    pub fn of(reply: &Used) -> Self {
        let accounting = reply.accounting;
        let input_tokens = reply.input_tokens.unwrap_or(0);
        let mut spent = Self {
            requests: 1,
            input_tokens,
            cached_input_tokens: accounting
                .cached_input_tokens
                .unwrap_or(0)
                .min(input_tokens),
            output_tokens: reply.output_tokens.unwrap_or(0),
            reasoning_tokens: accounting.reasoning_tokens.unwrap_or(0),
            ..Self::default()
        };
        if let Some(charged) = accounting.charged_usd {
            spent.charged_usd = charged;
        } else {
            spent.uncharged_requests = 1;
            spent.uncharged_input = spent.input_tokens;
            spent.uncharged_cached = spent.cached_input_tokens;
            spent.uncharged_output = spent.output_tokens;
        }
        spent
    }

    /// Every request of an exchange.
    pub fn of_all(used: &[Used]) -> Self {
        let mut spent = Self::default();
        for used in used {
            spent.add(Self::of(used));
        }
        spent
    }

    pub fn add(&mut self, other: Self) {
        self.requests += other.requests;
        self.input_tokens += other.input_tokens;
        self.cached_input_tokens += other.cached_input_tokens;
        self.output_tokens += other.output_tokens;
        self.reasoning_tokens += other.reasoning_tokens;
        self.charged_usd += other.charged_usd;
        self.uncharged_requests += other.uncharged_requests;
        self.uncharged_input += other.uncharged_input;
        self.uncharged_cached += other.uncharged_cached;
        self.uncharged_output += other.uncharged_output;
    }

    /// What was charged, if any request reported a charge.
    pub fn charged(self) -> Option<f64> {
        (self.requests > self.uncharged_requests).then_some(self.charged_usd)
    }

    /// The cost: what was charged plus, for requests that reported no
    /// charge, their tokens at listed prices, cached input at the listed
    /// cached price where there is one (a reported charge already reflects
    /// the cache); and whether any part of it is that estimate, or unknown.
    /// Nothing when no charge was reported and no prices are listed.
    pub fn cost(self, pricing: Option<Pricing>) -> (Option<f64>, bool) {
        let estimated = pricing
            .map(|price| {
                price.cost_cached(
                    self.uncharged_input,
                    self.uncharged_cached,
                    self.uncharged_output,
                )
            })
            .filter(|_| self.uncharged_requests > 0);
        match estimated {
            Some(estimated) => (Some(self.charged().unwrap_or(0.0) + estimated), true),
            None => (self.charged(), self.uncharged_requests > 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Accounting;

    fn used(input: u64, output: u64, charged: Option<f64>) -> Used {
        cached(input, 0, output, charged)
    }

    fn cached(input: u64, cached: u64, output: u64, charged: Option<f64>) -> Used {
        Used {
            input_tokens: Some(input),
            output_tokens: Some(output),
            accounting: Accounting {
                charged_usd: charged,
                reasoning_tokens: Some(10),
                cached_input_tokens: Some(cached),
            },
        }
    }

    #[test]
    fn charged_requests_count_their_charge_and_others_their_listed_price() {
        let price = Pricing {
            prompt: 0.000_001,
            completion: 0.000_004,
            cached_read: None,
        };
        let charged = Spent::of_all(&[used(1_000, 100, Some(0.02))]);
        assert_eq!(charged.cost(Some(price)), (Some(0.02), false));
        let mixed = Spent::of_all(&[used(1_000, 100, Some(0.02)), used(2_000, 500, None)]);
        assert_eq!(mixed.requests, 2);
        assert_eq!(mixed.input_tokens, 3_000);
        assert_eq!(mixed.reasoning_tokens, 20);
        let (cost, estimated) = mixed.cost(Some(price));
        assert!(estimated);
        assert!((cost.unwrap() - 0.024).abs() < 1e-9);
        assert_eq!(mixed.cost(None), (Some(0.02), true));
        let uncharged = Spent::of_all(&[used(2_000, 500, None)]);
        assert_eq!(uncharged.cost(None), (None, true));
    }

    #[test]
    fn cached_input_is_counted_and_priced_only_where_no_charge_was_reported() {
        let price = Pricing {
            prompt: 0.000_001,
            completion: 0.000_004,
            cached_read: Some(0.000_000_1),
        };
        // A reported charge already reflects the cache.
        let charged = Spent::of_all(&[cached(10_000, 8_000, 100, Some(0.003))]);
        assert_eq!(charged.cached_input_tokens, 8_000);
        assert_eq!(charged.uncharged_cached, 0);
        assert_eq!(charged.cost(Some(price)), (Some(0.003), false));
        // 2,000 uncached at $1/M, 8,000 cached at $0.10/M, 100 out at $4/M,
        // plus the charged request's $0.003.
        let mixed = Spent::of_all(&[
            cached(10_000, 8_000, 100, Some(0.003)),
            cached(10_000, 8_000, 100, None),
        ]);
        assert_eq!(mixed.cached_input_tokens, 16_000);
        assert_eq!(mixed.uncharged_cached, 8_000);
        let (cost, estimated) = mixed.cost(Some(price));
        assert!(estimated);
        assert!((cost.unwrap() - (0.003 + 0.0032)).abs() < 1e-9);
        // Without a listed cached price, cached input costs the prompt price.
        let full = Pricing {
            cached_read: None,
            ..price
        };
        let (cost, _) = Spent::of(&cached(10_000, 8_000, 100, None)).cost(Some(full));
        assert!((cost.unwrap() - 0.0104).abs() < 1e-9);
        // A service never reports more cached than prompt tokens; if one
        // did, only the prompt tokens are counted as cached.
        assert_eq!(
            Spent::of(&cached(100, 500, 0, None)).cached_input_tokens,
            100
        );
    }

    #[test]
    fn an_approved_estimate_carries_its_margin_and_limits_hold_what_is_in_flight() {
        let approved = Approved::of(1_000, Some(1.0), DEFAULT_MARGIN_PERCENT);
        assert_eq!(approved.tokens, 1_200);
        assert_eq!(approved.estimated_tokens(), 1_000);
        assert!((approved.cost_usd.unwrap() - 1.2).abs() < 1e-9);
        assert!((approved.estimated_cost_usd().unwrap() - 1.0).abs() < 1e-9);
        assert!(fits(Some(1_000), 400, 300, 300));
        assert!(!fits(Some(1_000), 400, 300, 301));
        assert!(fits(None, u64::MAX / 2, 0, 1));
        assert_eq!(input_tokens(9), 3);
        assert_eq!(reply_tokens(1_800, Some(2_400)), 2_400);
        assert_eq!(reply_tokens(1_800, None), 1_800);
        assert_eq!(split(1_000), (800, 200));
    }
}
