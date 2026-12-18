//! Lexical display selection; changes no fitted weights or assignments.
mod display;
mod sum;
pub(super) use sum::sum as sum_values;
#[cfg(test)]
mod tests;

#[cfg(test)]
use super::topics::matrix::Dense;
use super::topics::{Error, Result, Work, unicode};
use mash_protocol::insights::analysis::{Controls, TopicTerm};
use std::collections::BTreeSet;

fn validate(scores: &[f64], words: &[String], controls: &Controls) -> Result<()> {
    if scores.len() != words.len()
        || scores
            .iter()
            .any(|score| !score.is_finite() || *score < 0.0)
        || words.iter().any(String::is_empty)
        || !controls.keyword_diversity.is_finite()
        || !(0.0..=1.0).contains(&controls.keyword_diversity)
    {
        return Err(Error::Invalid("invalid display terms"));
    }
    Ok(())
}

/// Stable weight order, then lexical MMR with token-set Jaccard redundancy.
pub(super) fn ranked_terms(
    scores: &[f64],
    words: &[String],
    contents: &[String],
    controls: &Controls,
    limit: usize,
    work: &Work<'_>,
) -> Result<Vec<usize>> {
    work.check()?;
    validate(scores, words, controls)?;
    display::admit(words, contents, work)?;
    let allowed = display::mask(words, contents, controls, work)?;
    let mut order: Vec<_> = (0..scores.len())
        .filter(|index| scores[*index] > 0.0 && allowed[*index])
        .collect();
    order.sort_by(|left, right| scores[*right].total_cmp(&scores[*left]));
    work.check()?;
    if controls.keyword_diversity == 0.0 || order.len() < 2 {
        order.truncate(limit);
        return Ok(order);
    }
    let mut tokens = Vec::new();
    for index in &order {
        work.check()?;
        let folded = unicode::casefold(&words[*index], work)?;
        tokens.push(
            folded
                .split(super::prepare::python::space)
                .filter(|token| !token.is_empty())
                .map(str::to_owned)
                .collect::<BTreeSet<_>>(),
        );
    }
    let mut redundancy = vec![0.0_f64; order.len()];
    let mut used = vec![false; order.len()];
    let mut selected = Vec::new();
    let mut candidate = 0;
    for _ in 0..limit.min(order.len()) {
        work.check()?;
        selected.push(order[candidate]);
        used[candidate] = true;
        for (index, token) in tokens.iter().enumerate() {
            work.check()?;
            let intersection = token.intersection(&tokens[candidate]).count();
            let union = token.len() + tokens[candidate].len() - intersection;
            // Actual vectorizer words contain a token, hence nonempty unions.
            if union == 0 {
                return Err(Error::Invalid("empty display token set"));
            }
            redundancy[index] = redundancy[index].max(ratio(intersection, union));
        }
        let mut maximum = f64::NEG_INFINITY;
        for index in 0..order.len() {
            if !used[index] {
                let ranking = (1.0 - controls.keyword_diversity)
                    * (scores[order[index]] / scores[order[0]])
                    - controls.keyword_diversity * redundancy[index];
                if ranking > maximum {
                    maximum = ranking;
                    candidate = index;
                }
            }
        }
    }
    Ok(selected)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "token counts are bounded by admitted text"
)]
fn count(value: usize) -> f64 {
    value as f64
}

fn ratio(numerator: usize, denominator: usize) -> f64 {
    count(numerator) / count(denominator)
}

pub(super) fn terms(
    scores: &[f64],
    words: &[String],
    contents: &[String],
    controls: &Controls,
    work: &Work<'_>,
) -> Result<(Vec<String>, Vec<TopicTerm>)> {
    let order = ranked_terms(scores, words, contents, controls, 25, work)?;
    let total = sum::sum(scores, work)?;
    if !total.is_finite() {
        return Err(Error::Invalid("nonfinite display weight total"));
    }
    let keywords = order
        .iter()
        .take(6)
        .map(|index| words[*index].clone())
        .collect();
    let measured = if total > 0.0 {
        order
            .iter()
            .map(|index| TopicTerm {
                term: words[*index].clone(),
                weight: scores[*index] / total,
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok((keywords, measured))
}

/// Labels use topic share times term exclusivity, never relabel model weights.
#[cfg(test)]
pub(super) fn distinctive_labels(
    components: &Dense,
    words: &[String],
    contents: &[String],
    controls: &Controls,
    work: &Work<'_>,
) -> Result<Vec<String>> {
    work.check()?;
    if components.columns != words.len()
        || components.rows.checked_mul(components.columns) != Some(components.values.len())
    {
        return Err(Error::Invalid("display component dimensions"));
    }
    work.allocation(
        components
            .values
            .len()
            .saturating_mul(16)
            .saturating_add(components.columns.saturating_mul(16)),
    )?;
    let mut shares = Dense::zeros(components.rows, components.columns, work)?;
    let mut spread = vec![0.0; components.columns];
    for row in 0..components.rows {
        work.check()?;
        validate(components.row(row), words, controls)?;
        let total = sum::sum(components.row(row), work)?;
        if !total.is_finite() {
            return Err(Error::Invalid("nonfinite display component total"));
        }
        if total > 0.0 {
            for (column, value) in components.row(row).iter().enumerate() {
                let share = *value / total;
                shares.values[row * components.columns + column] = share;
                spread[column] += share;
            }
        }
    }
    let mut labels = Vec::new();
    for row in 0..shares.rows {
        work.check()?;
        let scores: Vec<_> = shares
            .row(row)
            .iter()
            .zip(&spread)
            .map(|(share, total)| {
                if *total > 0.0 {
                    share * (share / total)
                } else {
                    0.0
                }
            })
            .collect();
        let order = ranked_terms(&scores, words, contents, controls, 3, work)?;
        let label = order
            .iter()
            .map(|index| words[*index].as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        labels.push(if label.is_empty() {
            format!("Theme {}", row + 1)
        } else {
            label
        });
    }
    Ok(labels)
}

/// Strictly above 2.5 times an even share; equality is not broad.
#[cfg(test)]
pub(super) fn broad_topics(mixtures: &Dense, work: &Work<'_>) -> Result<Vec<bool>> {
    work.check()?;
    if mixtures.rows.checked_mul(mixtures.columns) != Some(mixtures.values.len()) {
        return Err(Error::Invalid("topic mixture dimensions"));
    }
    if mixtures
        .values
        .iter()
        .any(|value| !value.is_finite() || *value < 0.0)
    {
        return Err(Error::Invalid("invalid topic mixture"));
    }
    work.allocation(mixtures.columns.saturating_mul(8))?;
    let mut columns = vec![0.0; mixtures.columns];
    let total = sum::sum(&mixtures.values, work)?;
    if !total.is_finite() {
        return Err(Error::Invalid("nonfinite topic mixture total"));
    }
    if total <= 0.0 {
        return Ok(vec![false; mixtures.columns]);
    }
    for row in 0..mixtures.rows {
        work.check()?;
        for (column, value) in mixtures.row(row).iter().enumerate() {
            if !value.is_finite() || *value < 0.0 {
                return Err(Error::Invalid("invalid topic mixture"));
            }
            columns[column] += value;
        }
    }
    let threshold = 2.5 / count(mixtures.columns);
    Ok(columns
        .iter()
        .map(|column| column / total > threshold)
        .collect())
}
