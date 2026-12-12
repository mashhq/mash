//! The Git checkout a directory belongs to, read with the user's own `git`.
use std::path::Path;
use std::time::Duration;

/// A checkout's top directory, the address of its `origin` remote and, for a
/// linked worktree, the main checkout it belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checkout {
    pub toplevel: String,
    /// The address of the `origin` remote.
    pub origin: Option<String>,
    /// The top directory of the main checkout, when this one is a linked
    /// worktree of it (`git worktree add`).
    pub main: Option<String>,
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
    let origin = git(top, &["config", "--get", "remote.origin.url"]).await;
    Some(Checkout {
        toplevel,
        origin,
        main,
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

/// The top folder of the main checkout `directory` belongs to, when that is
/// not `directory` itself: the main checkout of a linked worktree, or the
/// top of the checkout a subfolder is in. Indexing records it beside a
/// chat's own folder, so a chat in a worktree belongs to the project of its
/// main checkout. Blocking, for the indexer's worker threads.
pub fn main_folder(directory: &Path) -> Option<String> {
    if !directory.is_absolute() {
        return None;
    }
    let output = std::process::Command::new("git")
        .args([
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ])
        .current_dir(directory)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let mut lines = text.lines().map(str::trim);
    let (toplevel, common) = (lines.next()?, lines.next()?);
    let top = main_of(common, toplevel).unwrap_or_else(|| toplevel.to_owned());
    let key = crate::project::folder(&top)?;
    (crate::project::folder(directory.to_str()?).as_deref() != Some(key.as_str())).then_some(top)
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

    #[tokio::test]
    async fn a_linked_worktree_names_its_main_checkout_and_shares_its_origin() {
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
        // Git prints `C:/…` where Rust canonicalises to `\\?\C:\…` on
        // Windows; Mash compares folders by their key, so the test does too.
        let key = |path: &Path| crate::project::folder(path.to_str().unwrap());
        let main_key = key(&std::fs::canonicalize(&main).unwrap());
        let here = of(&main.join(".")).await.unwrap();
        assert_eq!(crate::project::folder(&here.toplevel), main_key);
        assert_eq!(here.main, None);
        assert_eq!(
            here.origin.as_deref(),
            Some("https://github.com/sam/atlas.git")
        );

        let there = of(&linked).await.unwrap();
        assert_eq!(
            crate::project::folder(&there.toplevel),
            key(&std::fs::canonicalize(&linked).unwrap())
        );
        assert_eq!(
            there.main.as_deref().and_then(crate::project::folder),
            main_key
        );
        assert_eq!(there.origin, here.origin);
        assert_eq!(of(root.path()).await, None);

        // Indexing records the main checkout beside a chat's folder: for a
        // worktree and for a subfolder, never for the main checkout itself.
        let main_of = |path: &Path| {
            main_folder(path)
                .as_deref()
                .and_then(crate::project::folder)
        };
        assert_eq!(main_of(&linked), main_key);
        std::fs::create_dir(linked.join("sub")).unwrap();
        assert_eq!(main_of(&linked.join("sub")), main_key);
        assert_eq!(main_of(&std::fs::canonicalize(&main).unwrap()), None);
        assert_eq!(main_folder(root.path()), None);
        assert_eq!(main_folder(Path::new("relative")), None);
    }
}
