use super::grants::{Access, FileIdentity, GrantTarget};
use crate::{file_lock::FileLock, platform::durable};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use win_custody::AppContainerProfile;

mod journal;

/// One `AppContainer` profile owned by a connector launch.
pub(super) struct OwnedProfile {
    profile: Option<AppContainerProfile>,
    record: PathBuf,
    coordination: PathBuf,
    lock: Option<FileLock>,
    targets: Vec<GrantTarget>,
}

impl OwnedProfile {
    #[cfg(test)]
    pub(super) fn create(root: &Path) -> io::Result<(Self, String)> {
        Self::register(root, root)
    }

    pub(super) fn register(root: &Path, coordination: &Path) -> io::Result<(Self, String)> {
        durable::directory(root)?;
        // Serialize registration and recovery. Once registered, the per-profile
        // lock identifies the launch that still owns it.
        let _admission = registration_lock(coordination)?;
        recover_abandoned(root)?;
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(io::Error::other)?;
        let label = blake3::hash(&nonce).to_hex();
        let name = format!("mash.connector.{}", &label[..32]);
        let record = root.join(&name);
        let file = fs::File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&record)?;
        let lock = FileLock::exclusive(file)?;
        lock.file().sync_all()?;
        super::super::super::sync_directory(root)?;
        let profile =
            AppContainerProfile::create_or_open(&name, "Mash connector", "Private Mash connector")?;
        if !profile.was_created() {
            drop(lock);
            durable::remove_file(&record)?;
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "connector profile already exists",
            ));
        }
        Ok((
            Self {
                profile: Some(profile),
                record,
                coordination: coordination.to_owned(),
                lock: Some(lock),
                targets: Vec::new(),
            },
            name,
        ))
    }

    #[cfg(test)]
    pub(super) fn grant_history(&mut self, path: &Path) -> io::Result<()> {
        let path = path.canonicalize()?;
        self.grant(&path, FileIdentity::of(&path)?, Access::Read)
    }

    pub(super) fn grant(
        &mut self,
        path: &Path,
        expected: FileIdentity,
        access: Access,
    ) -> io::Result<()> {
        let _admission = registration_lock(&self.coordination)?;
        let target = GrantTarget::open(path)?;
        if target.identity()? != expected {
            return Err(io::Error::other(
                "connector grant target changed before launch",
            ));
        }
        let sid = self.get().sid_string()?;
        journal::record(&self.record, path.to_owned(), expected)?;
        self.targets.push(target);
        self.targets
            .last()
            .expect("registered target")
            .grant(&sid, access)
    }

    pub(super) fn get(&self) -> &AppContainerProfile {
        self.profile
            .as_ref()
            .expect("connector profile is still owned")
    }
}

impl Drop for OwnedProfile {
    fn drop(&mut self) {
        let Some(profile) = self.profile.take() else {
            return;
        };
        if !self.targets.is_empty() && self.release_grants(&profile).is_err() {
            return;
        }
        if profile.delete().is_ok() {
            drop(self.lock.take());
            let _ = durable::remove_file(&self.record);
        }
    }
}

impl OwnedProfile {
    fn release_grants(&self, profile: &AppContainerProfile) -> io::Result<()> {
        let _admission = registration_lock(&self.coordination)?;
        let sid = profile.sid_string()?;
        for target in self.targets.iter().rev() {
            target.revoke_read(&sid)?;
        }
        durable::remove_file(&journal_path(&self.record))
    }
}

fn registration_lock(root: &Path) -> io::Result<FileLock> {
    FileLock::exclusive(
        fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("register.lock"))?,
    )
}

fn journal_path(record: &Path) -> PathBuf {
    let mut name = record.as_os_str().to_owned();
    name.push(".grants.json");
    PathBuf::from(name)
}

