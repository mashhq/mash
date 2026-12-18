//! Candidate checks using the native service's own launch environment. The
//! fleet operator supplies an already verified executable; this never installs
//! programs, rewrites configuration or starts/stops the service.
use super::{children, layout::Layout, search::Search, state::Child};
use crate::{AppError, files::setting};
use mash_protocol::shared::server::deployment::DatabasePreflight;
use std::{ffi::OsString, path::Path, time::Duration};

pub(super) const ARGUMENT: &str = "__service-preflight";
pub(super) const CHECKPOINT: &str = "__service-checkpoint";
pub(super) mod activation;
pub(super) mod admission;
pub(super) mod backup;
mod maintenance;
mod rehearsal;
mod release_copy;
pub(super) mod restore;
mod stopped;
pub(super) const REHEARSE: &str = "__service-rehearse";

pub(super) fn rehearsal_entry(arguments: &[OsString]) -> i32 {
    let result = if let [directory, candidate, job] = arguments {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|_| AppError::internal("failed to start rehearsal runtime"))
            .and_then(|runtime| {
                runtime.block_on(rehearsal::run(
                    Path::new(directory),
                    Path::new(candidate),
                    Path::new(job),
                ))
            })
    } else {
        Err(AppError::usage(
            "internal service rehearsal requires DIRECTORY CANDIDATE_SERVER NEW_JOB_DIRECTORY",
        ))
    };
    match result {
        Ok(report) => {
            mash_model::output::write_json(&mut std::io::stdout(), &report).map_or(1, |()| 0)
        }
        Err(error) => {
            let _ = mash_model::output::write_json(&mut std::io::stderr(), &error);
            error.code
        }
    }
}

#[derive(Clone, Copy)]
enum DatabaseOperation {
    Inspect,
    Rehearse,
}

pub(super) fn checkpoint_entry(arguments: &[OsString]) -> i32 {
    let result = if let [directory] = arguments {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|_| AppError::internal("failed to start checkpoint runtime"))
            .and_then(|runtime| runtime.block_on(maintenance::checkpoint(Path::new(directory))))
    } else {
        Err(AppError::usage(
            "internal service checkpoint requires DIRECTORY",
        ))
    };
    match result {
        Ok(()) => {
            #[derive(serde::Serialize)]
            struct Completed {
                checkpoint: bool,
            }
            mash_model::output::write_json(&mut std::io::stdout(), &Completed { checkpoint: true })
                .map_or(1, |()| 0)
        }
        Err(error) => {
            let _ = mash_model::output::write_json(&mut std::io::stderr(), &error);
            error.code
        }
    }
}

pub(super) fn entry(arguments: &[OsString]) -> i32 {
    let result = if let [directory, candidate] = arguments {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|_| AppError::internal("failed to start preflight runtime"))
            .and_then(|runtime| runtime.block_on(check(Path::new(directory), Path::new(candidate))))
    } else {
        Err(AppError::usage(
            "internal service preflight requires DIRECTORY CANDIDATE_SERVER",
        ))
    };
    match result {
        Ok(report) => {
            mash_model::output::write_json(&mut std::io::stdout(), &report).map_or(1, |()| 0)
        }
        Err(error) => {
            let _ = mash_model::output::write_json(&mut std::io::stderr(), &error);
            error.code
        }
    }
}

async fn check(directory: &Path, candidate: &Path) -> Result<DatabasePreflight, AppError> {
    let layout = Layout::new(directory);
    if super::upgrade::pending(&layout) || !super::database::existing(&layout)? {
        return Err(AppError::configuration(
            "binary deployment requires an existing current-major database and no unfinished PostgreSQL upgrade",
        ));
    }
    let sources = super::install::Source::pinned(crate::Platform::host())
        .ok_or_else(|| AppError::configuration("unsupported native deployment platform"))?;
    if sources
        .iter()
        .any(|source| !source.installed(&layout.programs()))
    {
        return Err(AppError::configuration(
            "prepare the candidate's pinned service dependencies before binary deployment",
        ));
    }
    inspect(directory, candidate).await
}

/// A clone rehearsal needs database tools, without the rollout's runtime checks.
async fn inspect(directory: &Path, candidate: &Path) -> Result<DatabasePreflight, AppError> {
    run_candidate(directory, candidate, None, DatabaseOperation::Inspect).await
}

