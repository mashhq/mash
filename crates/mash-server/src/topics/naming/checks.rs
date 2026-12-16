//! The checks of what naming and grouping return: every topic named once,
//! plainly, in English alone and in whole sentences; every topic placed in
//! one group; and duplicates named among a group's own members.
use super::{
    ASKED_DESCRIPTION, DESCRIPTION, Group, GroupingDraft, Name, NamingDraft, TITLE, ToName,
};
use crate::annotations::writer::{misworded, wording};
use std::collections::{HashMap, HashSet};

/// A title or description's problem, if it has one.
fn text_problem(text: &str, field: &str, range: (usize, usize)) -> Option<String> {
    let length = text.chars().count();
    if length < range.0 || length > range.1 {
        return Some(format!(
            "{field}: {length} characters; write {} to {}.",
            range.0, range.1
        ));
    }
    if text.contains(['\n', '\r', '`', '*', '#', '[', ']', '"']) {
        return Some(format!(
            "{field}: plain text only, without line breaks, quotation marks or markdown."
        ));
    }
    if text.contains("://") || text.contains("~/") || text.starts_with('/') {
        return Some(format!("{field}: never a link or a path."));
    }
    None
}

/// A name as written, its translation cut off and its description given
/// its full stop, with every problem it still has: plain text of the right
/// length, in English alone, a description a whole sentence, and a title
/// naming one subject where the phrases are loosely alike.
fn check_name(
    (title, description): (&str, &str),
    at: &str,
    loose: bool,
    problems: &mut Vec<String>,
) -> Name {
    let title = wording::untranslated(title.trim())
        .trim_end_matches(['.', '!', '?', ',', ';', ':'])
        .trim()
        .to_owned();
    let mut description = wording::finished(wording::untranslated(description.trim()));
    if description.chars().count() > DESCRIPTION
        && let Some(cut) = wording::clause_cut(&description, ASKED_DESCRIPTION)
    {
        description = cut;
    }
    if let Some(problem) = text_problem(&title, &format!("{at}.title"), (2, TITLE)) {
        problems.push(problem);
    } else if title.split_whitespace().count() > 8 {
        problems.push(format!("{at}.title: at most eight words."));
    }
    if let Some(problem) = text_problem(
        &description,
        &format!("{at}.description"),
        (20, DESCRIPTION),
    ) {
        problems.push(problem);
    }
    if !description.ends_with(['.', '!', '?']) || wording::dangling(&description) {
        problems.push(format!(
            "{at}.description: write a whole sentence, ending with a full stop; this one ends {:?}.",
            description
                .chars()
                .rev()
                .take(30)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>()
        ));
    }
    problems.extend(misworded(&format!("{at}.title"), &title));
    problems.extend(misworded(&format!("{at}.description"), &description));
    if loose && joins_two(&title) {
        problems.push(format!(
            "{at}.title: its phrases share no second subject; name the one most of them share, without and, and leave the rest out of the description."
        ));
    }
    Name { title, description }
}

/// Whether a title names two subjects joined with and.
fn joins_two(title: &str) -> bool {
    title
        .split_whitespace()
        .any(|word| word.eq_ignore_ascii_case("and") || word == "&")
}

fn distinct(names: &[&Name], problems: &mut Vec<String>) {
    let mut seen = HashSet::new();
    for name in names {
        if !seen.insert(name.title.to_lowercase()) {
            problems.push(format!(
                "title {:?} is used twice; give each its own.",
                name.title
            ));
        }
    }
}

pub(super) fn check_names(
    draft: &NamingDraft,
    asked: &[ToName],
) -> Result<HashMap<String, Name>, String> {
    let mut problems = Vec::new();
    let mut names = HashMap::new();
    let ids: Vec<&String> = asked.iter().map(|topic| &topic.id).collect();
    for (index, item) in draft.topics.iter().enumerate() {
        let at = format!("topics[{index}]");
        let Some(topic) = asked.iter().find(|topic| topic.id == item.id) else {
            problems.push(format!(
                "{at}.id: {:?} is not a group of the input.",
                item.id
            ));
            continue;
        };
        let name = check_name(
            (&item.title, &item.description),
            &at,
            topic.loose,
            &mut problems,
        );
        if names.insert(item.id.clone(), name).is_some() {
            problems.push(format!("{at}.id: {} is named twice.", item.id));
        }
    }
    for id in ids {
        if !names.contains_key(id.as_str()) {
            problems.push(format!("topics: name group {id} too."));
        }
    }
    distinct(&names.values().collect::<Vec<_>>(), &mut problems);
    if problems.is_empty() {
        Ok(names)
    } else {
        Err(problems.join("\n"))
    }
}

/// The fewest and most groups a request for `want` may return: Clio's
/// half to one and a half times, never more than the topics.
pub(crate) fn bounds(want: usize, topics: usize) -> (usize, usize) {
    let low = want.div_ceil(2).max(1).min(topics);
    let high = (want * 3).div_ceil(2).max(low).min(topics);
    (low, high)
}

pub(super) fn check_groups(
    draft: &GroupingDraft,
    (ids, titles): (&[String], &[String]),
    want: usize,
) -> Result<Vec<Group>, String> {
    let mut problems = Vec::new();
    let (low, high) = bounds(want, ids.len());
    if draft.groups.len() < low || draft.groups.len() > high {
        problems.push(format!(
            "groups: {} groups; make between {low} and {high}.",
            draft.groups.len()
        ));
    }
    let mut placed: HashMap<&str, usize> = HashMap::new();
    let mut groups = Vec::new();
    for (index, item) in draft.groups.iter().enumerate() {
        let at = format!("groups[{index}]");
        let name = check_name((&item.title, &item.description), &at, false, &mut problems);
        if item.members.len() > 1
            && titles
                .iter()
                .any(|title| title.eq_ignore_ascii_case(&name.title))
        {
            problems.push(format!(
                "{at}.title: {:?} is a topic's own name; name what its topics share.",
                name.title
            ));
        }
        for member in &item.members {
            if !ids.contains(member) {
                problems.push(format!(
                    "{at}.members: {member:?} is not a topic of the input."
                ));
            } else if let Some(other) = placed.insert(member, index) {
                problems.push(format!(
                    "{at}.members: {member} is already in groups[{other}]; put each topic in one group."
                ));
            }
        }
        for set in &item.same {
            if set.len() < 2 || set.iter().any(|member| !item.members.contains(member)) {
                problems.push(format!(
                    "{at}.same: name two or more of the group's own members in each set."
                ));
            }
        }
        groups.push(Group {
            name,
            members: item.members.clone(),
            same: item.same.clone(),
        });
    }
    distinct(
        &groups.iter().map(|group| &group.name).collect::<Vec<_>>(),
        &mut problems,
    );
    // A topic left out of every group stands alone, carried up as it is.
    for (id, title) in ids
        .iter()
        .zip(titles.iter().map(Some).chain(std::iter::repeat(None)))
    {
        if !placed.contains_key(id.as_str()) {
            groups.push(Group {
                name: Name {
                    title: title.cloned().unwrap_or_else(|| id.clone()),
                    description: String::new(),
                },
                members: vec![id.clone()],
                same: Vec::new(),
            });
        }
    }
    if problems.is_empty() {
        Ok(groups)
    } else {
        Err(problems.join("\n"))
    }
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
