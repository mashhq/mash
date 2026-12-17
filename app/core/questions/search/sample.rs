//! How-often questions over chats themselves: a uniform random sample of
//! the scope's chats, each tested whole by the cheap relevance test, and
//! the share that passed with its 95% Wilson interval. Best-first search
//! never gives shares: it is biased toward hits by design. The sample is
//! drawn from the plan's digest, so the same question samples the same
//! chats while history is unchanged.
use super::super::answer::{Item, SearchReport, Tested};
use super::super::lookups::text;
use super::super::run::Run;
use super::super::steps::Ask;
use super::Read;
use super::pool::{Chapter, Pool};
use super::relevance;
use crate::AppError;
use std::collections::BTreeMap;

/// Chats sampled, and chats the sample is drawn from at most.
const SAMPLE: usize = 60;
const POPULATION: u32 = 5_000;

pub(super) async fn pool(
    run: &mut Run<'_>,
    ask: &Ask<'_>,
    pinned: Option<Vec<crate::analytics::ChatRef>>,
) -> Result<Pool, AppError> {
    let mut scope = run.scope.clone();
    if let Some(chats) = pinned {
        scope.chats = Some(chats);
    }
    let chats = run
        .query(
            super::super::statements::LATEST_CHATS.into(),
            BTreeMap::new(),
            Some(scope),
            POPULATION,
        )
        .await?;
    let mut all: Vec<Chapter> = chats
        .rows
        .iter()
        .filter_map(|row| {
            Some(Chapter {
                source_id: text(&chats, row, "source_id")?,
                chat_id: text(&chats, row, "id")?,
                node: text(&chats, row, "node"),
                message_id: String::new(),
                first: 0,
                last: i64::MAX,
                seeds: vec!["sample".into()],
                score: 0.0,
            })
        })
        .collect();
    let population = all.len();
    let seed = u64::from_str_radix(&ask.plan.digest()[..16], 16).unwrap_or(1) | 1;
    shuffle(&mut all, seed);
    all.truncate(SAMPLE);
    let mut seeds = vec!["sample".into()];
    seeds.push(format!("of {population} chats"));
    Ok(Pool {
        chapters: all,
        revision: Some(chats.provenance.source_revision.clone()),
        seeds,
    })
}

/// A Fisher–Yates shuffle driven by a fixed xorshift sequence.
fn shuffle<T>(items: &mut [T], mut state: u64) {
    for index in (1..items.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let other = usize::try_from(state % (index as u64 + 1)).unwrap_or(0);
        items.swap(index, other);
    }
}

pub(super) async fn read(
    run: &mut Run<'_>,
    question: &str,
    focus: &str,
    pool: Pool,
) -> Result<Read, AppError> {
    let mut report = SearchReport {
        candidates: pool.chapters.len() as u64,
        tested: 0,
        relevant: 0,
        relevant_chats: 0,
        read: 0,
        stopped: "exhausted".into(),
        tests: Vec::new(),
    };
    let mut items: Vec<Item> = Vec::new();
    for batch in pool.chapters.chunks(relevance::BATCH) {
        let refs: Vec<&Chapter> = batch.iter().collect();
        let texts = super::super::reading::shown(run, &refs, relevance::SHOWN).await?;
        let shown: Vec<(&Chapter, String)> = refs.into_iter().zip(texts).collect();
        let Some(verdicts) = relevance::test(run, question, focus, &shown).await? else {
            report.stopped = "budget".into();
            break;
        };
        for ((chapter, said), relevant) in shown.iter().zip(&verdicts) {
            report.tests.push(Tested {
                source_id: chapter.source_id.clone(),
                chat_id: chapter.chat_id.clone(),
                chapter: chapter.message_id.clone(),
                seeds: chapter.seeds.clone(),
                relevant: *relevant,
            });
            if *relevant {
                report.relevant += 1;
                let item = run.item(Item {
                    kind: "sampled".into(),
                    text: said.clone(),
                    source_id: chapter.source_id.clone(),
                    node: chapter.node.clone(),
                    chat_id: Some(chapter.chat_id.clone()),
                    ..super::super::lookups::blank()
                });
                items.push(item);
            }
        }
        report.tested += batch.len() as u64;
    }
    report.relevant_chats = report.relevant;
    let mut figures = Vec::new();
    if report.tested > 0 {
        let (share, low, high) = wilson(report.relevant, report.tested);
        for (label, value) in [
            ("share of sampled chats", share),
            ("lower bound, 95%", low),
            ("upper bound, 95%", high),
        ] {
            figures.push(run.figure(
                &format!("{label}: {focus}"),
                (value * 1000.0).round() / 10.0,
                "per cent",
            ));
        }
        #[expect(clippy::cast_precision_loss, reason = "a sample's size")]
        let sampled = report.tested as f64;
        figures.push(run.figure("chats sampled", sampled, "chats"));
    }
    Ok(Read {
        items,
        figures,
        report,
        tokens: (0, 0),
        annotate: None,
        coverage: Vec::new(),
    })
}

/// The share and its 95% Wilson score interval.
pub(super) fn wilson(hits: u64, tested: u64) -> (f64, f64, f64) {
    #[expect(clippy::cast_precision_loss, reason = "counts of a sample")]
    let (n, p) = (tested as f64, hits as f64 / tested as f64);
    let z = 1.96_f64;
    let centre = (p + z * z / (2.0 * n)) / (1.0 + z * z / n);
    let half = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt() / (1.0 + z * z / n);
    (p, (centre - half).max(0.0), (centre + half).min(1.0))
}
