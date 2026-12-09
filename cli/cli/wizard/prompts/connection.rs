//! Which Mash service this computer uses: the one on this computer, started
//! when it is not running, or one running elsewhere whose connection the
//! reader enters.
use super::{Choice, Failure, config, text};
use inquire::Select;

/// The connection for a computer that has none configured, and whether it is
/// the service on this computer, which setup then makes sure is running.
/// Whether to install the Mash Insights runtime now.
pub(in crate::cli::wizard) fn insights() -> bool {
    inquire::Confirm::new("Install the Mash Insights runtime now?")
        .with_default(false)
        .with_help_message(&format!(
            "Themes, clusters, the project timeline and chart export need it; everything else works without it. It downloads {} and takes {} on disk. `mash insights install` installs it later.",
            crate::core::stack::sizes::INSIGHTS_DOWNLOAD,
            crate::core::stack::sizes::INSIGHTS_DISK
        ))
        .prompt()
        .unwrap_or(false)
}

pub(super) fn choose() -> Result<(config::SharedConfig, bool), Failure> {
    let local = crate::core::stack::Host::system()
        .ok()
        .and_then(|host| crate::core::stack::local_connection(&host));
    if let Some(local) = local {
        eprintln!(
            "Using the Mash service set up on this computer ({}).",
            local.api_url
        );
        return Ok((local, true));
    }
    match Select::new(
        "Where does your Mash service run?",
        vec![Choice::StartHere, Choice::Elsewhere, Choice::Cancel],
    )
    .prompt()?
    {
        Choice::StartHere => Ok((crate::core::stack::default_connection(), true)),
        Choice::Elsewhere => Ok((service(None)?, false)),
        _ => Err(Failure::Cancelled),
    }
}

pub(super) fn service(
    existing: Option<&config::SharedConfig>,
) -> Result<config::SharedConfig, Failure> {
    eprintln!(
        "Use the connection settings from your Mash installation. A service on this computer uses http://127.0.0.1:8787."
    );
    let api_url = text(
        "Mash service address",
        existing
            .as_ref()
            .map_or("http://127.0.0.1:8787", |s| s.api_url.as_str()),
    )?;
    let group_id = text(
        "Group ID",
        existing
            .as_ref()
            .map_or("personal", |s| s.group_id.as_str()),
    )?;
    let node_id = text(
        "Unique ID for this computer",
        existing.as_ref().map_or("desktop", |s| s.node_id.as_str()),
    )?;
    eprintln!(
        "Keep the token in an environment variable available to Mash and your agent clients. Enter its NAME below, not the token itself; setup never stores tokens in TOML."
    );
    let token_env = text(
        "Token environment variable name",
        existing
            .as_ref()
            .map_or("MASH_NODE_TOKEN", |s| s.token_env.as_str()),
    )?;
    Ok(config::SharedConfig {
        api_url,
        group_id,
        node_id,
        token_env,
        publication_redaction: crate::redaction::Policy::default(),
    })
}
