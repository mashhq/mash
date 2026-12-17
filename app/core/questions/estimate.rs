//! What a question's model work will likely cost, and at most, before any
//! of it is sent: once the cheap steps have run, each remaining model step
//! (extracting claims, reading chats, the reduce that writes the answer) is
//! priced from what they found, with planning's tokens added, as
//! annotation estimates a run: characters over four for the input, and a
//! reply as long as such replies run or as earlier replies of the model
//! measured, where that is more. Without an approved budget for reading
//! chats, the work stops admitting requests once it would pass the likely
//! estimate plus the group's margin, keeping what it has.
use super::answer::{Budget, Estimate, Item, StepResult};
use super::header::thousands;
use super::run::Run;
use crate::model::pricing::Pricing;
use crate::model::spend::{self, DEFAULT_MARGIN_PERCENT};
use std::fmt::Write as _;

/// Reply tokens an extract's and the reduce's replies run to without
/// reasoning; a model whose earlier replies measured more counts on that.
pub(super) const EXTRACT_REPLY: u64 = 700;
pub(super) const REDUCE_REPLY: u64 = 1_500;

/// Input and output tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Tokens {
    pub input: u64,
    pub output: u64,
}

impl Tokens {
    pub(super) const fn add(&mut self, input: u64, output: u64) {
        self.input += input;
        self.output += output;
    }

    const fn plus(mut self, other: Self) -> Self {
        self.add(other.input, other.output);
        self
    }

    pub(super) const fn total(self) -> u64 {
        self.input + self.output
    }

    /// A total split as reading chats' budget splits it.
    const fn split(total: u64) -> Self {
        let (input, output) = spend::split(total);
        Self { input, output }
    }

    fn cost(self, pricing: Option<Pricing>) -> Option<f64> {
        pricing.map(|price| price.cost(self.input, self.output))
    }
}

/// What the estimate counts on: the replies earlier requests to the model
/// measured, and how far past it the work may spend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Calibration {
    pub output_per_request: Option<u64>,
    pub margin_percent: u32,
}

impl Default for Calibration {
    fn default() -> Self {
        Self {
            output_per_request: None,
            margin_percent: DEFAULT_MARGIN_PERCENT,
        }
    }
}

impl Calibration {
    /// A reply's likely length: `typical`, or what earlier replies of the
    /// model measured, where that is more.
    pub(super) fn reply(self, typical: u64) -> u64 {
        spend::reply_tokens(typical, self.output_per_request)
    }
}

/// The service's calibration for `model` and the group's margin; the
/// defaults when it names neither or cannot be asked.
pub(super) async fn calibration(run: &Run<'_>, model: &str) -> Calibration {
    let Ok(server) = crate::core::required_shared(run.configuration) else {
        return Calibration::default();
    };
    let Ok(status) = crate::shared::client::annotations::status(server).await else {
        return Calibration::default();
    };
    Calibration {
        output_per_request: status
            .calibration
            .filter(|measured| measured.model == model)
            .map(|measured| measured.output_per_request),
        margin_percent: status
            .estimate_margin_percent
            .unwrap_or(DEFAULT_MARGIN_PERCENT),
    }
}

/// A plan's estimate, and what the work after planning may spend: the cap
/// and the reduce's likely share of it, held back from extracting.
pub(super) struct Planned {
    pub estimate: Estimate,
    pub cap: u64,
    pub held: u64,
}

/// What the model work likely and at most takes: planning as spent, each
/// extract over the items it reads, reading chats as budgeted, and the
/// reduce over what the cheap steps found.
pub(super) fn planned(
    calibration: Calibration,
    pricing: Option<Pricing>,
    planning: Tokens,
    extracts: &[Vec<Item>],
    steps: &[StepResult],
    reading: Option<&Budget>,
    early: bool,
) -> Planned {
    let mut likely = Tokens::default();
    let mut most = Tokens::default();
    for items in extracts {
        let (one, largest) = super::extract::estimate(items, calibration.reply(EXTRACT_REPLY));
        likely = likely.plus(one);
        most = most.plus(largest);
    }
    if let Some(budget) = reading {
        likely = likely.plus(Tokens::split(budget.likely_tokens));
        most = most.plus(Tokens::split(budget.max_tokens));
    }
    let (reduce, largest) = super::compose::estimate(steps, calibration.reply(REDUCE_REPLY));
    likely = likely.plus(reduce);
    most = most.plus(largest);
    if early {
        likely = likely.plus(reduce);
        most = most.plus(largest);
    }
    let cap = spend::with_margin(likely.total(), calibration.margin_percent);
    let likely = likely.plus(planning);
    let most = most.plus(planning);
    Planned {
        estimate: Estimate {
            planning_tokens: planning.total(),
            likely_tokens: likely.total(),
            max_tokens: most.total(),
            likely_cost_usd: likely.cost(pricing),
            max_cost_usd: most.cost(pricing),
            margin_percent: calibration.margin_percent,
            output_per_request: calibration.output_per_request,
        },
        cap,
        held: reduce.total(),
    }
}

