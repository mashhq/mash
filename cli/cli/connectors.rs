use crate::core::connector_control::ConnectorAction;

#[derive(Debug, Clone, clap::Subcommand)]
pub(super) enum Command {
    /// Read history from this configured connector again.
    Enable { id: String },
    /// Stop reading this connector and retain its indexed history.
    Disable { id: String },
    /// Replace this connector's watched process and clear its crash limit.
    Restart { id: String },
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
        };
        let control =
            crate::core::connector_control::change(paths, id.clone(), action, None).await?;
        Ok(super::Response::Connector { id, control })
    }
}
