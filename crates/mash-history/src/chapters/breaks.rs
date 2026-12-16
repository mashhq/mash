//! Where chapters start: long pauses first, then the deepest similarity dips.
use super::Boundary;
use super::units::{Unit, mean};
use std::collections::BTreeMap;

/// A chat needs this many turns for chapters.
pub(super) const ELIGIBLE_TURNS: usize = 12;
/// A shorter chat of at most this many turns ...
pub(super) const RUN_TURNS: usize = 2;
/// ... with at least this many agent messages is divided by those messages.
pub(super) const RUN_MESSAGES: usize = 20;
/// The person was away this long: four hours, in milliseconds.
const PAUSE: i64 = 4 * 60 * 60 * 1000;

/// One set of rules: turn chapters, or message chapters for long runs.
pub(super) struct Rules {
    /// Units averaged on each side of a possible break.
    window: usize,
    /// A break's similarity must be at most this many standard deviations
    /// from the chat's own mean.
    dip: f64,
    /// Fewest units in a chapter.
    shortest: usize,
    /// At most `most` chapters, and at most one per `per` units.
    most: usize,
    per: usize,
    /// Whether long pauses start chapters.
    pauses: bool,
    /// Whether a turn of confirmations alone may not start a chapter.
    confirmations: bool,
}

pub(super) const TURNS: Rules = Rules {
    window: 2,
    dip: -0.5,
    shortest: 2,
    most: 20,
    per: 4,
    pauses: true,
    confirmations: true,
};

pub(super) const MESSAGES: Rules = Rules {
    window: 5,
    dip: -1.0,
    shortest: 5,
    most: 10,
    per: 15,
    pauses: false,
    confirmations: false,
};

/// A place between two units where a chapter may start.
struct Gap {
    /// The unit that would start the chapter.
    index: usize,
    /// How long the person was away, in milliseconds.
    idle: Option<i64>,
    /// The similarity across the gap, as standard deviations from the mean.
    z: Option<f64>,
    /// How far it falls below its neighbouring peaks, the same way.
    depth: Option<f64>,
}

/// The units that start a chapter, after the first, with what started each.
pub(super) fn cuts(units: &[Unit], rules: &Rules) -> Vec<(usize, Boundary)> {
    let count = units.len();
    let allowed = rules.most.min((count / rules.per).max(1)) - 1;
    let gaps = gaps(units, rules.window);
    let mut cuts = BTreeMap::new();
    if rules.pauses {
        let mut pauses = gaps
            .iter()
            .filter_map(|gap| Some((gap.idle.filter(|idle| *idle >= PAUSE)?, gap.index)))
            .collect::<Vec<_>>();
        // Longest first; equal pauses in chat order.
        pauses.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, index) in pauses {
            if cuts.len() < allowed && fits(&cuts, count, index, rules.shortest.min(2)) {
                cuts.insert(index, Boundary::Pause);
            }
        }
    }
    let mut dips = gaps
        .iter()
        .filter(|gap| gap.z.is_some_and(|z| z <= rules.dip))
        .filter_map(|gap| Some((gap.depth?, gap.index)))
        .collect::<Vec<_>>();
    // Deepest first; equal depths latest first, as the tuned prototype did.
    dips.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
    for (_, index) in dips {
        if cuts.len() < allowed
            && !cuts.contains_key(&index)
            && !(rules.confirmations && units[index].confirmation)
            && fits(&cuts, count, index, rules.shortest)
        {
            cuts.insert(index, Boundary::Shift);
        }
    }
    cuts.into_iter().collect()
}

/// Whether a chapter starting at `index` leaves `size` units on each side
/// before the nearest chapter start or the chat's ends.
fn fits(cuts: &BTreeMap<usize, Boundary>, count: usize, index: usize, size: usize) -> bool {
    let before = cuts.range(..index).next_back().map_or(0, |(at, _)| *at);
    let after = cuts.range(index + 1..).next().map_or(count, |(at, _)| *at);
    index - before >= size && after - index >= size
}

/// Every gap between units with its pause and, where both sides have
/// vectors, its similarity dip.
fn gaps(units: &[Unit], window: usize) -> Vec<Gap> {
    let mut gaps = (1..units.len())
        .map(|index| Gap {
            index,
            idle: units[index]
                .start
                .zip(units[index - 1].end)
                .map(|(start, end)| start - end),
            z: None,
            depth: None,
        })
        .collect::<Vec<_>>();
    let similarities = gaps
        .iter()
        .filter_map(|gap| {
            let before = mean(
                units[gap.index.saturating_sub(window)..gap.index]
                    .iter()
                    .map(|unit| &unit.vector),
            );
            let after = mean(
                units[gap.index..(gap.index + window).min(units.len())]
                    .iter()
                    .map(|unit| &unit.vector),
            );
            let (before, after) = (before?, after?);
            (before.len() == after.len()).then(|| {
                (
                    gap.index,
                    before.iter().zip(&after).map(|(a, b)| a * b).sum::<f64>(),
                )
            })
        })
        .collect::<Vec<(usize, f64)>>();
    let depths = similarities
        .iter()
        .enumerate()
        .map(|(position, &(_, similarity))| {
            let peak = |range: &mut dyn Iterator<Item = &(usize, f64)>| {
                let mut peak = similarity;
                for &(_, next) in range {
                    if next < peak {
                        break;
                    }
                    peak = next;
                }
                peak - similarity
            };
            peak(&mut similarities[..position].iter().rev())
                + peak(&mut similarities[position + 1..].iter())
        })
        .collect::<Vec<_>>();
    let (similarity_mean, similarity_spread) =
        spread(similarities.iter().map(|(_, similarity)| *similarity));
    let (depth_mean, depth_spread) = spread(depths.iter().copied());
    let first = gaps.first().map_or(0, |gap| gap.index);
    for (&(index, similarity), depth) in similarities.iter().zip(depths) {
        let gap = &mut gaps[index - first];
        gap.z = Some((similarity - similarity_mean) / similarity_spread);
        gap.depth = Some((depth - depth_mean) / depth_spread);
    }
    gaps
}

/// Mean and population standard deviation. A spread below a billionth is
/// rounding, not a difference in meaning: it stays a billionth, so alike
/// values score about zero instead of rounding error becoming a dip.
fn spread(values: impl Iterator<Item = f64> + Clone) -> (f64, f64) {
    let count = values.clone().count();
    if count == 0 {
        return (0.0, 1.0);
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a chat's gap count is far below 2^52"
    )]
    let count = count as f64;
    let mean = values.clone().sum::<f64>() / count;
    let deviation = (values.map(|value| (value - mean).powi(2)).sum::<f64>() / count).sqrt();
    (mean, deviation.max(1e-9))
}
