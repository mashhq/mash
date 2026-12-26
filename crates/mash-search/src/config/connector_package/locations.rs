//! Resolve declared default locations without starting a connector.
use super::{Package, installed, relative, resolve_executable};
use crate::{
    AppError,
    provider::{Provider, ProviderRoots},
};
use directories::BaseDirs;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Root {
    base: Base,
    path: PathBuf,
    variable: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Base {
    Home,
    Config,
    Data,
    EditorData,
    Environment,
}

impl Root {
    pub(super) fn valid(&self) -> bool {
        relative(&self.path)
            && match (&self.base, &self.variable) {
                (Base::Environment, Some(name)) => {
                    !name.is_empty()
                        && name.len() <= 64
                        && name.bytes().all(|byte| {
                            byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_'
                        })
                }
                (Base::Environment, None) | (_, Some(_)) => false,
                (_, None) => true,
            }
    }

    fn location(
        &self,
        home: &Path,
        environment: &impl Fn(&str) -> Option<PathBuf>,
    ) -> Option<PathBuf> {
        let variable = |name| environment(name).filter(|path| path.is_absolute());
        let config_home = || variable("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let base = match self.base {
            Base::Home => home.to_owned(),
            Base::Data => variable("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")),
            Base::EditorData if cfg!(target_os = "macos") => {
                home.join("Library/Application Support")
            }
            Base::EditorData if cfg!(windows) => {
                variable("APPDATA").unwrap_or_else(|| home.join("AppData/Roaming"))
            }
            Base::Config | Base::EditorData => config_home(),
            Base::Environment => variable(self.variable.as_deref()?)?,
        };
        // Use the platform separator even when the manifest uses forward slashes.
        Some(base.join(&self.path).components().collect())
    }
}

pub(in crate::config) fn detect() -> Result<ProviderRoots, AppError> {
    let directories = BaseDirs::new()
        .ok_or_else(|| AppError::configuration("platform home directory is unavailable"))?;
    let home = directories.home_dir();
    if !home.is_absolute() {
        return Err(AppError::configuration(
            "platform home directory is not absolute",
        ));
    }
    Ok(detect_in(installed()?, home, |name| {
        std::env::var_os(name).map(PathBuf::from)
    }))
}

fn detect_in(
    packages: Vec<(PathBuf, Package)>,
    home: &Path,
    environment: impl Fn(&str) -> Option<PathBuf>,
) -> ProviderRoots {
    let mut found = ProviderRoots::new();
    let mut seen = BTreeSet::new();
    for (directory, package) in packages {
        let readers = package.connectors.into_iter().filter_map(|member| {
            let provider = member.id.parse::<Provider>().ok()?;
            (provider != Provider::Custom).then_some((
                provider,
                member.executable,
                member.history_roots,
            ))
        });
        let inbox = package
            .legacy_inbox
            .into_iter()
            .map(|member| (Provider::Custom, member.executable, member.history_roots));
        for (provider, executable, roots) in readers.chain(inbox) {
            if !seen.insert(provider) {
                found.remove(&provider);
                continue;
            }
            if roots.is_empty() || resolve_executable(&directory, &executable).is_err() {
                continue;
            }
            let mut locations = Vec::new();
            for root in roots
                .iter()
                .filter_map(|root| root.location(home, &environment))
            {
                if root.exists() && !locations.contains(&root) {
                    locations.push(root);
                }
            }
            if !locations.is_empty() {
                found.insert(provider, locations);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::connector_package::decode;
    use std::fs;

    #[test]
    fn setup_uses_the_installed_manifest_and_respects_explicit_location_overrides() {
        let fixture = tempfile::tempdir().unwrap();
        let directory = fixture.path().canonicalize().unwrap();
        let reader = if cfg!(windows) {
            "mash-agent-connector.exe"
        } else {
            "mash-agent-connector"
        };
        let python_reader = if cfg!(windows) {
            "mash-agent-connector-py.exe"
        } else {
            "mash-agent-connector-py"
        };
        let source = if cfg!(unix) {
            PathBuf::from("/bin/sh")
        } else {
            std::env::current_exe().unwrap()
        };
        fs::copy(&source, directory.join(reader)).unwrap();
        fs::copy(source, directory.join(python_reader)).unwrap();
        let home = directory.join("home");
        let custom = directory.join("external-codex");
        let antigravity = home.join(".gemini/antigravity/conversations");
        let antigravity_ide = home.join(".gemini/antigravity-ide/conversations");
        let default = home.join(".codex/sessions");
        let sessions = custom.join("sessions");
        for root in [&default, &sessions, &antigravity, &antigravity_ide] {
            fs::create_dir_all(root).unwrap();
        }
        let manifest =
            include_str!("../../../../../packaging/connectors/agent-readers/connectors.toml");
        let package = || vec![(directory.clone(), decode(manifest).unwrap())];
        let found = detect_in(package(), &home, |name| {
            (name == "CODEX_HOME").then(|| custom.clone())
        });
        assert_eq!(found[&Provider::Codex], [sessions, default.clone()]);
        assert_eq!(
            found[&Provider::Antigravity],
            [antigravity, antigravity_ide]
        );
        assert!(detect_in(Vec::new(), &home, |_| None).is_empty());
        assert_eq!(
            detect_in(package(), &home, |_| Some(PathBuf::from("relative")))[&Provider::Codex],
            [default]
        );
        let inbox = home.join(".mash/inbox");
        fs::create_dir_all(&inbox).unwrap();
        let migration = decode(
            r#"protocol = 1
[legacy_inbox]
executable = "mash-agent-connector"
arguments = ["legacy-inbox"]
history_roots = [{ base = "home", path = ".mash/inbox" }]
"#,
        )
        .unwrap();
        let found = detect_in(vec![(directory.clone(), migration)], &home, |_| None);
        assert_eq!(
            found,
            ProviderRoots::from([(Provider::Custom, vec![inbox])])
        );
        fs::remove_file(directory.join(reader)).unwrap();
        fs::remove_file(directory.join(python_reader)).unwrap();
        assert!(detect_in(package(), &home, |_| None).is_empty());
    }

    #[test]
    fn a_manifest_cannot_point_default_history_outside_its_location_base() {
        let manifest = r#"protocol = 1
[[connectors]]
id = "codex"
executable = "reader"
history_roots = [{ base = "home", path = "../neighbor" }]
"#;
        assert!(decode(manifest).is_err());
    }
}
