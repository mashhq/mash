//! Folders whose chats ran under repository addresses that are not one
//! project. Mash joins a renamed repository by itself only when its name or
//! owner carried over; anything else is shown here, with what joins it.
use super::{Check, Finding, State};
use crate::config::ResolvedConfig;
use crate::projects::{Case, Key, Kind, List, Project};

/// The most folders a report names; the rest are counted.
const SHOWN: usize = 5;

pub(super) async fn cases(configuration: &ResolvedConfig) -> Vec<Finding> {
    let Some(shared) = configuration.shared.as_ref() else {
        return Vec::new();
    };
    match crate::shared::client::projects::list(shared, &List::default()).await {
        Ok(listing) => {
            let mut found = findings(&listing.cases);
            found.extend(moved(&listing.projects, &shared.node_id, |path| {
                std::path::Path::new(path).exists()
            }));
            found
        }
        Err(error) => vec![
            Finding::found(
                Check::Projects,
                State::Warning,
                "Projects could not be read from the service.",
            )
            .cause(error.error.message),
        ],
    }
}

/// Folders of this machine that records are saved under and that are no
/// longer here: moved, renamed or deleted. `exists` asks the file system.
pub(super) fn moved(
    projects: &[Project],
    node: &str,
    exists: impl Fn(&str) -> bool,
) -> Vec<Finding> {
    projects
        .iter()
        .filter(|project| project.records > 0)
        .filter_map(|project| {
            let key = Key::of_label(&project.key)?;
            (key.kind == Kind::Folder && key.node == node && !exists(&key.value)).then(|| {
                let records = match project.records {
                    1 => "1 record is".to_owned(),
                    count => format!("{count} records are"),
                };
                Finding::found(
                    Check::Projects,
                    State::Warning,
                    format!(
                        "{records} saved under the folder {}, which is no longer on this machine.",
                        key.value
                    ),
                )
                .cause("A session in the folder's new place does not recall them.")
                .repair(format!(
                    "If the folder moved, ask an agent connected to Mash to link it: its projects tool with action join, identifier {{\"kind\":\"folder\",\"node_id\":\"{node}\",\"path\":\"{}\"}} and project the folder it is now (or its repository's address). To file the records somewhere else instead, action move with from {{\"kind\":\"local_project\",\"path\":\"{}\"}} and to; it previews before anything moves.",
                    key.value, key.value
                ))
            })
        })
        .take(SHOWN)
        .collect()
}

pub(super) fn findings(cases: &[Case]) -> Vec<Finding> {
    let mut found: Vec<Finding> = cases
        .iter()
        .take(SHOWN)
        .filter_map(|case| {
            // The newest chat's project is the folder's current one.
            let (current, earlier) = case.projects.split_last()?;
            let names: Vec<&str> = earlier.iter().map(|seen| seen.key.as_str()).collect();
            let records: u64 = earlier.iter().map(|seen| seen.records).sum();
            let saved = match records {
                0 => String::new(),
                1 => " 1 record is saved under an earlier one and is not recalled here.".into(),
                count => format!(
                    " {count} records are saved under the earlier ones and are not recalled here."
                ),
            };
            Some(
                Finding::found(
                    Check::Projects,
                    State::Warning,
                    format!(
                        "The folder {} on {} has chats under {} and now {}.{saved}",
                        case.folder,
                        case.node_id,
                        names.join(", "),
                        current.key
                    ),
                )
                .cause("The repository's name and owner both changed, so Mash did not take it for a rename.")
                .repair(format!(
                    "If they are one project, ask an agent connected to Mash to link them: its projects tool with action join, identifier {{\"kind\":\"repository\",\"address\":\"{}\"}} and project {{\"kind\":\"repository\",\"address\":\"{}\"}}. If not, nothing needs doing.",
                    names.first().copied().unwrap_or_default(),
                    current.key
                )),
            )
        })
        .collect();
    if cases.len() > SHOWN {
        found.push(Finding::found(
            Check::Projects,
            State::Warning,
            format!(
                "{} more folders have chats under addresses that are not one project; the projects tool lists them.",
                cases.len() - SHOWN
            ),
        ));
    }
    found
}