async fn run_candidate(
    directory: &Path,
    candidate: &Path,
    database: Option<&str>,
    operation: DatabaseOperation,
) -> Result<DatabasePreflight, AppError> {
    let settings =
        std::fs::read_to_string(directory.join(crate::SETTINGS)).map_err(AppError::io)?;
    if setting(&settings, "MASH_RUNTIME") != Some("native") {
        return Err(AppError::configuration(
            "candidate preflight requires an existing native service",
        ));
    }
    let layout = Layout::new(directory);
    if !layout.server_config().is_file() {
        return Err(AppError::configuration(
            "the native server configuration is missing",
        ));
    }
    let search = Search::from_settings(&settings)?;
    // The running server's generated config may name fields from an older
    // schema. Give the candidate its own config and leave the installed one
    // available to the running server and rollback.
    let staging = tempfile::tempdir().map_err(AppError::io)?;
    let config = staging.path().join("server.toml");
    std::fs::write(
        &config,
        children::server_config(&layout, &settings, &search, None)?,
    )
    .map_err(AppError::io)?;
    let plan = children::plan(
        &layout,
        &settings,
        candidate,
        &search,
        &[],
        env!("CARGO_PKG_VERSION"),
    )?;
    let mut server = plan
        .launches
        .into_iter()
        .find(|launch| launch.child == Child::Server)
        .ok_or_else(|| AppError::internal("the native launch plan has no server"))?;
    if let Some(database) = database {
        for (name, value) in &mut server.environment {
            if name == "MASH_DATABASE_URL" || name == "MASH_ANALYTICS_DATABASE_URL" {
                let mut url = reqwest::Url::parse(value)
                    .map_err(|_| AppError::internal("invalid native database address"))?;
                url.set_path(database);
                *value = url.into();
            }
        }
    }
    let (flag, bound) = match operation {
        DatabaseOperation::Inspect => ("--preflight-database", Duration::from_secs(30)),
        DatabaseOperation::Rehearse => ("--rehearse-database", Duration::from_mins(30)),
    };
    let environment: Vec<_> = server
        .environment
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let output = crate::platform::process::exchange_with_environment(
        candidate,
        &["--server-config".into(), config.into(), flag.into()],
        Vec::new(),
        bound,
        64 * 1024,
        &environment,
    )
    .await?;
    serde_json::from_slice(&output)
        .map_err(|_| AppError::shared("candidate database preflight returned an invalid report"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn native_deployment_preflight_passes_credentials_only_to_the_candidate() {
        let directory = tempfile::tempdir().unwrap();
        let layout = Layout::new(directory.path());
        layout.create().unwrap();
        std::fs::create_dir_all(layout.postgres()).unwrap();
        std::fs::write(
            layout.postgres().join("PG_VERSION"),
            super::super::release::POSTGRES_MAJOR,
        )
        .unwrap();
        for program in super::super::release::Program::SERVICE {
            for executable in program.executables() {
                super::super::tests::script(
                    &layout.programs().join(program.directory()).join(executable),
                    "exit 0",
                );
            }
        }
        std::fs::write(directory.path().join(crate::SETTINGS),
            "MASH_RUNTIME=native\nMASH_BIND_ADDRESS=127.0.0.1\nMASH_PORT=8787\nMASH_POSTGRES_PORT=15432\nMASH_QDRANT_PORT=16333\nMASH_QDRANT_GRPC_PORT=16334\nMASH_POSTGRES_PASSWORD=synthetic-password\nMASH_ANALYTICS_POSTGRES_PASSWORD=synthetic-reader\nMASH_QDRANT_KEY=synthetic-search\nMASH_NODE_TOKEN=synthetic-node\n").unwrap();
        let installed_config = "version = 1\ninsights_url_env = 'MASH_INSIGHTS_URL'\n";
        std::fs::write(layout.server_config(), installed_config).unwrap();
        let candidate = directory.path().join("candidate");
        super::super::tests::script(
            &candidate,
            r#"[ "$1" = --server-config ] || exit 1
[ "$3" = --preflight-database ] || exit 1
grep -q '^insights_reports_dir = ' "$2" || exit 1
if grep -q '^insights_url_env = ' "$2"; then exit 1; fi
[ "$MASH_DATABASE_URL" = 'postgresql://mash:synthetic-password@127.0.0.1:15432/mash?sslmode=disable' ] || exit 1
printf '{"installed_schema":56,"candidate_schema":56,"pending_migrations":[]}'"#,
        );
        assert_eq!(
            check(directory.path(), &candidate)
                .await
                .unwrap()
                .installed_schema,
            Some(56)
        );
        assert_eq!(
            std::fs::read_to_string(layout.server_config()).unwrap(),
            installed_config
        );
        super::super::tests::script(
            &candidate,
            "printf '{\"unexpected\":\"not a preflight report\"}'",
        );
        assert!(check(directory.path(), &candidate).await.is_err());
        super::super::tests::script(&candidate, "exit 7");
        assert!(check(directory.path(), &candidate).await.is_err());
        std::fs::write(layout.root.join("upgrade.json"), "{}").unwrap();
        assert!(
            check(directory.path(), &candidate)
                .await
                .unwrap_err()
                .error
                .message
                .contains("unfinished PostgreSQL upgrade")
        );
        std::fs::remove_file(layout.root.join("upgrade.json")).unwrap();
        std::fs::write(layout.postgres().join("PG_VERSION"), "1").unwrap();
        assert!(
            check(directory.path(), &candidate)
                .await
                .unwrap_err()
                .error
                .message
                .contains("cannot read it in place")
        );
        std::fs::write(
            layout.postgres().join("PG_VERSION"),
            super::super::release::POSTGRES_MAJOR,
        )
        .unwrap();
        std::fs::remove_dir_all(layout.programs()).unwrap();
        assert!(
            check(directory.path(), &candidate)
                .await
                .unwrap_err()
                .error
                .message
                .contains("pinned service dependencies")
        );
    }
}
