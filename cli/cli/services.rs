//! `mash services …`: start and stop the Mash service on this computer.
use clap::Subcommand;

#[derive(Debug, Clone, Subcommand)]
pub(super) enum ServicesCommand {
    /// Run the Mash service on this computer with Docker or Podman.
    #[command(long_about = concat!(
        "Run the Mash service on this computer with Docker or Podman.\n\n",
        "The service is four containers: the Mash server, PostgreSQL with TimescaleDB for your ",
        "history, Qdrant for search, and the Insights runtime. The first run writes their Compose ",
        "files and freshly generated credentials to ~/.mash/service, downloads this release's images ",
        "(about 0.6 GB) and starts them on 127.0.0.1:8787; this machine's token is saved in ",
        "~/.mash/node.env, so `mash init` can connect without asking for it. ",
        "Run it again to start a stopped service, or after upgrading Mash to move the service to ",
        "the new release: credentials, settings and history are kept. ",
        "It needs Docker or Podman with Compose, and never deletes data. ",
        "On a new computer `mash init` does this by itself before it indexes. ",
        "A computer that uses a service running elsewhere does not need this command.",
    ))]
    Start,
    /// Stop the Mash service that `mash services start` runs; its history and settings are kept.
    Stop,
}
