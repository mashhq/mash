//! What a run may spend: its token and dollar limits, and the estimate the
//! person approved with the group's margin, as the limits of the run's
//! meter, and what to say when one of them stops it.
use mash_app::model::pricing::Pricing;
pub(crate) use mash_app::model::spend::Approved;
use mash_app::model::spend::{Limit, Meter, Refusal};

/// What a run may spend: tokens up to `limit` beyond `used`, and what to
/// say once that is reached.
#[derive(Debug, Clone)]
pub(crate) struct Budget {
    pub(crate) limit: Option<u64>,
    pub(crate) used: u64,
    pub(crate) reached: String,
    /// A chat estimated above this is never sent by this run but recorded
    /// as excluded with why: no budget it is given would ever fit it.
    pub(crate) largest: Option<u64>,
    /// Background work: each chat is marked while it is being sent, so a
    /// chat the service stopped in the middle of is never sent again by
    /// itself.
    pub(crate) background: bool,
    /// Dollars the run may spend, and the limit that sets it, when one does:
    /// counted from what the service charged, else from listed prices.
    pub(crate) cost_limit: Option<(f64, String)>,
    /// What the person approved, for a run they or their agent started: the
    /// estimate's tokens and dollars with the group's margin, and the margin.
    pub(crate) approved: Option<Approved>,
}

/// What each of a run's limits is, in its meter's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The group's monthly tokens, or background work's tightest.
    Tokens,
    /// A dollar limit of background work's.
    Dollars,
    /// The approved estimate's tokens, with its margin.
    ApprovedTokens,
    /// The approved estimate's dollars, with its margin.
    ApprovedDollars,
}

impl Budget {
    /// A run the person or their agent asked for: the group's monthly limit,
    /// and the estimate they approved with its margin.
    pub(crate) fn monthly(limit: Option<u64>, used: u64, approved: Approved) -> Self {
        Self {
            limit,
            used,
            reached: "The group's monthly token limit".to_owned(),
            largest: None,
            background: false,
            cost_limit: None,
            approved: Some(approved),
        }
    }

    fn kinds(&self) -> Vec<(Limit, Kind)> {
        let mut limits = Vec::new();
        if let Some(limit) = self.limit {
            limits.push((Limit::Tokens(limit.saturating_sub(self.used)), Kind::Tokens));
        }
        if let Some((left, _)) = &self.cost_limit {
            limits.push((Limit::Dollars(*left), Kind::Dollars));
        }
        if let Some(approved) = self.approved {
            limits.push((Limit::Tokens(approved.tokens), Kind::ApprovedTokens));
            if let Some(dollars) = approved.cost_usd {
                limits.push((Limit::Dollars(dollars), Kind::ApprovedDollars));
            }
        }
        limits
    }

    /// The meter the run's requests are held to.
    pub(crate) fn meter(&self, pricing: Option<Pricing>) -> Meter {
        Meter::new(
            pricing,
            self.kinds().into_iter().map(|(limit, _)| limit).collect(),
        )
    }

    /// What to say of the limit that stopped the run, naming its numbers;
    /// and whether it is the approved estimate.
    pub(crate) fn said(&self, refusal: &Refusal) -> (String, bool) {
        let kind = self.kinds().get(refusal.index).map(|(_, kind)| *kind);
        match (kind, self.approved) {
            (Some(Kind::ApprovedTokens), Some(approved)) => (
                format!(
                    "This run stopped before passing what you approved: {} tokens, its estimate of {} plus {}%. It had used {} tokens, requests in flight held {} more and its next request could have taken {}, as replies ran longer than estimated. What it wrote is kept; estimate again to annotate the rest.",
                    approved.tokens,
                    approved.estimated_tokens(),
                    approved.margin_percent,
                    refusal.spent_tokens,
                    refusal.held.tokens,
                    refusal.request.tokens,
                ),
                true,
            ),
            (Some(Kind::ApprovedDollars), Some(approved)) => (
                format!(
                    "This run stopped before passing what you approved: ${:.4}, its estimate of ${:.4} plus {}%. It had spent ${:.4}, requests in flight held ${:.4} more and its next request could have cost ${:.4}, as replies ran longer than estimated. What it wrote is kept; estimate again to annotate the rest.",
                    approved.cost_usd.unwrap_or(0.0),
                    approved.estimated_cost_usd().unwrap_or(0.0),
                    approved.margin_percent,
                    refusal.spent_usd,
                    refusal.held.usd,
                    refusal.request.usd,
                ),
                true,
            ),
            (Some(Kind::Dollars), _) => (
                format!(
                    "{} would be passed.",
                    self.cost_limit
                        .as_ref()
                        .map_or("A spend limit", |(_, what)| what.as_str())
                ),
                false,
            ),
            _ => (format!("{} would be passed.", self.reached), false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mash_app::model::spend::Worst;

    const PRICE: Pricing = Pricing {
        prompt: 0.000_01,
        completion: 0.000_1,
        cached_read: None,
    };

    #[test]
    fn the_limit_that_stops_a_run_is_named_with_its_own_numbers() {
        // 1,000 in and 3,000 out at most: 4,000 tokens and $0.31 a request.
        let worst = Worst::of(1_000, 3_000, Some(PRICE));
        // 12,000 tokens approved: three requests hold them all, and the
        // fourth stops on tokens.
        let budget = Budget::monthly(Some(1_000_000), 0, Approved::of(10_000, Some(10.0), 20));
        let meter = budget.meter(Some(PRICE));
        let held: Vec<_> = (0..3).map(|_| meter.admit(worst).unwrap()).collect();
        let (said, over) = budget.said(&meter.admit(worst).unwrap_err());
        assert!(over);
        assert!(
            said.contains("12000 tokens, its estimate of 10000 plus 20%"),
            "{said}"
        );
        assert!(said.contains("held 12000 more"), "{said}");
        drop(held);
        // $1.20 approved: the fourth's $0.31 would pass it, though its
        // tokens fit.
        let budget = Budget::monthly(None, 0, Approved::of(1_000_000, Some(1.0), 20));
        let meter = budget.meter(Some(PRICE));
        let held: Vec<_> = (0..3).map(|_| meter.admit(worst).unwrap()).collect();
        let (said, over) = budget.said(&meter.admit(worst).unwrap_err());
        assert!(over);
        assert!(
            said.contains("$1.2000, its estimate of $1.0000 plus 20%"),
            "{said}"
        );
        assert!(said.contains("held $0.9300"), "{said}");
        drop(held);
        // Background work's own limits say which one.
        let mut background = Budget::monthly(Some(500), 0, Approved::of(1, None, 0));
        background.approved = None;
        background.reached = "Background annotation's daily token limit".to_owned();
        let refusal = background.meter(None).admit(worst).unwrap_err();
        assert_eq!(
            background.said(&refusal),
            (
                "Background annotation's daily token limit would be passed.".to_owned(),
                false
            )
        );
    }
}
