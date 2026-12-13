//! The watcher service `mash-fleet watch start` installs, observed without
//! asking its service manager.
use std::path::{Path, PathBuf};

/// A watcher service that `mash-fleet watch start` installed for this user,
/// observed without asking its service manager.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct Service {
    /// The service definition: a launchd agent on macOS, a systemd user unit on Linux.
    pub(crate) definition: PathBuf,
    /// Whether an `index --watch` process is running for this configuration, as
    /// leader or standby; null when that cannot be checked. Running is not
    /// evidence that indexing succeeds.
    pub(crate) running: Option<bool>,
}

/// Where `mash-fleet watch start` installs the watcher service definition.
fn service_definition(home: &Path) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(home.join("Library/LaunchAgents/dev.mash.index-watch.plist"))
    } else if cfg!(target_os = "linux") {
        Some(home.join(".config/systemd/user/mash-index-watch.service"))
    } else {
        None // A Windows scheduled task has no definition file to observe.
    }
}

/// The watcher service definition on this machine, when one is installed.
pub(crate) fn installed_definition() -> Option<PathBuf> {
    let home = directories::BaseDirs::new()?.home_dir().to_path_buf();
    service_definition(&home).filter(|definition| definition.is_file())
}

/// The installed watcher service and whether this configuration has a watcher.
pub(crate) fn service(configuration: &Path) -> Option<Service> {
    let home = directories::BaseDirs::new()?.home_dir().to_path_buf();
    service_at(service_definition(&home)?, configuration)
}

fn service_at(definition: PathBuf, configuration: &Path) -> Option<Service> {
    if !definition.is_file() {
        return None;
    }
    let paths = crate::core::Paths {
        config: Some(configuration.to_path_buf()),
        ..crate::core::Paths::default()
    };
    let registered = crate::runtime::inspect(&paths)
        .processes
        .iter()
        .any(|process| matches!(process.kind, crate::runtime::Kind::IndexWatch));
    let running = match super::active(&configuration.with_file_name("ingestion")) {
        _ if registered => Some(true),
        Ok(leading) => Some(leading),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    };
    Some(Service {
        definition,
        running,
    })
}

#[test]
fn an_installed_watcher_service_reports_whether_a_watcher_runs() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    let queue = directory.path().join("ingestion");
    let definition = directory.path().join("dev.mash.index-watch.plist");
    assert!(service_at(definition.clone(), &config).is_none());
    std::fs::write(&definition, "<plist/>").unwrap();
    let stopped = service_at(definition.clone(), &config).unwrap();
    assert_eq!(stopped.running, Some(false), "no index yet, no watcher");
    std::fs::create_dir(&queue).unwrap();
    assert_eq!(
        service_at(definition.clone(), &config).unwrap().running,
        Some(false)
    );
    let leader = super::try_lead(&directory.path().join("ingestion.watch-lock"))
        .unwrap()
        .unwrap();
    let running = service_at(definition.clone(), &config).unwrap();
    assert_eq!(running.running, Some(true));
    assert_eq!(running.definition, definition);
    drop(leader);
    assert_eq!(
        service_at(definition, &config).unwrap().running,
        Some(false)
    );
}
