//! The map step: a model reads a batch of what earlier steps found (notes,
//! claims, lines of a chapter) and extracts claims about the question's
//! focus, each citing the items it rests on. Mash checks every citation
//! is in the batch and every number is in the cited items, allows one
//! correction, and keeps the claims as items a reduce may combine. Groups
//! are read largest first, a batch each; each request is reserved against
//! the purse before it is sent.
use super::answer::{Group, Item};
use super::estimate::Tokens;
use super::purse::{CHARACTERS_PER_TOKEN, Phase, tokens};
use super::run::Run;
use crate::AppError;
use futures_util::{StreamExt, stream};
use schemars::JsonSchema;
use serde::Deserialize;

mod request;

/// Items one request reads, and characters of each.
const BATCH: usize = 60;
const ITEM: usize = 500;
/// Reply tokens one request is allowed.
pub(super) const REPLY: u32 = 1_500;
/// Instructions and schema, in characters.
const OVERHEAD: usize = 3_000;
/// Batches one extract step reads at most.
const BATCHES: usize = 6;

/// A checked extraction, including whether the input was actually read.
/// An admitted model can legitimately return no claims; that is distinct
/// from leaving a batch unread because admission stopped or the budget ran out.
#[derive(Default)]
pub(super) struct Mapped {
    pub items: Vec<Item>,
    pub tokens: (u64, u64),
    pub read: bool,
}

pub(super) const INSTRUCTIONS: &str = "You read notes and lines from a person's past chats with coding agents and extract claims about the focus you are given, for answering their question. Each claim is one short sentence stating what the items show, and cites the items (handles like e12) it rests on; cite only items you were given, and never state what no item shows. Give a number only when a cited item states it. Return no claim when nothing bears on the focus. Describe; do not judge the person.";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    #[schemars(length(max = 32))]
    claims: Vec<DraftClaim>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DraftClaim {
    #[schemars(length(min = 1, max = 300))]
    statement: String,
    #[schemars(length(min = 1, max = 8))]
    cites: Vec<String>,
}

/// The batches a step reads: one per group, largest first, else the items
/// in order.
fn batches<'a>(items: &'a [Item], groups: &[Group]) -> Vec<(Option<String>, Vec<&'a Item>)> {
    let find = |handle: &String| items.iter().find(|item| &item.handle == handle);
    let mut batches: Vec<(Option<String>, Vec<&Item>)> = if groups.is_empty() {
        items
            .chunks(BATCH)
            .map(|chunk| (None, chunk.iter().collect()))
            .collect()
    } else {
        let mut sorted: Vec<&Group> = groups.iter().collect();
        sorted.sort_by_key(|group| std::cmp::Reverse(group.chats));
        sorted
            .into_iter()
            .map(|group| {
                (
                    Some(group.label.clone()),
                    group.items.iter().filter_map(find).take(BATCH).collect(),
                )
            })
            .collect()
    };
    batches.retain(|(_, batch)| !batch.is_empty());
    batches.truncate(BATCHES);
    batches
}

fn characters(batch: &[&Item]) -> usize {
    OVERHEAD
        + batch
            .iter()
            .map(|item| {
                item.text.chars().count().min(ITEM)
                    + item.quote.as_ref().map_or(0, |q| q.chars().count())
            })
            .sum::<usize>()
}

/// The most one request over `characters` of items can take, in tokens.
pub(super) fn price_of(characters: usize) -> u64 {
    tokens(OVERHEAD + characters, REPLY) * 2
}

/// What an extract over `items` likely takes: each batch's input and a
/// reply `reply` tokens long; and at most, a correction included.
pub(super) fn estimate(items: &[Item], reply: u64) -> (Tokens, Tokens) {
    let mut likely = Tokens::default();
    let mut most = Tokens::default();
    for (_, batch) in batches(items, &[]) {
        let input = characters(&batch) as u64 / CHARACTERS_PER_TOKEN;
        likely.add(input, reply.min(u64::from(REPLY)));
        most.add(input * 2, u64::from(REPLY) * 2);
    }
    (likely, most)
}

