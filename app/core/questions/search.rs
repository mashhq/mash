//! Rung 4: reading chats themselves, within a budget the person approves.
//!
//! `read_chats` reads every chapter of a fixed number of chats (at most
//! 12): those an earlier step pinned down, else search's first for the
//! question and its subqueries. It is the default way to read chats until
//! the equal-cost comparison (`tools/question_eval.py rung4`) shows the
//! search finds more for the same spend. `read_search`, which the planner
//! may still choose, is a budgeted best-first search over chapters: the
//! pool is seeded without a model (`pool.rs`), a cheap relevance test
//! judges chapters in rank order over their notes (`relevance.rs`), hits
//! pull their neighbouring chapters forward, long runs of misses move on
//! to other seeds and finally stop the search, and the chapters that pass
//! are read by the stronger model, which extracts cited claims. A sample
//! search tests a uniform random sample of the scope's chats instead and
//! reports a share with its interval. The person approves a ceiling, not a
//! list: the token binds the question, plan, scope, budget, search version
//! and the pool's history revision, and every request is reserved against
//! the ceiling before it is sent.
pub(in crate::core::questions) mod pool;
mod relevance;
mod sample;

use super::answer::{AnnotateChat, AnnotateOffer, Budget, Item, SearchReport, StepResult, Tested};
use super::plan::{Method, Step};
use super::purse::Phase;
use super::run::Run;
use super::steps::{Ask, chats_of};
use crate::AppError;
use crate::analytics::FieldCoverage;
use pool::{Chapter, Pool};

/// Bumped when how candidates are seeded, tested or read changes: an
/// approval names it.
const VERSION: u32 = 1;
/// Relevance tests one search runs at most, and chapters it reads.
const MAX_TESTS: usize = 160;
const MAX_READ: usize = 24;
/// Chapters of pinned chats read at most.
const MAX_PINNED: usize = 36;
/// Consecutive batches with no hit before moving to other seeds, and
/// before stopping.
const MOVE_ON: usize = 3;
const GIVE_UP: usize = 6;

/// What a rung 4 step read.
pub(super) struct Read {
    pub items: Vec<Item>,
    pub figures: Vec<super::answer::Figure>,
    pub report: SearchReport,
    pub tokens: (u64, u64),
    pub annotate: Option<AnnotateOffer>,
    pub coverage: Vec<FieldCoverage>,
}

fn read_price() -> u64 {
    super::extract::price_of(super::reading::CHAPTER_BUDGET)
}

async fn pool_for(
    run: &mut Run<'_>,
    ask: &Ask<'_>,
    step: &Step,
    done: &[StepResult],
) -> Result<Pool, AppError> {
    let (pinned, chats_from) = match &step.method {
        Method::ReadChats { chats_from, chats } => {
            let pinned = chats_of(done, chats_from.as_ref())
                .map(|found| found.into_iter().take(*chats as usize).collect());
            (pinned, chats_from.is_some())
        }
        Method::ReadSearch { chats_from, .. } => (chats_of(done, chats_from.as_ref()), false),
        _ => (None, false),
    };
    if let Method::ReadSearch { sample: true, .. } = &step.method {
        return sample::pool(run, ask).await;
    }
    let _ = chats_from;
    pool::build(
        run,
        ask.question,
        &ask.plan.subqueries,
        &step.method,
        pinned,
    )
    .await
}

