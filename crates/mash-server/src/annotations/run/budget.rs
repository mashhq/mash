//! What a run may spend: its token and dollar limits, and the estimate the
//! person approved with the group's margin.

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

/// An estimate as approved, with its margin added.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Approved {
    pub(crate) tokens: u64,
    pub(crate) cost_usd: Option<f64>,
    pub(crate) margin_percent: u32,
}

impl Approved {
    /// The estimate's tokens and dollars, `margin_percent` more.
    pub(crate) fn of(tokens: u64, cost_usd: Option<f64>, margin_percent: u32) -> Self {
        let factor = 1.0 + f64::from(margin_percent) / 100.0;
        Self {
            tokens: tokens.saturating_add(tokens.saturating_mul(u64::from(margin_percent)) / 100),
            cost_usd: cost_usd.map(|cost| cost * factor),
            margin_percent,
        }
    }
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
}
