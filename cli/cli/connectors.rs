use crate::core::connector_control::ConnectorAction;
use std::path::PathBuf;

#[derive(Debug, Clone, clap::Subcommand)]
pub(super) enum Command {
    /// Read history from this configured connector again.
    Enable { id: String },
    /// Stop reading this connector and retain its indexed history.
    Disable { id: String },
    /// Replace this connector's watched process and clear its crash limit.
    Restart { id: String },
    /// Install a signed connector package with its independently obtained publisher key.
    Install {
        package: PathBuf,
        #[arg(long)]
        key: PathBuf,
        /// Absolute source folder for a custom connector. Shipped readers use configured folders.
        #[arg(long)]
        root: Vec<PathBuf>,
    },
    /// Install a newer signed revision from the connector's pinned publisher.
    Update { id: String, package: PathBuf },
}

impl Command {
    pub(super) async fn run(
        self,
        paths: crate::core::Paths,
    ) -> Result<super::Response, crate::AppError> {
        let (id, action) = match self {
            Self::Enable { id } => (id, ConnectorAction::Enable),
            Self::Disable { id } => (id, ConnectorAction::Disable),
            Self::Restart { id } => (id, ConnectorAction::Restart),
            Self::Install { package, key, root } => {
                return crate::core::connector_control::install(paths, package, key, root)
                    .await
                    .map(super::Response::ConnectorPackage);
            }
            Self::Update { id, package } => {
                return crate::core::connector_control::update(paths, id, package)
                    .await
                    .map(super::Response::ConnectorPackage);
            }
        };
        let control =
            crate::core::connector_control::change(paths, id.clone(), action, None).await?;
        Ok(super::Response::Connector { id, control })
    }
}