/// The most an extract over `items` can take, in tokens.
pub(super) fn price(items: &[Item]) -> u64 {
    batches(items, &[])
        .iter()
        .map(|(_, batch)| tokens(characters(batch), REPLY) * 2)
        .sum()
}

/// Claims about `focus`, each an item citing the items it rests on; and
/// the tokens spent.
pub(super) async fn claims(
    run: &mut Run<'_>,
    question: &str,
    focus: &str,
    items: &[Item],
    groups: &[Group],
) -> Result<Mapped, AppError> {
    let pending: Vec<_> = batches(items, groups)
        .into_iter()
        .enumerate()
        .map(|(index, (group, batch))| {
            let mut run = run.fork();
            async move {
                (
                    index,
                    map(
                        &mut run,
                        Phase::Read,
                        question,
                        focus,
                        group.as_deref(),
                        &batch,
                        1,
                    )
                    .await,
                )
            }
        })
        .collect();
    let mut work = stream::iter(pending).buffer_unordered(4);
    let mut finished = Vec::new();
    let mut failed = None;
    while let Some((index, result)) = work.next().await {
        match result {
            Ok(found) => finished.push((index, found)),
            Err(error) => {
                failed.get_or_insert(error);
            }
        }
    }
    // Drain admitted exchanges even after failure so their usage is settled.
    // The shared gate prevents queued batches from sending another request.
    if let Some(error) = failed {
        return Err(error);
    }
    finished.sort_by_key(|(index, _)| *index);
    let mut result = Mapped {
        read: true,
        ..Mapped::default()
    };
    for (_, found) in finished {
        result.items.extend(found.items);
        result.tokens.0 += found.tokens.0;
        result.tokens.1 += found.tokens.1;
        result.read &= found.read;
    }
    Ok(result)
}

/// One request over one batch, reserved first; a batch that does not fit
/// the purse is left unread and says so by returning no claims.
pub(super) async fn map(
    run: &mut Run<'_>,
    phase: Phase,
    question: &str,
    focus: &str,
    group: Option<&str>,
    batch: &[&Item],
    chapters: usize,
) -> Result<Mapped, AppError> {
    let Some(model) = run.model else {
        return Ok(Mapped::default());
    };
    let count = u32::try_from(chapters)
        .ok()
        .filter(|count| (1..=4).contains(count))
        .ok_or_else(|| {
            AppError::internal("an extraction batch must contain one to four chapters")
        })?;
    let reply = REPLY * count;
    let max_claims = 8 * chapters;
    let input = request::input(question, focus, group, batch, max_claims)?;
    // Include serialization, question and source labels in admission, rather
    // than counting just the evidence's text. Batched chapters retain their
    // own source identifiers and every citation still resolves to its item.
    let characters = OVERHEAD + input.chars().count();
    let Some(_slot) = run.model_slot().await else {
        return Ok(Mapped::default());
    };
    let likely = characters as u64 / CHARACTERS_PER_TOKEN
        + run
            .calibration
            .reply(super::estimate::EXTRACT_REPLY)
            .min(u64::from(REPLY))
            * u64::from(count);
    let Some(_reservation) = run.purse.reserve(likely, false) else {
        return Ok(Mapped::default());
    };
    if !run.purse.has_room(phase, tokens(characters, reply) * 2) {
        return Ok(Mapped::default());
    }
    let limits = crate::model::Limits {
        max_tokens: reply,
        timeout: std::time::Duration::from_secs(120),
        max_request: 512 * 1024,
        max_response: 512 * 1024,
    };
    let endpoint = model.reading_endpoint(run.reasons);
    let written = crate::model::exchange(
        &endpoint,
        limits,
        (INSTRUCTIONS, request::schema(max_claims)?),
        input,
        |draft: Draft| check(draft, batch, max_claims),
        Some(run.purse.meter(phase)),
    )
    .await;
    let written = match written {
        Ok(written) => written,
        Err(failed) if super::purse::unsent(&failed) => return Ok(Mapped::default()),
        Err(failed) => {
            run.stop_model();
            return Err(failed.error);
        }
    };
    let used = (
        written.input_tokens.unwrap_or(0),
        written.output_tokens.unwrap_or(0),
    );
    let drafted = written.outcome.map_err(|problem| {
        run.stop_model();
        AppError::configuration(problem)
    })?;
    let mut claims = Vec::new();
    for (statement, cites) in drafted {
        let first = batch.iter().find(|item| cites.contains(&item.handle));
        let claim = run.item(Item {
            kind: "claim".into(),
            value: group.map(str::to_owned),
            text: statement,
            source_id: first.map_or_else(String::new, |item| item.source_id.clone()),
            node: first.and_then(|item| item.node.clone()),
            chat_id: first.and_then(|item| item.chat_id.clone()),
            message_id: first.and_then(|item| item.message_id.clone()),
            quote: first.and_then(|item| item.quote.clone()),
            cites,
            ..super::lookups::blank()
        });
        claims.push(claim);
    }
    Ok(Mapped {
        items: claims,
        tokens: used,
        read: true,
    })
}

