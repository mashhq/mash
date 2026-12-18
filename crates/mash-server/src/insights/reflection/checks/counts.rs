//! Canonical shares and repeat counts replace numbers supplied by a writer.
use super::super::{Work, history::PeriodHistory};
use super::{Result, bounds, sections, text};
use mash_protocol::insights::reflection::{Context, ProjectShare, Quote, Writeup};
use std::collections::{BTreeMap, BTreeSet};

fn quotes_cited(quotes: &[Quote], history: &PeriodHistory<'_>, work: &Work<'_>) -> Result<bool> {
    work.check()?;
    for quote in quotes {
        work.check()?;
        if !history
            .chats
            .contains_key(&(quote.source_id.as_str(), quote.chat_id.as_str()))
            || text::citation_problem(quote, history, work)?.is_some()
        {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(in super::super) fn still_cited(
    writeup: &Writeup,
    history: &PeriodHistory<'_>,
    work: &Work<'_>,
) -> Result<bool> {
    bounds::cited(writeup, history, work)?;
    for topic in &writeup.topics {
        work.check()?;
        for chat in &topic.chats {
            work.check()?;
            if !history
                .chats
                .contains_key(&(chat.source_id.as_str(), chat.chat_id.as_str()))
            {
                return Ok(false);
            }
        }
    }
    for area in &writeup.areas {
        work.check()?;
        for chat in &area.chats {
            work.check()?;
            if !history
                .chats
                .contains_key(&(chat.source_id.as_str(), chat.chat_id.as_str()))
            {
                return Ok(false);
            }
        }
    }
    for item in &writeup.observations {
        if !quotes_cited(&item.evidence, history, work)? {
            return Ok(false);
        }
    }
    for project in &writeup.projects {
        work.check()?;
        for item in &project.tendencies {
            if !quotes_cited(&item.evidence, history, work)? {
                return Ok(false);
            }
        }
    }
    for item in &writeup.frictions {
        if !quotes_cited(&item.evidence, history, work)? {
            return Ok(false);
        }
    }
    for item in &writeup.automations {
        if !quotes_cited(&item.evidence, history, work)? {
            return Ok(false);
        }
    }
    Ok(true)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "match Python integer division to a finite f64 before decimal rounding"
)]
fn share(numerator: usize, denominator: usize) -> Result<f64> {
    if denominator == 0 {
        return Ok(0.0);
    }
    let ratio = numerator as f64 / denominator as f64;
    // Both runtimes round the actual binary float to four decimal places,
    // including binary values just above or below a decimal halfway point.
    format!("{ratio:.4}").parse().map_err(|_| {
        super::Error::History(super::super::Error::InvalidDataset(
            "could not round reflection share",
        ))
    })
}

/// Mutates only Mash-owned numbers; callers discard a draft if work stops.
pub(in super::super) fn with_counts_and_shares(
    writeup: &mut Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    work: &Work<'_>,
) -> Result<()> {
    with_shares(writeup, history, facts, work)?;
    for item in &mut writeup.automations {
        work.check()?;
        if let Some((times, chats, _)) = sections::automations::repeat(facts, &item.based_on) {
            item.times = times;
            item.chats = chats;
        }
    }
    Ok(())
}

/// Serving saved prose updates its shares but preserves its original claims.
/// In particular a stale automation must not acquire today's repeat counts.
pub(in super::super) fn with_shares(
    writeup: &mut Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    work: &Work<'_>,
) -> Result<()> {
    bounds::admit(writeup, history, facts, work)?;
    let total = history.chats.len();
    for topic in &mut writeup.topics {
        work.check()?;
        let mut count = 0;
        for chat in &topic.chats {
            work.check()?;
            count += usize::from(
                history
                    .chats
                    .contains_key(&(chat.source_id.as_str(), chat.chat_id.as_str())),
            );
        }
        topic.share = Some(share(count, total)?);
    }
    // Python dict preserves the first position of a repeated project name.
    let mut names = Vec::new();
    let mut seen = BTreeSet::new();
    for project in &writeup.projects {
        work.check()?;
        if seen.insert(project.repository.as_str()) {
            names.push(project.repository.as_str());
        }
    }
    area_shares(&mut writeup.areas, history, &names, work)
}

/// A priorities section has no project-habits prose. Its project columns come
/// from the measured context, as in the released independent-section writer.
#[cfg(test)]
pub(in super::super) fn with_priority_shares(
    writeup: &mut Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    work: &Work<'_>,
) -> Result<()> {
    bounds::admit(writeup, history, facts, work)?;
    let names = facts
        .projects
        .iter()
        .map(|project| project.name.as_str())
        .collect::<Vec<_>>();
    area_shares(&mut writeup.areas, history, &names, work)
}

fn area_shares(
    areas: &mut [mash_protocol::insights::reflection::AreaTag],
    history: &PeriodHistory<'_>,
    names: &[&str],
    work: &Work<'_>,
) -> Result<()> {
    let total = history.chats.len();
    let mut by_project = BTreeMap::<&str, BTreeSet<_>>::new();
    for name in names {
        work.check()?;
        by_project.insert(*name, BTreeSet::new());
    }
    for (key, chat) in &history.chats {
        work.check()?;
        if let Some(name) = super::super::facts::repository_of(history, chat, work)?
            && let Some(chats) = by_project.get_mut(name.as_str())
        {
            chats.insert(*key);
        }
    }
    for area in areas {
        work.check()?;
        let mut keys = BTreeSet::new();
        for chat in &area.chats {
            work.check()?;
            let key = (chat.source_id.as_str(), chat.chat_id.as_str());
            if history.chats.contains_key(&key) {
                keys.insert(key);
            }
        }
        area.share = Some(share(keys.len(), total)?);
        let mut projects = Vec::with_capacity(names.len());
        for name in names {
            work.check()?;
            let chats = &by_project[name];
            let mut count = 0;
            for key in &keys {
                work.check()?;
                count += usize::from(chats.contains(key));
            }
            projects.push(ProjectShare {
                name: (*name).to_owned(),
                share: share(count, chats.len())?,
                chats: count as u64,
            });
        }
        area.projects = projects;
    }
    Ok(())
}
