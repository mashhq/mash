# Service packaging and deployment

Read the root guide first. This guide applies to deployment and release tooling. For the native process owner, see [mash-host's guide](../crates/mash-host/AGENTS.md).

mash is a Rust CLI with JSON output and stdio MCP server for agent histories.
The architecture uses one authenticated Mash service, a PostgreSQL history
database and a derived Qdrant search index. A shared service on a server runs
all three through `deployment/compose`, with persistent disk volumes and
explicit resource limits; the service on the computer you work at runs them
natively on Linux and Apple-silicon macOS and through the same Compose files
on Windows; Intel macOS is not supported. A release publishes that stack as a service bundle
(`tools/service-bundle.sh`, the asset `mash-service.tar.gz`) with the two Mash
images on `ghcr.io/mashhq`; the bundle's `install.sh` generates credentials
once, keeps them and every data volume on an upgrade, and never deletes data.
Building the images from a checkout uses `compose.build.yaml`. It binds Mash to loopback for one machine or to an explicitly
configured private address for multiple clients. Track remaining migration
work in `docs/internal/postgres-service.md` and `mash-4cph`.

- Install service dependencies through the explicit Compose workflow: `mash
  start` on the person's own computer, or `deployment/compose` on a server.
  Nothing else downloads or starts the service's containers. Qdrant image
  versions are pinned, and PostgreSQL and Qdrant stay on the internal storage
  network. Qdrant remains the service-owned search engine; Mash installs no
  standalone Qdrant.
  A complete loopback installation works without external networking after
  its dependencies and selected models are installed.

## Deployment

Deploy at an explicitly requested release or agreed stable-batch milestone, following
`.agents/skills/mash-deployment/SKILL.md` (linked under `.claude/skills` and
`.codex/skills`). A commit or push alone is not a deployment request. Batch small
validated changes; do not deploy ordinary implementation commits automatically.

Before a release build, run `bash tools/fleet.sh preflight TARGET...` or use
`deploy`, which includes that same preflight. It checks configured service
lifecycle, release records, authentication, install access and required APIs
before compiling or installing anything. All targets must declare read-only
`mash_deploy_preflight` commands; the legacy API installer uses
`check-dev-api.sh --deployment` for identity and write access, plus an explicit
check that its configured service manager agrees with the chosen installer.
The canonical runners select and synchronize the locked controller environment;
do not depend on a caller remembering `UV_PROJECT_ENVIRONMENT`.

Build once per platform and reuse the validated artifact for nodes on that platform.
Ordinary binary deployment must not run `index` automatically. Inspect
`status` for the configured service and pending uploads after installing. Refresh
only when the configured artifacts, source interpretation or publication target
need repair; do not skip required provider/privacy/schema migrations. A query-model
availability failure needs explicit model setup, rather than repeated indexing.
Keep background synchronization or explicit ingestion separate from redeployment.
See [docs/redeployment.md](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/redeployment.md) for readiness checks, measured costs and pending delta work.

Run deployment and refresh directly with `bash tools/fleet.sh`, explicit targets
and the private Ansible inventory. The `mash-fleet` crate provides the fleet CLI
and RMCP readiness/refresh probe; it must not duplicate indexing or schema logic. Keep
deploy and refresh separate and raw command logs private. See deployment/README.md.

`deploy` installs the binaries CI built for the commit when it kept them and
compiles otherwise; `deploy --release vX.Y.Z` installs a release's assets. Cut
a release with `bash tools/release.sh VERSION` (cargo-release; `--dry-run`
rehearses it). See "Deploying built artifacts" in deployment/README.md and
"Deploying and releasing" in docs/internal/development.md.
