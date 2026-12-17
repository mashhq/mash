//! Read independent chapters concurrently, within the question's shared
//! model gate and purse. Completion order never changes evidence order.
use super::super::{answer::Item, extract, purse::Phase, reading, run::Run};
use super::pool::Chapter;
use crate::AppError;
use futures_util::{StreamExt, stream};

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
    let pending: Vec<_> = chapters
        .iter()
        .enumerate()
        .map(|(index, chapter)| {
            let mut run = run.fork();
            async move { (index, one(&mut run, question, focus, chapter).await) }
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
    // Do not drop a sibling's admitted exchange because another failed.
    // Its Meter must settle; the shared gate stops further admissions.
    if let Some(error) = failed {
        return Err(error);
    }
    finished.sort_by_key(|(index, _)| *index);
    let mut read = Collected::default();
    for (_, found) in finished {
        read.items.extend(found.items);
        read.tokens.0 += found.tokens.0;
        read.tokens.1 += found.tokens.1;
        read.read += u64::from(found.read);
    }
    Ok(read)
}

async fn one(
    run: &mut Run<'_>,
    question: &str,
    focus: &str,
    chapter: &Chapter,
) -> Result<extract::Mapped, AppError> {
    if run.model_stopped() {
        return Ok(extract::Mapped::default());
    }
    let lines = match reading::chapter(run, chapter).await {
        Ok(lines) => lines,
        Err(error) => {
            run.stop_model();
            return Err(error);
        }
    };
    if run.model.is_none() || lines.is_empty() {
        return Ok(extract::Mapped {
            items: lines,
            read: true,
            ..extract::Mapped::default()
        });
    }
    let batch: Vec<&Item> = lines.iter().collect();
    extract::map(run, Phase::Read, question, focus, None, &batch).await
}
