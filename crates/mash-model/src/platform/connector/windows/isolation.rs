use super::{
    MEMORY_LIMIT,
    grants::{Access, FileIdentity},
    profile::OwnedProfile,
    spawn_native,
};
use crate::platform::connector::{Scratch, Spawned};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    io,
    path::{Component, Path, PathBuf, Prefix},
    sync::Arc,
};
use win_custody::{Job, JobLimits};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::platform::connector) struct ApprovedPaths {
    connector_id: String,
    package: PathBuf,
    entries: Vec<ApprovedPath>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ApprovedPath {
    path: PathBuf,
    identity: FileIdentity,
    access: Access,
}

impl ApprovedPaths {
    pub(in crate::platform::connector) fn resolve(
        connector_id: &str,
        package: &Path,
        runtime_paths: &[PathBuf],
        roots: &[PathBuf],
    ) -> io::Result<Self> {
        let package = approved_path(package)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "connector package no longer exists",
            )
        })?;
        let mut paths = BTreeMap::from([(package.clone(), Access::Execute)]);
        for (candidates, access) in [(roots, Access::Read), (runtime_paths, Access::Execute)] {
            for candidate in candidates {
                if let Some(path) = approved_path(candidate)? {
                    paths
                        .entry(path)
                        .and_modify(|held| *held = (*held).max(access))
                        .or_insert(access);
                }
            }
        }
        let entries = paths
            .into_iter()
            .map(|(path, access)| {
                let identity = FileIdentity::of(&path)?;
                Ok(ApprovedPath {
                    path,
                    identity,
                    access,
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            connector_id: connector_id.to_owned(),
            package,
            entries,
        })
    }

    pub(in crate::platform::connector) fn launch(
        &self,
        program: &Path,
        args: &[OsString],
    ) -> io::Result<(Spawned, Scratch)> {
        let local = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| io::Error::other("LOCALAPPDATA is required for Windows connectors"))?;
        let state = local.join("Mash").join("connector-profiles");
        // Package updates change the installation path. Recover the old
        // process's permissions by connector ID before using the new package.
        let root = state.join(blake3::hash(self.connector_id.as_bytes()).to_hex().as_str());
        self.launch_in(program, args, &local, &state, &root)
    }

    fn launch_in(
        &self,
        program: &Path,
        args: &[OsString],
        local: &Path,
        state: &Path,
        root: &Path,
    ) -> io::Result<(Spawned, Scratch)> {
        if super::is_batch_file(program) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a separately installed Windows connector needs a native executable entry point",
            ));
        }
        let (mut profile, name) = OwnedProfile::register(root, state)?;
        for entry in &self.entries {
            profile.grant(&entry.path, entry.identity, entry.access)?;
        }
        // The launch clears the inherited environment. Give runtimes the
        // AppContainer's temp directory even when they consult TMP or TEMP.
        let temp = local.join("Packages").join(name).join("AC").join("Temp");
        let mut command = super::super::command(program);
        command
            .args(args)
            .current_dir(&self.package)
            .env("TMP", &temp)
            .env("TEMP", &temp);
        let job = Arc::new(Job::create(
            &JobLimits::new()
                .job_memory(MEMORY_LIMIT)
                .kill_on_close(true),
        )?);
        let spawned =
            super::super::with_pipes(spawn_native(command.as_std(), job, Some(profile))?)?;
        Ok((spawned, Scratch::with_cache(temp.join("mash-parse-cache"))))
    }
}

fn approved_path(path: &Path) -> io::Result<Option<PathBuf>> {
    let check = |path: &Path| {
        if !path.is_absolute()
            || !matches!(
                path.components().next(),
                Some(Component::Prefix(prefix))
                    if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            )
            || !path
                .components()
                .any(|component| matches!(component, Component::Normal(_)))
            || path
                .components()
                .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "connector access requires a local file or directory below the volume root",
            ));
        }
        Ok(())
    };
    check(path)?;
    match path.canonicalize() {
        Ok(path) => {
            check(&path)?;
            Ok(Some(path))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::BufRead as _, time::Duration};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    const ENTRY: &str = "platform::connector::windows::isolation::tests::installed_reader_fixture";

    #[test]
    fn installed_reader_fixture() {
        let package = env::current_dir().unwrap();
        if !package.join("reader-fixture").is_file() {
            return;
        }
        // The production launcher discards stderr. This fixture runs alone in
        // the child, where its stdout can carry an assertion's location.
        std::panic::set_hook(Box::new(|failure| println!("{failure}")));
        let root = package.parent().unwrap();
        let history = root.join("approved").join("message");
        assert_eq!(fs::read_to_string(&history).unwrap(), "visible");
        assert_eq!(
            fs::write(&history, "changed").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            fs::read_to_string(root.join("private")).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        let mut frame = String::new();
        io::stdin().lock().read_line(&mut frame).unwrap();
        let cache = Path::new(frame.trim_end());
        fs::create_dir_all(cache).unwrap();
        // The container can create files in its temp directory even when
        // opening an ancestor for canonicalization is denied.
        assert_eq!(cache.parent(), Some(env::temp_dir().as_path()));
        let probe = cache.join("probe");
        fs::write(&probe, "scratch").unwrap();
        assert_eq!(fs::read_to_string(probe).unwrap(), "scratch");
        println!("installed reader used its approved paths and scratch");
    }

    #[tokio::test]
    async fn installed_windows_reader_uses_approved_paths_and_its_private_cache() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let package = root.join("package");
        let approved = root.join("approved");
        fs::create_dir(&package).unwrap();
        fs::create_dir(&approved).unwrap();
        fs::write(package.join("reader-fixture"), "").unwrap();
        fs::write(approved.join("message"), "visible").unwrap();
        fs::write(root.join("private"), "private").unwrap();
        let program = package.join("reader.exe");
        fs::copy(env::current_exe().unwrap(), &program).unwrap();
        let paths = ApprovedPaths::resolve("fixture", &package, &[], &[approved]).unwrap();
        let args = ["--exact", ENTRY, "--nocapture"].map(OsString::from);
        let local = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap());
        let state = root.join("state");
        let (
            Spawned {
                mut child,
                mut input,
                mut output,
            },
            scratch,
        ) = paths
            .launch_in(&program, &args, &local, &state, &state.join("reader"))
            .unwrap();
        let cache = scratch.parse_cache_directory(root.join("host-cache"));
        let mut report = String::new();
        let status = tokio::time::timeout(Duration::from_secs(15), async {
            input
                .write_all(format!("{}\n", cache.display()).as_bytes())
                .await
                .unwrap();
            input.flush().await.unwrap();
            output.read_to_string(&mut report).await.unwrap();
            child.wait().await.unwrap()
        })
        .await
        .unwrap();
        assert!(status.success(), "{report}");
        assert!(
            report.contains("installed reader used its approved paths and scratch"),
            "{report}"
        );
    }
}
