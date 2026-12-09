//! `mash services …`: start and stop the Mash service on this computer, and
//! `mash insights …`: install and remove that service's Insights runtime.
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
        "where your user has a service manager. On Windows, or with --runtime docker or podman, ",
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
        runtime: mash_app::core::stack::Choice,
    },
    /// Stop the Mash service that `mash services start` runs; its history and settings are kept.
    Stop,
}

#[derive(Debug, Clone, Subcommand)]
pub(super) enum InsightsCommand {
    /// Install the Mash Insights runtime into the Mash service on this computer.
    #[command(long_about = concat!(
        "Install the Mash Insights runtime into the Mash service on this computer.\n\n",
        "Themes, clusters, the project timeline and chart export need the runtime; everything ",
        "else works without it. For a service that runs without containers, this downloads ",
        "Mash's own pinned, verified copy of `uv`, has it install Python 3.12 and the locked ",
        "analysis libraries (about 230 MB on Linux and 170 MB on macOS to download, about 0.7 GB on Linux and 0.5 GB on macOS ",
        "on disk) under ~/.mash/service, and restarts the service so ",
        "it runs the runtime, on loopback behind a token only the Mash server holds. It never ",
        "uses or changes a Python or `uv` of your own. Run it again to repair the runtime; ",
        "after upgrading Mash, `mash services start` rebuilds it for the new release with the ",
        "rest of the service. For a service in containers, this turns on the runtime's ",
        "container in the service's settings and starts it if the service is running; ",
        "Docker or Podman downloads its image. Nothing else installs ",
        "it: not `mash init --yes`, not the dashboard.",
    ))]
    Install,
    /// Remove the Mash Insights runtime that `mash insights install` installed, or turn off its container; saved reports are kept.
    Uninstall,
}