/// The budget to approve for a rung 4 step: the pool it would test, the
/// most it reads, and what that would cost at most and likely.
pub(super) async fn budget(
    run: &mut Run<'_>,
    ask: &Ask<'_>,
    step: &Step,
    done: &[StepResult],
) -> Result<Budget, AppError> {
    let pool = pool_for(run, ask, step, done).await?;
    let pinned = matches!(step.method, Method::ReadChats { .. });
    let sampling = matches!(step.method, Method::ReadSearch { sample: true, .. });
    let candidates = pool.chapters.len();
    let (tests, reads) = if pinned {
        (0, candidates.min(MAX_PINNED))
    } else if sampling {
        (candidates, 0)
    } else {
        (
            candidates.min(MAX_TESTS),
            candidates.min(MAX_TESTS).min(MAX_READ),
        )
    };
    let testing = tests.div_ceil(relevance::BATCH) as u64 * relevance::price(relevance::BATCH);
    let reading = reads as u64 * read_price();
    let reducing = super::compose::price(&[]) * 2;
    // Phases keep their shares, so the ceiling is what the largest needs.
    let max_tokens = if pinned {
        reading + reducing
    } else {
        (testing * 5)
            .max(reading * 100 / 65)
            .max(reducing * 100 / 15)
    };
    let likely_tokens = testing / 2 + reading / 3 + reducing / 2;
    let chats = pool
        .chapters
        .iter()
        .map(|chapter| (&chapter.source_id, &chapter.chat_id))
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let mut hasher = blake3::Hasher::new();
    for part in [
        ask.question,
        &ask.plan.digest(),
        &step.id,
        &VERSION.to_string(),
        &max_tokens.to_string(),
        &reads.to_string(),
        pool.revision.as_deref().unwrap_or_default(),
    ] {
        hasher.update(part.as_bytes());
        hasher.update(b"\n");
    }
    hasher.update(&serde_json::to_vec(&run.scope).unwrap_or_default());
    Ok(Budget {
        candidates: candidates as u64,
        candidate_chats: chats as u64,
        seeds: pool.seeds,
        chapters: reads as u64,
        likely_tokens,
        max_tokens,
        likely_cost_usd: ask
            .pricing
            .map(|price| crate::model::spend::cost_of_total(price, likely_tokens)),
        max_cost_usd: ask
            .pricing
            .map(|price| crate::model::spend::cost_of_total(price, max_tokens)),
        token: hasher.finalize().to_hex().to_string(),
    })
}

/// Run an approved rung 4 step.
pub(super) async fn read(
    run: &mut Run<'_>,
    ask: &Ask<'_>,
    step: &Step,
    done: &[StepResult],
) -> Result<Read, AppError> {
    let pool = pool_for(run, ask, step, done).await?;
    let focus = match &step.method {
        Method::ReadSearch { focus, .. } => focus.as_str(),
        _ => ask.plan.interpretation.as_str(),
    };
    if let Method::ReadSearch { sample: true, .. } = &step.method {
        return sample::read(run, ask.question, focus, pool).await;
    }
    let pinned = matches!(step.method, Method::ReadChats { .. });
    let mut report = SearchReport {
        candidates: pool.chapters.len() as u64,
        tested: 0,
        relevant: 0,
        relevant_chats: 0,
        read: 0,
        stopped: "exhausted".into(),
        tests: Vec::new(),
    };
    let passing: Vec<Chapter> = if pinned || run.model.is_none() {
        let cap = if pinned { MAX_PINNED } else { MAX_READ };
        pool.chapters.iter().take(cap).cloned().collect()
    } else {
        tested(run, ask.question, focus, pool.chapters.clone(), &mut report).await?
    };
    report.relevant = if pinned { 0 } else { passing.len() as u64 };
    report.relevant_chats = passing
        .iter()
        .map(|chapter| (&chapter.source_id, &chapter.chat_id))
        .collect::<std::collections::BTreeSet<_>>()
        .len() as u64;
    let mut items = Vec::new();
    let mut spent = (0, 0);
    for chapter in passing
        .iter()
        .take(if pinned { MAX_PINNED } else { MAX_READ })
    {
        if run.model.is_some() && !run.purse.has_room(Phase::Read, read_price()) {
            report.stopped = "budget".into();
            break;
        }
        let lines = super::reading::chapter(run, chapter).await?;
        report.read += 1;
        if run.model.is_none() {
            items.extend(lines);
            continue;
        }
        let batch: Vec<&Item> = lines.iter().collect();
        let (claims, used) =
            super::extract::map(run, Phase::Read, ask.question, focus, None, &batch)
                .await
                .inspect_err(|_| report.stopped = "failed".into())?;
        spent.0 += used.0;
        spent.1 += used.1;
        items.extend(claims);
    }
    let annotate = offer(run, &pool).await;
    Ok(Read {
        items,
        figures: Vec::new(),
        report,
        tokens: spent,
        annotate,
        coverage: Vec::new(),
    })
}