/// The estimate of a question that stopped after planning: planning as
/// spent, and nothing after it.
pub(super) const fn planning_only(tokens: u64, cost: Option<f64>) -> Estimate {
    Estimate {
        planning_tokens: tokens,
        likely_tokens: tokens,
        max_tokens: tokens,
        likely_cost_usd: cost,
        max_cost_usd: cost,
        margin_percent: DEFAULT_MARGIN_PERCENT,
        output_per_request: None,
    }
}

/// The estimate as the header's line; and, when the work stopped at it,
/// that it did.
pub(super) fn line(estimate: &Estimate, over: bool) -> String {
    if estimate.planning_tokens > 0 && estimate.max_tokens == estimate.planning_tokens {
        return format!(
            "Planning only: {} tokens{}; nothing more was sent",
            thousands(estimate.planning_tokens),
            dollars(estimate.likely_cost_usd)
        );
    }
    let mut line = format!(
        "Estimated {} tokens{}, at most {}{}",
        thousands(estimate.likely_tokens),
        dollars(estimate.likely_cost_usd),
        thousands(estimate.max_tokens),
        dollars(estimate.max_cost_usd),
    );
    if estimate.planning_tokens > 0 {
        line.push_str(", planning included");
    }
    if over {
        let _ = write!(
            line,
            "; stopped at the estimate plus {}% with what it had",
            estimate.margin_percent
        );
    }
    line
}

fn dollars(cost: Option<f64>) -> String {
    match cost {
        Some(cost) if cost < 0.01 => " (under one cent)".into(),
        Some(cost) => format!(" (about US${cost:.2})"),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::questions::answer::Item;

    fn item(handle: &str, characters: usize) -> Item {
        Item {
            handle: handle.into(),
            kind: "goal".into(),
            value: None,
            text: "x".repeat(characters),
            quote: None,
            source_id: "s".into(),
            node: None,
            chat_id: Some(handle.into()),
            message_id: None,
            record_id: None,
            at: None,
            state: None,
            cites: Vec::new(),
        }
    }

    #[test]
    fn early_composition_is_priced_without_holding_the_final_answer_twice() {
        let price = |early| {
            planned(
                Calibration::default(),
                None,
                Tokens::default(),
                &[],
                &[],
                None,
                early,
            )
        };
        let plain = price(false);
        let early = price(true);
        assert_eq!(
            early.estimate.likely_tokens,
            plain.estimate.likely_tokens * 2
        );
        assert_eq!(early.estimate.max_tokens, plain.estimate.max_tokens * 2);
        assert_eq!(early.cap, plain.cap * 2);
        assert_eq!(early.held, plain.held);
    }

    #[test]
    fn a_plan_is_priced_from_what_its_cheap_steps_found_with_its_margin() {
        let pricing = Some(Pricing {
            prompt: 0.000_001,
            completion: 0.000_004,
            cached_read: None,
        });
        let planning = Tokens {
            input: 9_000,
            output: 1_000,
        };
        let items: Vec<Item> = (0..70).map(|n| item(&format!("e{n}"), 400)).collect();
        let plain = planned(
            Calibration::default(),
            pricing,
            planning,
            std::slice::from_ref(&items),
            &[],
            None,
            false,
        );
        // Two batches of extract and the reduce, planning as spent.
        let estimate = &plain.estimate;
        assert_eq!(estimate.planning_tokens, 10_000);
        assert!(estimate.likely_tokens > 10_000 + 2 * EXTRACT_REPLY + REDUCE_REPLY);
        assert!(estimate.max_tokens > estimate.likely_tokens);
        assert!(estimate.max_cost_usd > estimate.likely_cost_usd);
        assert_eq!(
            plain.cap,
            (estimate.likely_tokens - 10_000) * 120 / 100,
            "the work after planning may pass its estimate by the margin"
        );
        assert!(plain.held > REDUCE_REPLY);
        // A model whose replies measured longer is counted on for that,
        // and the group's own margin is the cap's.
        let measured = planned(
            Calibration {
                output_per_request: Some(4_000),
                margin_percent: 50,
            },
            None,
            planning,
            &[items],
            &[],
            None,
            false,
        );
        assert_eq!(
            measured.estimate.likely_tokens - estimate.likely_tokens,
            // An extract's reply is held to its 1,500 tokens.
            2 * (1_500 - EXTRACT_REPLY) + (4_000 - REDUCE_REPLY)
        );
        assert_eq!(
            measured.cap,
            (measured.estimate.likely_tokens - 10_000) * 150 / 100
        );
        assert_eq!(measured.estimate.likely_cost_usd, None);
        assert_eq!(
            line(&planning_only(10_141, Some(0.000_67)), false),
            "Planning only: 10,141 tokens (under one cent); nothing more was sent"
        );
        assert_eq!(
            line(&measured.estimate, true),
            format!(
                "Estimated {} tokens, at most {}, planning included; stopped at the estimate plus 50% with what it had",
                thousands(measured.estimate.likely_tokens),
                thousands(measured.estimate.max_tokens)
            )
        );
    }
}
