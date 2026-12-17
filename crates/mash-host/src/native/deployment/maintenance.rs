//! PostgreSQL operator tools from this service's installed, pinned build.
//! Passwords are child environment only; tool diagnostics stay private.
use super::super::{
    cluster::{Purpose, Tools, psql_arguments},
    database,
    layout::Layout,
};
use crate::{AppError, files::setting};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) struct Database {
    program: PathBuf,
    log: PathBuf,
    password: String,
    pub(super) port: u16,
}

impl Database {
    pub(super) fn read(directory: &Path) -> Result<Self, AppError> {
        let settings =
            std::fs::read_to_string(directory.join(crate::SETTINGS)).map_err(AppError::io)?;
        let get = |name| {
            setting(&settings, name).ok_or_else(|| {
                AppError::configuration(format!("native deployment settings lack {name}"))
            })
        };
        if get("MASH_RUNTIME")? != "native" {
            return Err(AppError::configuration(
                "deployment database operation requires a native service",
            ));
        }
        let layout = Layout::new(directory);
        let build = database::build(&layout.postgres())
            .filter(|build| {
                !build.is_empty()
                    && build
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b'.')
            })
            .ok_or_else(|| AppError::configuration("the installed PostgreSQL build is unknown"))?;
        let program = layout.programs().join(format!("postgresql-{build}"));
        if !program.join("bin/psql").is_file() {
            return Err(AppError::configuration(
                "the service's installed PostgreSQL tools are missing",
            ));
        }
        Ok(Self {
            program,
            log: layout.log("deployment"),
            password: get("MASH_POSTGRES_PASSWORD")?.to_owned(),
            port: get("MASH_POSTGRES_PORT")?
                .parse()
                .map_err(|_| AppError::configuration("invalid native PostgreSQL port"))?,
        })
    }

    pub(super) fn tools(&self) -> Tools<'_> {
        Tools {
            program: &self.program,
            log: &self.log,
            purpose: Purpose::Deployment,
        }
    }

    pub(super) fn environment(&self) -> [(&str, &str); 2] {
        [("PGPASSWORD", &self.password), ("PGCONNECT_TIMEOUT", "10")]
    }
}

/// A pre-shutdown checkpoint reduces the final stop's dirty pages. Failure or
/// timeout leaves the running service alone and fails the deployment gate.
pub(super) async fn checkpoint(directory: &Path) -> Result<(), AppError> {
    let database = Database::read(directory)?;
    let arguments = psql_arguments(
        database.port,
        "mash",
        &["--no-password", "--command=CHECKPOINT"],
    );
    eprintln!("mash deployment: checkpointing PostgreSQL before shutdown");
    database
        .tools()
        .run(
            "psql",
            &arguments,
            &database.environment(),
            Duration::from_mins(10),
        )
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn native_deployment_checkpoint_uses_owned_tools_and_propagates_failure() {
        let root = tempfile::tempdir().unwrap();
        let layout = Layout::new(root.path());
        layout.create().unwrap();
        std::fs::create_dir_all(layout.postgres()).unwrap();
        std::fs::write(layout.postgres().join("PG_VERSION"), "19").unwrap();
        std::fs::write(layout.postgres().join(database::BUILD_FILE), "19.0.0").unwrap();
        std::fs::write(root.path().join(crate::SETTINGS), "MASH_RUNTIME=native\nMASH_POSTGRES_PORT=15432\nMASH_POSTGRES_PASSWORD=synthetic-password\n").unwrap();
        let psql = layout.programs().join("postgresql-19.0.0/bin/psql");
        super::super::super::tests::script(
            &psql,
            "[ \"$PGPASSWORD\" = synthetic-password ] || exit 1\ncase \"$*\" in *synthetic-password*) exit 1;; esac\n[ \"$8\" = --no-password ] || exit 1\n[ \"$9\" = --command=CHECKPOINT ] || exit 1",
        );
        checkpoint(root.path()).await.unwrap();
        super::super::super::tests::script(&psql, "exit 7");
        assert!(checkpoint(root.path()).await.is_err());
    }
}
