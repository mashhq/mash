use super::super::super::facts::repository_of;
use super::{Check, Context, PeriodHistory, Result, Writeup};
use std::collections::BTreeMap;

pub(super) fn validate(
    writeup: &Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    check: &mut Check<'_, '_>,
) -> Result<()> {
    // Preserve the Python outer check callback's ordering: simple field
    // failures precede the project's deferred membership/citation problems.
    for (index, project) in writeup.projects.iter().enumerate() {
        check.work.check()?;
        let field = format!("projects[{index}].tendencies");
        check.count(&field, project.tendencies.len(), 1, 2)?;
        for (position, tendency) in project.tendencies.iter().enumerate() {
            check.text(&format!("{field}[{position}].title"), &tendency.title, 90)?;
            check.text(
                &format!("{field}[{position}].detail"),
                &tendency.detail,
                240,
            )?;
        }
    }
    let mut expected = BTreeMap::<&str, usize>::new();
    let mut written = BTreeMap::<&str, usize>::new();
    let mut names = String::new();
    for project in &facts.projects {
        check.work.check()?;
        *expected.entry(&project.name).or_default() += 1;
        if !names.is_empty() {
            names.push_str(", ");
        }
        names.push_str(&project.name);
    }
    for project in &writeup.projects {
        check.work.check()?;
        *written.entry(&project.repository).or_default() += 1;
    }
    let mut matching = written.len() == expected.len();
    for (actual, wanted) in written.iter().zip(&expected) {
        check.work.check()?;
        matching &= actual == wanted && *actual.1 <= 1;
    }
    if !matching {
        if names.is_empty() {
            names.push_str("none");
        }
        check.push(
            "projects",
            &format!("must hold one item for each of the context's projects ({names})."),
        )?;
    }
    for (index, project) in writeup.projects.iter().enumerate() {
        check.work.check()?;
        for (position, tendency) in project.tendencies.iter().enumerate() {
            let field = format!("projects[{index}].tendencies[{position}].evidence");
            check.evidence(&field, &tendency.evidence, history)?;
            for (place, quote) in tendency.evidence.iter().enumerate() {
                check.work.check()?;
                if let Some(chat) = history
                    .chats
                    .get(&(quote.source_id.as_str(), quote.chat_id.as_str()))
                    && repository_of(history, chat, check.work)?.as_deref()
                        != Some(&project.repository)
                {
                    check.push(
                        &format!("{field}[{place}]"),
                        &format!("is not from a chat in {}.", project.repository),
                    )?;
                }
            }
        }
    }
    Ok(())
}
