//! Remove only the client files that Mash creates.
use super::{Content, Item, Kept, Outcome, Request, Target, present, remove, size};
use std::path::{Path, PathBuf};

/// The files and directories to remove, removed when `request.apply`, and
/// what stays in Mash's directory.
pub(super) fn files(
    target: &Target,
    search_data: &[PathBuf],
    request: Request,
) -> (Vec<Item>, Vec<Kept>) {
    let home = &target.home;
    let mut items = vec![
        (Content::Models, vec![target.models.clone()]),
        (
            Content::Dashboard,
            vec![home.join("dashboard.env"), home.join("dashboard.log")],
        ),
        (Content::HookState, vec![home.join("recall")]),
        (Content::AgentPlugin, vec![home.join("plugin")]),
        (Content::Configuration, configuration(&target.config)),
        (
            Content::ClientState,
            vec![
                target.state.join("ingestion"),
                target.state.join("ingestion.watch-lock"),
                target.state.join("dashboard-projects.json"),
                target.runtime.clone(),
            ],
        ),
        (Content::Tokens, vec![home.join("node.env")]),
        (
            Content::UsageLog,
            family(&crate::usage::path_for(&target.config)),
        ),
    ];
    items.extend(
        search_data
            .iter()
            .map(|directory| (Content::SearchData, vec![directory.clone()])),
    );

    let mut removed = Vec::new();
    let mut listed = Vec::new();
    for (content, members) in items {
        let members: Vec<PathBuf> = members.into_iter().filter(|path| present(path)).collect();
        let Some(path) = members.first().cloned() else {
            continue;
        };
        let mut item = Item {
            content,
            path,
            bytes: members.iter().map(|path| size(path)).sum(),
            outcome: Outcome::Planned,
            members,
        };
        if request.apply {
            item.outcome = match item
                .members
                .iter()
                .try_for_each(|path| remove(path, &target.user))
            {
                Ok(()) => Outcome::Removed,
                Err(message) => Outcome::Failed { message },
            };
        }
        removed.extend(item.members.iter().cloned());
        listed.push(item);
    }

    // Whatever else is in Mash's directory was not created by these commands
    // (a shared server's data, a backup made by hand), so it stays.
    let mut others: Vec<PathBuf> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !removed.contains(path))
        .collect();
    others.sort();
    if others.is_empty() && request.apply {
        // Only an empty directory goes; a failed step above leaves it.
        let _ = std::fs::remove_dir(home);
    }
    let kept = others
        .into_iter()
        .map(|path| Kept {
            path: Some(path),
            reason: "Not created by Mash's local commands, so it is left in place.".to_owned(),
        })
        .collect();
    (listed, kept)
}

/// The configuration and the copy `mash init --force` keeps of the one it
/// replaced. A backup made by hand beside them is not Mash's to delete.
fn configuration(path: &Path) -> Vec<PathBuf> {
    let mut previous = path.as_os_str().to_owned();
    previous.push(".previous");
    vec![path.to_path_buf(), previous.into()]
}

/// SQLite owns these exact journal names for the client usage log.
fn family(path: &Path) -> Vec<PathBuf> {
    ["", "-wal", "-shm"]
        .into_iter()
        .map(|suffix| {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            name.into()
        })
        .collect()
}
