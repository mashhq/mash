//! `mash services …`: start and stop the Mash service on this computer.
use clap::Subcommand;

#[derive(Debug, Clone, Subcommand)]
pub(super) enum ServicesCommand {
    /// Run the Mash service on this computer, without containers or with Docker or Podman.
    #[command(long_about = concat!(
        "Run the Mash service on this computer.\n\n",
        "The service is the Mash server, PostgreSQL for your history and Qdrant for search. ",
        "On Linux and Apple-silicon macOS a new service runs them as ordinary programs of your ",
        "user, with no container runtime: the first run downloads pinned, verified builds of ",
        "PostgreSQL and Qdrant (about 140 MB on Linux and 120 MB on macOS; about 370 MB on Linux ",
        "and 340 MB on macOS on disk) into ~/.mash/service, ",
        "keeps the history under ~/.mash/service/native/data, and starts the service at login ",
        "where your user has a service manager. On Windows --runtime wsl is experimental and ",
        "uses the native Linux service in the WSL 2 distribution named by MASH_WSL_DISTRO. ",
        "Install the matching Linux Mash release in that distribution first. ",
        "By default on Windows, or with --runtime docker or podman, ",
        "it runs as containers: the first run writes their Compose ",
        "files, downloads this release's images (about 0.6 GB) and needs Docker or Podman with ",
        "Compose. Intel Macs are not supported: on macOS Mash needs Apple silicon. Either way the first run writes freshly generated credentials to ",
        "~/.mash/service and starts the service on 127.0.0.1:8787; this machine's token is ",
        "saved in ~/.mash/node.env, so `mash init` can connect without asking for it. ",
        "Run it again to start a stopped service, or after upgrading Mash to move the service to ",
        "the new release: credentials, settings and history are kept, and it never deletes data. ",
        "On a new computer `mash init` does this by itself before it indexes. ",
        "A computer that uses a service running elsewhere does not need this command.",
    ))]
    Start {
        /// What runs the service. A service keeps the runtime it was set up
        /// with: history moves to another only through `mash export` and
        /// `mash import`. `auto` is that runtime, or for a new service
        /// `native` on Linux and Apple-silicon macOS and containers on Windows.
        #[arg(long, value_enum, default_value_t, value_name = "RUNTIME")]
        runtime: mash_app::core::host::Choice,
    },
    /// Stop the Mash service that `mash services start` runs; its history and settings are kept.
    Stop,
}
