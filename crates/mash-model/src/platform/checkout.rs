//! The Git checkout a directory belongs to, read with the user's own `git`.
use std::path::Path;
use std::time::Duration;

/// The most other remotes a checkout reports.
pub const REMOTES: usize = 8;

/// A checkout's top directory, its remotes and, for a linked worktree, the
/// main checkout it belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checkout {
    pub toplevel: String,
    /// The address of the `origin` remote.
    pub origin: Option<String>,
    /// The top directory of the main checkout, when this one is a linked
    /// worktree of it (`git worktree add`).
    pub main: Option<String>,
    /// The addresses of the other remotes, at most [`REMOTES`].
    pub remotes: Vec<String>,
}

/// The checkout holding `directory`, or none when it is not in one, `git` is
/// missing or it does not answer within a second.
pub async fn of(directory: &Path) -> Option<Checkout> {
    let toplevel = git(directory, &["rev-parse", "--show-toplevel"]).await?;
    let top = Path::new(&toplevel);
    // Every worktree shares the main checkout's Git directory.
    let common = git(
        top,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .await;
    let main = common
        .as_deref()
        .and_then(|common| main_of(common, &toplevel));
    let configured = git(top, &["config", "--get-regexp", r"^remote\..*\.url$"]).await;
    let (origin, remotes) = remotes(configured.as_deref().unwrap_or_default());
    Some(Checkout {
        toplevel,
        origin,
        main,
        remotes,
    })
}

/// The main checkout a shared Git directory belongs to, when it is not this
/// checkout's own. A bare repository has none.
fn main_of(common: &str, toplevel: &str) -> Option<String> {
    let common = Path::new(common);
    if common.file_name()? != ".git" {
        return None;
    }
    let main = common.parent()?.to_str()?;
    (Path::new(main) != Path::new(toplevel)).then(|| main.to_owned())
}

/// `origin`'s address and the other remotes', from `git config`'s lines of
/// `remote.NAME.url ADDRESS`.
fn remotes(configured: &str) -> (Option<String>, Vec<String>) {
    let mut origin = None;
    let mut others = Vec::new();
    for line in configured.lines() {
        let Some((key, address)) = line.split_once(' ') else {
            continue;
        };
        let name = key
            .strip_prefix("remote.")
            .and_then(|key| key.strip_suffix(".url"));
        let address = address.trim();
        match name {
            Some(_) if address.is_empty() => {}
            Some("origin") => origin = Some(address.to_owned()),
            Some(_) if others.len() < REMOTES => others.push(address.to_owned()),
            _ => {}
        }
    }
    (origin, others)
}

async fn git(directory: &Path, arguments: &[&str]) -> Option<String> {
    let command = tokio::process::Command::new("git")
        .args(arguments)
        .current_dir(directory)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(1), command)
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(directory: &Path, arguments: &[&str]) {
        let status = std::process::Command::new("git")
            .args(arguments)
            .current_dir(directory)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    #[test]
    fn remotes_are_read_by_name_and_the_others_are_bounded() {
        let mut lines = vec![
            "remote.upstream.url https://github.com/atlas/atlas".to_owned(),
            "remote.origin.url git@github.com:sam/atlas.git".to_owned(),
            "branch.main.remote origin".to_owned(),
        ];
        lines.extend(
            (0..10).map(|index| format!("remote.r{index}.url https://example.com/r/{index}")),
        );
        let configured = lines.join("\n");
        let (origin, others) = remotes(&configured);
        assert_eq!(origin.as_deref(), Some("git@github.com:sam/atlas.git"));
        assert_eq!(others.len(), REMOTES);
        assert_eq!(others[0], "https://github.com/atlas/atlas");
        assert_eq!(remotes(""), (None, Vec::new()));
    }

    #[tokio::test]
    async fn a_linked_worktree_names_its_main_checkout_and_shares_its_remotes() {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main");
        std::fs::create_dir(&main).unwrap();
        run(&main, &["init", "--quiet", "--initial-branch", "main"]);
        run(
            &main,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/sam/atlas.git",
            ],
        );
        run(
            &main,
            &[
                "remote",
                "add",
                "upstream",
                "https://github.com/atlas/atlas",
            ],
        );
        run(
            &main,
            &["commit", "--quiet", "--allow-empty", "-m", "start"],
        );
        let linked = root.path().join("linked");
        run(
            &main,
            &[
                "worktree",
                "add",
                "--quiet",
                linked.to_str().unwrap(),
                "-b",
                "topic",
            ],
        );
        let main_path = std::fs::canonicalize(&main).unwrap();
        let here = of(&main.join(".")).await.unwrap();
        assert_eq!(Path::new(&here.toplevel), main_path);
        assert_eq!(here.main, None);
        assert_eq!(
            here.origin.as_deref(),
            Some("https://github.com/sam/atlas.git")
        );
        assert_eq!(here.remotes, ["https://github.com/atlas/atlas"]);

        let there = of(&linked).await.unwrap();
        assert_eq!(
            Path::new(&there.toplevel),
            std::fs::canonicalize(&linked).unwrap()
        );
        assert_eq!(
            there.main.as_deref().map(Path::new),
            Some(main_path.as_path())
        );
        assert_eq!(there.origin, here.origin);
        assert_eq!(there.remotes, here.remotes);
        assert_eq!(of(root.path()).await, None);
    }
}
