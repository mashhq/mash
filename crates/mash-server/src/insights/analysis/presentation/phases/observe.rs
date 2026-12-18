//! Only observed selected dialogue contributes bins; gaps never invent units.
use super::{
    BTreeSet, Date, Error, Periods, Result, TimelineActivity, TimelineGap, TimelineGapLabel,
    TimelineInterval, TimelineOptions, View, Work, admit, bounded, timeline,
};

pub(super) fn end(start: Date, interval: &TimelineInterval) -> Result<Date> {
    let span = match interval {
        TimelineInterval::Day => jiff::Span::new().days(1),
        TimelineInterval::Week => jiff::Span::new().days(7),
        TimelineInterval::Month => jiff::Span::new().months(1),
    };
    start
        .checked_add(span)
        .ok()
        .filter(|date| date.year() <= 9999)
        .ok_or(Error::Invalid("unusable timeline period end"))
}

pub(super) fn selection(view: &View<'_>) -> Result<(f64, f64)> {
    let selection = &view.provenance.request.selection;
    let start = super::super::super::prepare::date_bound(selection.start.as_deref())
        .map_err(|_| Error::Invalid("invalid timeline selection start"))?
        .unwrap_or(f64::NEG_INFINITY);
    let end = super::super::super::prepare::date_bound(selection.end.as_deref())
        .map_err(|_| Error::Invalid("invalid timeline selection end"))?
        .unwrap_or(f64::INFINITY);
    Ok((start, end))
}

pub(super) fn periods(
    view: &View<'_>,
    options: &TimelineOptions,
    live: &mut usize,
    work: &Work<'_>,
) -> Result<(Periods, usize)> {
    let zone = timeline::zone(view)?;
    let (earliest, latest) = selection(view)?;
    let mut periods = Periods::new();
    let mut discarded = 0;
    for (index, member) in view.units.iter().enumerate() {
        work.check()?;
        let timestamps: BTreeSet<_> = member.timestamps.iter().copied().collect();
        for timestamp in timestamps {
            work.check()?;
            #[expect(
                clippy::cast_precision_loss,
                reason = "legacy datetime timestamp comparisons use binary64 milliseconds"
            )]
            let selected = earliest <= timestamp as f64 && (timestamp as f64) < latest;
            if !selected {
                continue;
            }
            let period = timeline::period(timestamp, &options.interval, &zone, work)
                .and_then(|start| end(start, &options.interval).map(|_| start));
            let start = match period {
                Ok(start) => start,
                Err(Error::Invalid(_)) => {
                    discarded += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            if !periods.contains_key(&start) {
                bounded(periods.len() + 1)?;
                admit(160, live, work)?;
            }
            let indices = periods.entry(start).or_default();
            if !indices.contains(&index) {
                admit(64, live, work)?;
                indices.insert(index);
            }
        }
    }
    Ok((periods, discarded))
}

pub(super) fn activity(
    view: &View<'_>,
    periods: &Periods,
    interval: &TimelineInterval,
    live: &mut usize,
    work: &Work<'_>,
) -> Result<(Vec<TimelineActivity>, Vec<TimelineGap>, usize)> {
    let mut activity = Vec::<TimelineActivity>::new();
    let mut gaps = Vec::new();
    let mut dated = BTreeSet::<usize>::new();
    for (start, indices) in periods {
        work.check()?;
        let start = start.to_string();
        let finish = end(
            start
                .parse()
                .map_err(|_| Error::Invalid("invalid derived period"))?,
            interval,
        )?
        .to_string();
        if let Some(previous) = activity.last().filter(|previous| previous.end < start) {
            admit(192, live, work)?;
            gaps.push(TimelineGap {
                start: previous.end.clone(),
                end: start.clone(),
                label: TimelineGapLabel::NoAnalysedConversations,
            });
        }
        let chats: BTreeSet<_> = indices
            .iter()
            .map(|index| {
                let reference = &view.units[*index].reference;
                (&reference.source_id, &reference.chat_id)
            })
            .collect();
        admit(256 + indices.len().saturating_mul(64), live, work)?;
        dated.extend(indices);
        activity.push(TimelineActivity {
            period: start,
            end: finish,
            unit_count: indices.len() as u64,
            chat_count: chats.len() as u64,
        });
    }
    Ok((activity, gaps, dated.len()))
}
