//! The `mash` the agents' plugin hooks run: the one `MASH_BIN` names, else
//! `mash` (`resolve_binary` in `plugins/mash/hooks/recall_common.py`).
//! Hooks fail open and keep quiet, so a copy that cannot read this
//! configuration stops memory capture and recall without a word. Plugins
//! before this release also ran a `mash-dev` found on PATH ahead of `mash`;
//! one that differs from this build is named for the agents that still
//! have such a plugin.
use super::{Check, Finding, Relation, State, described, relation};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub(super) async fn hooks(this: &Path) -> Vec<Finding> {
    let named = std::env::var_os("MASH_BIN");
    let dev = crate::blocking(|| Ok(crate::core::setup::which("mash-dev")))
        .await
        .ok()
        .flatten();
    judged(this, named, dev).await
}

/// `named` is `MASH_BIN` as the hooks would read it, `dev` a `mash-dev` on
/// the search path.
async fn judged(this: &Path, named: Option<OsString>, dev: Option<PathBuf>) -> Vec<Finding> {
    let named = named
        .and_then(|value| value.into_string().ok())
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let point_here = format!(
        "Unset MASH_BIN in the environment agents start from, or set it to this copy: MASH_BIN={}",
        this.display()
    );
    let mut findings = Vec::new();
    if let Some(named) = &named {
        if !executable(named) {
            findings.push(
                Finding::found(
                    Check::Copies,
                    State::Problem,
                    format!(
                        "MASH_BIN names {}, which is not a program, so the agents' Mash hooks do nothing.",
                        named.display()
                    ),
                )
                .repair(point_here.clone()),
            );
        } else if let Relation::Other(version) = relation(named, this).await {
            findings.push(
                Finding::found(
                    Check::Copies,
                    State::Problem,
                    format!(
                        "The agents' Mash hooks run {}{} from MASH_BIN, not this copy ({}, version {}).",
                        named.display(),
                        described(version.as_deref()),
                        this.display(),
                        env!("CARGO_PKG_VERSION"),
                    ),
                )
                .cause(differs(version.is_none()))
                .repair(point_here),
            );
        }
    }
    let same_file = |a: &Path, b: &Path| {
        std::fs::canonicalize(a).is_ok_and(|a| std::fs::canonicalize(b).is_ok_and(|b| a == b))
    };
    if let Some(dev) =
        dev.filter(|dev| !named.as_deref().is_some_and(|named| same_file(dev, named)))
        && let Relation::Other(version) = relation(&dev, this).await
    {
        findings.push(
            Finding::found(
                Check::Copies,
                State::Warning,
                format!(
                    "{}{} is a `mash-dev` that is not this copy. Mash plugins before this release ran it ahead of `mash` in the agents' hooks; current ones run it only when MASH_BIN names it.",
                    dev.display(),
                    described(version.as_deref()),
                ),
            )
            .cause(differs(version.is_none()))
            .repair(format!(
                "Rename or remove {}, and update the Mash plugin in each agent",
                dev.display()
            )),
        );
    }
    findings
}

fn differs(silent: bool) -> &'static str {
    if silent {
        "It did not say which build it is, as releases before 0.2.5 cannot. A build that old may not read this configuration, and hooks fail without a word, so memories are neither saved nor recalled."
    } else {
        "Another build may not read this configuration, and hooks fail without a word, so memories are neither saved nor recalled."
    }
}

fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn program(root: &Path, name: &str, told: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = root.join(name);
        std::fs::write(&path, format!("#!/bin/sh\nprintf '%s' '{told}'\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[tokio::test]
    async fn names_a_hook_binary_that_is_not_this_build() {
        let root = tempfile::tempdir().unwrap();
        let this = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        let same = program(
            root.path(),
            "mash-same",
            &format!(
                "{{\"version\":\"1\",\"build\":\"{}\"}}",
                crate::build_revision()
            ),
        );
        let old = program(root.path(), "mash-dev", "{\"version\":\"0.2.1\"}");
        let silent = program(root.path(), "mash-silent", "unknown option");

        assert!(
            judged(&this, Some(same.clone().into()), None)
                .await
                .is_empty()
        );
        assert!(judged(&this, Some("  ".into()), None).await.is_empty());

        let found = judged(&this, Some(old.clone().into()), Some(old.clone())).await;
        assert_eq!(found.len(), 1, "a MASH_BIN that is mash-dev is named once");
        assert_eq!(found[0].state, State::Problem);
        assert!(found[0].summary.contains("version 0.2.1"));
        assert!(found[0].summary.contains("MASH_BIN"));
        assert!(found[0].repair.as_deref().unwrap().contains("MASH_BIN="));

        let found = judged(&this, Some(silent.into()), None).await;
        assert_eq!(found[0].state, State::Problem);
        assert!(found[0].cause.as_deref().unwrap().contains("before 0.2.5"));

        let found = judged(&this, Some(root.path().join("absent").into()), None).await;
        assert_eq!(found[0].state, State::Problem);
        assert!(found[0].summary.contains("not a program"));

        let found = judged(&this, None, Some(old.clone())).await;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].state, State::Warning);
        assert!(found[0].summary.contains("mash-dev"));
        assert!(
            found[0]
                .repair
                .as_deref()
                .unwrap()
                .contains("Rename or remove")
        );

        assert!(
            judged(
                &this,
                Some(same.into()),
                Some(program(
                    root.path(),
                    "dev2",
                    &format!(
                        "{{\"version\":\"1\",\"build\":\"{}\"}}",
                        crate::build_revision()
                    )
                ))
            )
            .await
            .is_empty()
        );
    }
}
