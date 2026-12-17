//! Fetch chapters concurrently, then pack their dialogue into bounded model
//! batches. Independent batches share the question's model gate and purse.
use super::super::{answer::Item, extract, purse::Phase, reading, run::Run};
use super::pool::Chapter;
use crate::AppError;
use futures_util::{StreamExt, stream};

mod batches;

#[derive(Default)]
pub(super) struct Collected {
    pub items: Vec<Item>,
    pub tokens: (u64, u64),
    pub read: u64,
}

pub(super) async fn read(
    run: &Run<'_>,
    question: &str,
    focus: &str,
    chapters: &[Chapter],
) -> Result<Collected, AppError> {
    if run.model_stopped() {
        return Ok(Collected::default());
    }
    let pending: Vec<_> = chapters
        .iter()
        .enumerate()
        .map(|(index, chapter)| {
            let mut run = run.fork();
            async move { (index, reading::chapter(&mut run, chapter).await) }
        })
        .collect();
    let mut work = stream::iter(pending).buffer_unordered(4);
    let mut finished = Vec::new();
    let mut failed = None;
    while let Some((index, result)) = work.next().await {
        match result {
            Ok(found) => finished.push((index, found)),
            Err(error) => {
                run.stop_model();
                failed.get_or_insert(error);
            }
        }
    }
    // Do not drop a sibling's admitted exchange because another failed.
    // Its Meter must settle; the shared gate stops further admissions.
    if let Some(error) = failed {
        return Err(error);
    }
    finished.sort_by_key(|(index, _)| *index);
    let lines: Vec<Vec<Item>> = finished.into_iter().map(|(_, lines)| lines).collect();
    if run.model.is_none() {
        return Ok(Collected {
            read: lines.len() as u64,
            items: lines.into_iter().flatten().collect(),
            tokens: (0, 0),
        });
    }
    let pending: Vec<_> = batches::pack(&lines)
        .into_iter()
        .enumerate()
        .map(|(index, batch)| {
            let mut run = run.fork();
            async move {
                let result = if batch.items.is_empty() {
                    Ok(extract::Mapped {
                        read: true,
                        ..extract::Mapped::default()
                    })
                } else {
                    extract::map(
                        &mut run,
                        Phase::Read,
                        question,
                        focus,
                        None,
                        &batch.items,
                        batch.chapters,
                    )
                    .await
                };
                (index, batch.chapters, result)
            }
        })
        .collect();
    let mut work = stream::iter(pending).buffer_unordered(4);
    let mut finished = Vec::new();
    let mut failed = None;
    while let Some((index, chapters, result)) = work.next().await {
        match result {
            Ok(found) => finished.push((index, chapters, found)),
            Err(error) => {
                failed.get_or_insert(error);
            }
        }
    }
    // Settle already admitted siblings; a failure stops subsequent admissions.
    drop(work);
    if let Some(error) = failed {
        return Err(error);
    }
    finished.sort_by_key(|(index, _, _)| *index);
    let mut read = Collected::default();
    for (_, chapters, found) in finished {
        read.items.extend(found.items);
        read.tokens.0 += found.tokens.0;
        read.tokens.1 += found.tokens.1;
        if found.read {
            read.read += chapters as u64;
        }
    }
    keep_sources(&mut read, lines);
    Ok(read)
}

#[cfg(test)]
mod tests;

fn keep_sources(read: &mut Collected, lines: Vec<Vec<Item>>) {
    // Keep the source items a claim actually cites, including sources from
    // other chats in its batch. The reduce sees claims only, while citation
    // resolution can follow every handle back to its original message.
    let cited: std::collections::BTreeSet<_> = read
        .items
        .iter()
        .flat_map(|claim| claim.cites.iter().cloned())
        .collect();
    read.items.extend(
        lines
            .into_iter()
            .flatten()
            .filter(|item| cited.contains(&item.handle)),
    );
}