/// Test the pool best-first; the chapters that pass, in the order found.
async fn tested(
    run: &mut Run<'_>,
    question: &str,
    focus: &str,
    mut queue: Vec<Chapter>,
    report: &mut SearchReport,
) -> Result<Vec<Chapter>, AppError> {
    let mut passing: Vec<Chapter> = Vec::new();
    let mut empty = 0;
    let mut tried: Vec<Chapter> = Vec::new();
    while !queue.is_empty() {
        if tried.len() >= MAX_TESTS {
            report.stopped = "cap".into();
            break;
        }
        let take = relevance::BATCH
            .min(queue.len())
            .min(MAX_TESTS - tried.len());
        let batch: Vec<Chapter> = queue.drain(..take).collect();
        let refs: Vec<&Chapter> = batch.iter().collect();
        let texts = super::reading::shown(run, &refs, relevance::SHOWN).await?;
        let shown: Vec<(&Chapter, String)> = refs.into_iter().zip(texts).collect();
        let verdicts = match relevance::test(run, question, focus, &shown).await {
            Ok(Some(verdicts)) => verdicts,
            Ok(None) => {
                report.stopped = "budget".into();
                break;
            }
            Err(error) => {
                report.stopped = "failed".into();
                if passing.is_empty() {
                    return Err(error);
                }
                break;
            }
        };
        let mut hits = 0;
        for (chapter, relevant) in batch.iter().zip(&verdicts) {
            report.tests.push(Tested {
                source_id: chapter.source_id.clone(),
                chat_id: chapter.chat_id.clone(),
                chapter: chapter.message_id.clone(),
                seeds: chapter.seeds.clone(),
                relevant: *relevant,
            });
            if *relevant {
                hits += 1;
                passing.push(chapter.clone());
                deepen(&mut queue, chapter);
            }
        }
        report.tested += batch.len() as u64;
        tried.extend(batch);
        if hits == 0 {
            empty += 1;
            if empty == MOVE_ON {
                move_on(&mut queue, &tried);
            }
            if empty >= GIVE_UP {
                report.stopped = "misses".into();
                break;
            }
        } else {
            empty = 0;
        }
    }
    Ok(passing)
}

/// A hit's neighbouring chapters, and its chat's other chapters, are
/// tested next.
fn deepen(queue: &mut Vec<Chapter>, hit: &Chapter) {
    let mut near: Vec<Chapter> = Vec::new();
    queue.retain(|chapter| {
        let same = chapter.source_id == hit.source_id && chapter.chat_id == hit.chat_id;
        if same {
            near.push(chapter.clone());
        }
        !same
    });
    near.sort_by_key(|chapter| (chapter.first - hit.first).abs());
    for (at, chapter) in near.into_iter().enumerate() {
        queue.insert(at, chapter);
    }
}

/// After misses, chapters seeded otherwise than the ones that missed are
/// tested first.
fn move_on(queue: &mut [Chapter], tried: &[Chapter]) {
    let missed: std::collections::BTreeSet<&String> = tried
        .iter()
        .rev()
        .take(relevance::BATCH * MOVE_ON)
        .flat_map(|chapter| &chapter.seeds)
        .collect();
    queue.sort_by_key(|chapter| chapter.seeds.iter().all(|seed| missed.contains(seed)));
}

/// What annotating the pool's chats would cost, when the service
/// annotates for this group.
async fn offer(run: &Run<'_>, pool: &Pool) -> Option<AnnotateOffer> {
    let mut chats: Vec<AnnotateChat> = Vec::new();
    for chapter in &pool.chapters {
        let Some(node) = &chapter.node else { continue };
        let chat = AnnotateChat {
            node: node.clone(),
            chat_id: chapter.chat_id.clone(),
        };
        if !chats.contains(&chat) {
            chats.push(chat);
        }
    }
    if chats.is_empty() {
        return None;
    }
    let server = crate::core::required_shared(run.configuration).ok()?;
    let selection = crate::shared::protocol::annotations::Selection {
        chats: Some(
            chats
                .iter()
                .map(|chat| crate::shared::protocol::annotations::ChatRef {
                    node_id: chat.node.clone(),
                    chat_id: chat.chat_id.clone(),
                })
                .collect(),
        ),
        ..Default::default()
    };
    let estimate = crate::shared::client::annotations::estimate(server, &selection)
        .await
        .ok()?;
    (estimate.to_annotate > 0).then(|| AnnotateOffer {
        chats,
        cost_usd: estimate.cost_usd,
        tokens: estimate.input_tokens + estimate.output_tokens,
    })
}

/// The search's coverage line.
pub(super) fn line(report: &SearchReport) -> String {
    if report.tested == 0 {
        return format!(
            "Read {} of {} chapters; stopped: {}",
            report.read, report.candidates, report.stopped
        );
    }
    format!(
        "Tested {} of {} candidate chapters; {} chapters in {} chats relevant; read {}; stopped: {}",
        report.tested,
        report.candidates,
        report.relevant,
        report.relevant_chats,
        report.read,
        report.stopped
    )
}

#[cfg(test)]
mod tests;