/// The claims, or what is wrong with them.
fn check(
    draft: Draft,
    batch: &[&Item],
    max_claims: usize,
) -> Result<Vec<(String, Vec<String>)>, String> {
    if draft.claims.len() > max_claims {
        return Err(format!(
            "claims: at most {max_claims} claims for this batch"
        ));
    }
    let mut problems = Vec::new();
    let mut claims = Vec::new();
    for (index, mut claim) in draft.claims.into_iter().enumerate() {
        for handle in &mut claim.cites {
            if !batch.iter().any(|item| item.handle == *handle)
                && let Some(normalized) = super::citing::canonical(handle)
                && batch.iter().any(|item| item.handle == normalized)
            {
                *handle = normalized;
            }
        }
        let cited: Vec<&&Item> = batch
            .iter()
            .filter(|item| claim.cites.contains(&item.handle))
            .collect();
        if claim.cites.is_empty() || cited.len() != claim.cites.len() {
            problems.push(format!(
                "claims[{index}].cites: cite only the handles you were given"
            ));
            continue;
        }
        let said: Vec<String> = cited
            .iter()
            .flat_map(|item| [Some(item.text.clone()), item.quote.clone()])
            .flatten()
            .collect();
        for number in super::citing::numbers(&claim.statement) {
            if !said.iter().any(|text| text.contains(&number)) {
                problems.push(format!(
                    "claims[{index}].statement: {number} is in no cited item; leave numbers to the items"
                ));
            }
        }
        if claim.statement.trim().is_empty() || claim.statement.chars().count() > 300 {
            problems.push(format!("claims[{index}].statement: 1 to 300 characters"));
        }
        claims.push((claim.statement, claim.cites));
    }
    if problems.is_empty() {
        Ok(claims)
    } else {
        Err(problems.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_allowance_is_enforced_even_when_the_model_ignores_its_schema() {
        let item = Item {
            handle: "e1".into(),
            text: "The build passed.".into(),
            ..crate::core::questions::lookups::blank()
        };
        let draft = |count| Draft {
            claims: (0..count)
                .map(|_| DraftClaim {
                    statement: "The build passed.".into(),
                    cites: vec!["e1".into()],
                })
                .collect(),
        };
        assert!(check(draft(9), &[&item], 8).is_err());
        assert_eq!(check(draft(32), &[&item], 32).unwrap().len(), 32);
        assert!(check(draft(33), &[&item], 32).is_err());
    }

    #[test]
    fn a_repaired_extraction_cites_only_its_own_batch() {
        let item = Item {
            handle: "e1".into(),
            text: "The build passed.".into(),
            ..crate::core::questions::lookups::blank()
        };
        let draft = |text: &str, handle: &str| Draft {
            claims: vec![DraftClaim {
                statement: text.into(),
                cites: vec![handle.into()],
            }],
        };
        let claims = check(draft("The build passed.", "`[E1]`"), &[&item], 8).unwrap();
        assert_eq!(claims[0].1, ["e1"]);
        assert!(check(draft("The build passed.", "[E2]"), &[&item], 8).is_err());
        assert!(check(draft("99 builds passed.", "[E1]"), &[&item], 8).is_err());
    }
}
