//! Folders whose chats ran under repository addresses that are not one
//! project. Mash joins a renamed repository by itself only when its name or
//! owner carried over; anything else is shown here, with what joins it.
use super::{Check, Finding, State};
use crate::config::ResolvedConfig;
use crate::projects::{Case, List};

/// The most folders a report names; the rest are counted.
const SHOWN: usize = 5;

pub(super) async fn cases(configuration: &ResolvedConfig) -> Vec<Finding> {
    let Some(shared) = configuration.shared.as_ref() else {
        return Vec::new();
    };
    match crate::shared::client::projects::list(shared, &List::default()).await {
        Ok(listing) => findings(&listing.cases),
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
                    "If they are one project, ask an agent connected to Mash to join them: its projects tool with action join, identifier {{\"kind\":\"repository\",\"address\":\"{}\"}}, project {}. If not, nothing needs doing.",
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
