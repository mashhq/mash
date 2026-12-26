//! `mash dash`: serve the dashboard, or set up its remote access.
use super::{AppError, Command, DashCommand, Paths};

/// Serve the dashboard, or set up its remote access.
pub(super) fn dash(
    runtime: &tokio::runtime::Runtime,
    paths: Paths,
    command: Command,
) -> Result<(), AppError> {
    match command {
        Command::Dash {
            command:
                Some(DashCommand::Remote {
                    port,
                    public,
                    code,
                    qr,
                    remove,
                }),
            ..
        } => runtime.block_on(crate::remote::run(
            paths,
            crate::remote::Options { port, public },
            remote_action(code, qr, remove),
        )),
        Command::Dash {
            command: None,
            listen,
            allow_host,
            access_token_env,
            services_config,
        } => runtime.block_on(crate::dash::run(
            paths.clone(),
            crate::dash::Reach {
                listen,
                hosts: allow_host,
                access_token_env,
            },
            services_config,
            std::sync::Arc::new(crate::mcp::console::Console::new(paths)),
        )),
        _ => Err(AppError::internal("not a dashboard command")),
    }
}

fn remote_action(code: bool, qr: bool, remove: bool) -> crate::remote::Action {
    use crate::remote::Action as RemoteAction;
    if remove {
        RemoteAction::Remove
    } else if code {
        RemoteAction::Code
    } else if qr {
        RemoteAction::Qr
    } else {
        RemoteAction::Setup
    }
}

#[cfg(test)]
mod tests {
    use super::super::Cli;
    use clap::Parser;

    #[test]
    fn dashboard_accepts_local_services_and_refuses_fleet_options() {
        assert!(Cli::try_parse_from(["mash", "dash", "--services-config", "local.toml"]).is_ok());
        assert!(Cli::try_parse_from(["mash", "dash", "remote", "--port", "8790"]).is_ok());
        for flag in ["--fleet-config", "--fleet-node"] {
            assert!(Cli::try_parse_from(["mash", "dash", flag, "value"]).is_err());
        }
    }
}
