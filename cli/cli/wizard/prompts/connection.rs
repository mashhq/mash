//! Which Mash service this computer uses: the one `mash services start` runs here, one
//! started now, or one running elsewhere whose connection the reader enters.
use super::{Choice, Failure, config, text};
use inquire::Select;

/// The connection for a computer that has none configured, and whether the
/// reader asked for the service to be started here first.
pub(super) fn choose() -> Result<(config::SharedConfig, bool), Failure> {
    let local = crate::core::stack::Host::system()
        .ok()
        .and_then(|host| crate::core::stack::local_connection(&host));
    if let Some(local) = local {
        eprintln!(
            "Using the Mash service `mash services start` runs on this computer ({}).",
            local.api_url
        );
        return Ok((local, false));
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
