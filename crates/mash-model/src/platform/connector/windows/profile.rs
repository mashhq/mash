use crate::{file_lock::FileLock, platform::durable};
use std::path::PathBuf;
use win_custody::AppContainerProfile;

/// One `AppContainer` profile owned by a connector launch.
pub(super) struct OwnedProfile {
    profile: Option<AppContainerProfile>,
    record: PathBuf,
    lock: Option<FileLock>,
}

impl OwnedProfile {
    #[cfg(test)]
    pub(super) fn create(root: &std::path::Path) -> std::io::Result<(Self, String)> {
        use std::{fs, io};
        durable::directory(root)?;
        // Serialize registration and recovery. Once registered, the per-profile
        // lock identifies the launch that still owns it.
        let _admission = FileLock::exclusive(
            fs::File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(root.join("register.lock"))?,
        )?;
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
                lock: Some(lock),
            },
            name,
        ))
    }

    pub(super) fn get(&self) -> &AppContainerProfile {
        self.profile
            .as_ref()
            .expect("connector profile is still owned")
    }
}

impl Drop for OwnedProfile {
    fn drop(&mut self) {
        if let Some(profile) = self.profile.take()
            && profile.delete().is_ok()
        {
            drop(self.lock.take());
            let _ = durable::remove_file(&self.record);
        }
    }
}

#[cfg(test)]
fn recover_abandoned(root: &std::path::Path) -> std::io::Result<()> {
    use std::{fs, io};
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
        AppContainerProfile::create_or_open(name, "Mash connector", "Private Mash connector")?
            .delete()?;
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
            let (_profile, name) = OwnedProfile::create(&PathBuf::from(root)).unwrap();
            println!("{name}");
            thread::sleep(Duration::from_secs(30));
        }
    }

    #[tokio::test]
    async fn recovery_deletes_profiles_after_a_host_crash_and_leaves_live_profiles() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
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
        host.kill().await.unwrap();
        let (subsequent, _) = OwnedProfile::create(root).unwrap();

        assert!(root.join(&active_name).is_file());
        assert!(!root.join(&abandoned_name).exists());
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
}