fn recover_abandoned(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(nonce) = name.strip_prefix("mash.connector.") else {
            continue;
        };
        if nonce.len() != 32
            || !nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        let path = entry.path();
        let file = match fs::File::options().read(true).write(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let Some(lock) = FileLock::try_exclusive(file)? else {
            continue;
        };
        // A crash may have happened before CreateAppContainerProfile. Opening
        // the name also covers that case without touching a different profile.
        let profile =
            AppContainerProfile::create_or_open(name, "Mash connector", "Private Mash connector")?;
        journal::recover(&path, &profile.sid_string()?)?;
        profile.delete()?;
        drop(lock);
        durable::remove_file(&path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Stdio, thread, time::Duration};
    use tokio::{
        io::{AsyncBufReadExt as _, BufReader},
        process::Command,
        time::timeout,
    };

    const OWNER_ROOT: &str = "MASH_CONNECTOR_PROFILE_OWNER_ROOT";
    const OWNER_TEST: &str = "platform::connector::windows::profile::tests::profile_owner_fixture";

    #[test]
    fn profile_owner_fixture() {
        if let Some(root) = env::var_os(OWNER_ROOT) {
            let root = PathBuf::from(root);
            let (mut profile, name) = OwnedProfile::create(&root).unwrap();
            profile.grant_history(&root.join("history")).unwrap();
            println!("{name}");
            thread::sleep(Duration::from_secs(30));
        }
    }

    #[tokio::test]
    async fn recovery_deletes_profiles_after_a_host_crash_and_leaves_live_profiles() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let history = root.join("history");
        fs::create_dir(&history).unwrap();
        let message = history.join("message");
        fs::write(&message, "kept").unwrap();
        let (active, active_name) = OwnedProfile::create(root).unwrap();
        let mut host = Command::new(env::current_exe().unwrap())
            .args(["--exact", OWNER_TEST, "--nocapture"])
            .env(OWNER_ROOT, root)
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdout = BufReader::new(host.stdout.take().unwrap()).lines();
        let abandoned_name = timeout(Duration::from_secs(10), async {
            loop {
                let line = stdout
                    .next_line()
                    .await
                    .unwrap()
                    .expect("profile owner exited");
                if line.starts_with("mash.connector.") {
                    break line;
                }
            }
        })
        .await
        .unwrap();
        assert!(root.join(&abandoned_name).is_file());
        let abandoned = AppContainerProfile::create_or_open(
            &abandoned_name,
            "Mash connector test",
            "Cleanup probe",
        )
        .unwrap();
        assert!(!abandoned.was_created());
        let sid = abandoned.sid_string().unwrap();
        drop(abandoned);
        assert!(GrantTarget::open(&message).unwrap().has_read(&sid).unwrap());
        host.kill().await.unwrap();
        let (subsequent, _) = OwnedProfile::create(root).unwrap();

        assert!(root.join(&active_name).is_file());
        assert!(!root.join(&abandoned_name).exists());
        assert!(!journal_path(&root.join(&abandoned_name)).exists());
        assert!(!GrantTarget::open(&message).unwrap().has_read(&sid).unwrap());
        assert_eq!(fs::read_to_string(message).unwrap(), "kept");
        let profile = AppContainerProfile::create_or_open(
            &active_name,
            "Mash connector test",
            "Cleanup probe",
        )
        .unwrap();
        assert!(!profile.was_created());
        drop(profile);
        let profile = AppContainerProfile::create_or_open(
            &abandoned_name,
            "Mash connector test",
            "Cleanup probe",
        )
        .unwrap();
        assert!(profile.was_created());
        profile.delete().unwrap();
        drop(subsequent);
        drop(active);
    }

    #[test]
    fn recovery_refuses_a_replacement_at_the_recorded_path() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let path = root.join("history");
        let moved = root.join("moved");
        fs::write(&path, "original").unwrap();
        let (mut profile, name) = OwnedProfile::create(root).unwrap();
        let record = root.join(name);
        let sid = profile.get().sid_string().unwrap();
        profile.grant_history(&path).unwrap();
        fs::rename(&path, &moved).unwrap();
        fs::write(&path, "replacement").unwrap();

        assert!(journal::recover(&record, &sid).is_err());
        assert!(journal_path(&record).is_file());
        assert!(GrantTarget::open(&moved).unwrap().has_read(&sid).unwrap());
        assert!(!GrantTarget::open(&path).unwrap().has_read(&sid).unwrap());

        drop(profile);
        assert!(!journal_path(&record).exists());
        assert!(!GrantTarget::open(&moved).unwrap().has_read(&sid).unwrap());
        assert_eq!(fs::read_to_string(path).unwrap(), "replacement");
    }
}
