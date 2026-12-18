//! Python text, header, citation and action checks; no action is performed.
use super::super::{Work, history::PeriodHistory};
use super::{Check, Result, period};
use mash_model::topic_icon::TopicIcon;
use mash_protocol::insights::reflection::{Action, Quote, Writeup};

pub(super) fn problem(value: &str, limit: usize, work: &Work<'_>) -> Result<Option<String>> {
    work.check()?;
    let mut length = 0;
    let mut blank = true;
    for ch in value.chars() {
        if length % 1024 == 0 {
            work.check()?;
        }
        length += 1;
        blank &= ch.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&ch);
    }
    Ok(if blank {
        Some("must not be blank.".to_owned())
    } else if length > limit {
        Some(format!("must be at most {limit} characters."))
    } else {
        None
    })
}

pub(super) fn citation_problem(
    quote: &Quote,
    history: &PeriodHistory<'_>,
    work: &Work<'_>,
) -> Result<Option<&'static str>> {
    if let Some(problem) = problem(&quote.quote, 200, work)? {
        return Ok(Some(if problem == "must not be blank." {
            "quote must not be blank."
        } else {
            "quote must be at most 200 characters."
        }));
    }
    let key = (
        quote.source_id.as_str(),
        quote.chat_id.as_str(),
        quote.message_id.as_str(),
    );
    let Some(message) = history.messages.get(&key) else {
        return Ok(Some("is not a message of this period."));
    };
    // Incremental windows permit cancellation during a large masked message.
    let needle = quote.quote.as_bytes();
    for (index, window) in message.content.as_bytes().windows(needle.len()).enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        if window == needle {
            return Ok(None);
        }
    }
    Ok(Some("quote is not in that message; copy its exact words."))
}

pub(super) fn header(
    writeup: &Writeup,
    history: &PeriodHistory<'_>,
    work: &Work<'_>,
) -> Result<Option<(&'static str, String)>> {
    let resolved = period::resolve(&writeup.period, work)?;
    if resolved.identity != history.period.identity {
        return Ok(Some((
            "period",
            "must be the period being saved.".to_owned(),
        )));
    }
    for (field, value) in [
        ("source_revision", writeup.source_revision.as_str()),
        ("generated_at", writeup.generated_at.as_str()),
    ] {
        if let Some(problem) = problem(value, 200, work)? {
            return Ok(Some((field, problem)));
        }
    }
    // Use the period parser for the same accepted timestamp grammar and offset rule.
    if crate::insights::dates::parse(&writeup.generated_at).is_none() {
        // The existing aware ISO parser also classifies a valid naive form
        // by adding an offset; date-only forms need their midnight clock.
        let value = &writeup.generated_at;
        let naive = crate::insights::dates::parse(&format!("{value}+00:00")).is_some()
            || crate::insights::dates::parse(&format!("{value}T00:00:00+00:00")).is_some();
        return Ok(Some((
            "generated_at",
            if naive {
                "generated_at must include a time zone offset."
            } else {
                "generated_at must be an RFC 3339 timestamp."
            }
            .to_owned(),
        )));
    }
    for (field, value) in [
        ("generated_by.agent", &writeup.generated_by.agent),
        ("generated_by.model", &writeup.generated_by.model),
    ] {
        if let Some(value) = value
            && let Some(problem) = problem(value, 200, work)?
        {
            return Ok(Some((field, problem)));
        }
    }
    Ok(None)
}

pub(super) fn suggested(field: &str, action: &Action, check: &mut Check<'_, '_>) -> Result<()> {
    // The Python action validator stops after the first error within an action.
    let invalid =
        match action {
            Action::Memory { statement } => {
                problem(statement, 500, check.work)?.map(|p| ("statement", p))
            }
            Action::Skill { name, body } => {
                let name_problem = problem(name, 64, check.work)?;
                if let Some(p) = name_problem {
                    Some(("name", p))
                } else if !name.bytes().enumerate().all(|(i, b)| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || (i > 0 && b == b'-')
                }) {
                    Some(("name", "must be lowercase words joined by -.".to_owned()))
                } else {
                    problem(body, 20_000, check.work)?.map(|p| ("body", p))
                }
            }
            Action::AgentsMd { path, diff } => {
                if let Some(p) = problem(path, 200, check.work)? {
                    Some(("path", p))
                } else if path.starts_with(['/', '\\'])
                    || path.split(['/', '\\']).any(|p| p == "..")
                    || path.rsplit(['/', '\\']).next() != Some("AGENTS.md")
                {
                    Some((
                        "path",
                        "must be a relative path to an AGENTS.md file.".to_owned(),
                    ))
                } else {
                    problem(diff, 20_000, check.work)?.map(|p| ("diff", p))
                }
            }
        };
    if let Some((leaf, problem)) = invalid {
        check.push(&format!("{field}.{leaf}"), &problem)?;
    }
    Ok(())
}

pub(super) fn icons(writeup: &Writeup, check: &mut Check<'_, '_>) -> Result<()> {
    let work = check.work;
    let mut icon = |field: String, value: Option<TopicIcon>| -> Result<()> {
        check.work.check()?;
        if value.is_some_and(|icon| !icon.known()) {
            check.push(
                &field,
                &format!("is not a topic icon; use one of: {}.", TopicIcon::names()),
            )?;
        }
        Ok(())
    };
    for (i, item) in writeup.topics.iter().enumerate() {
        icon(format!("topics[{i}].icon"), item.icon)?;
    }
    for (i, item) in writeup.observations.iter().enumerate() {
        icon(format!("observations[{i}].icon"), item.icon)?;
    }
    for (p, project) in writeup.projects.iter().enumerate() {
        work.check()?;
        for (i, item) in project.tendencies.iter().enumerate() {
            icon(format!("projects[{p}].tendencies[{i}].icon"), item.icon)?;
        }
    }
    for (i, item) in writeup.frictions.iter().enumerate() {
        icon(format!("frictions[{i}].icon"), item.icon)?;
        icon(format!("frictions[{i}].fix.icon"), item.fix.icon)?;
    }
    for (i, item) in writeup.automations.iter().enumerate() {
        icon(format!("automations[{i}].icon"), item.icon)?;
    }
    for (i, item) in writeup.questions.iter().enumerate() {
        icon(format!("questions[{i}].icon"), item.icon)?;
    }
    icon("time_pattern_icon".to_owned(), writeup.time_pattern_icon)?;
    if writeup.time_pattern.is_none() && writeup.time_pattern_icon.is_some() {
        check.push("time_pattern_icon", "must be null without time_pattern.")?;
    }
    Ok(())
}
