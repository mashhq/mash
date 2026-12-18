# Configuration boundaries

Node and server configuration use strict TOML. Unknown fields and unsupported
formats are errors. The [user configuration guide](../configuration.md) owns
working examples and the [Compose guide](../../deployment/compose/README.md)
owns service provisioning.

## Node configuration

The node file selects native provider roots, age limits, machine service
connection, privacy policy, attachments, query defaults and optional inference
or assistant settings. Provider roots are absolute paths to native history.

`[server]` supplies the service URL, group ID, node ID and token environment
variable. Clients need that service for history reads and writes. Their durable
ingestion state is bound to the endpoint and machine identity.

`[index]` selects `since_days` or `all_history`. One-off indexing flags
can override the age selection. `[views.query]` selects intent, result shape
and query policy. Changes to query defaults take effect without rebuilding
canonical history.

## Service configuration

The server file selects its listen address, canonical database URL environment
variable, separate analytical reader URL environment variable, state directory,
Qdrant endpoints and credentials, admitted machines and views settings.

Only the service receives PostgreSQL and Qdrant credentials. Its state directory
retains administration and runtime coordination data alongside the persistent
database volumes. PostgreSQL stores canonical history and receipts.

`insights_reports_dir` optionally names an absolute existing saved-report root
on the server's filesystem. It is independent of `insights_url_env` and remains
configured when the Python runtime is off. There is no default derived from
`data_dir`: silently choosing an empty directory would lose access to paid
friction scores and saved writeups. Configuration validation never creates,
moves or changes ownership of this directory.

Native service configuration uses `native/data/insights/reports` in the existing
service directory, exactly the root passed to the installed runtime. Compose
uses `/var/lib/mash-insights/reports` on its existing named `insights` volume.
See the [Compose ownership handoff](../../deployment/compose/README.md#preserve-saved-reports-during-an-upgrade)
before upgrading containers. A custom `[analytics].executable` may use a
different local reports directory, and a remote runtime has its own filesystem.
Neither can be inferred or imported automatically: the operator must inventory
and back up the actual root, arrange an explicit copy/import to the service's
chosen root while both writers are stopped, preserve group directories and
private modes, and configure that absolute root. Until that is done, those
reports and paid scores are not migrated.

`[views.build]` defines the persisted search recipe. Conflicting startup
settings require explicit activation. `[views.query.vector_search]` and
per-group overrides control retrieval from existing dense views.
`qdrant_memory` selects supported memory placement.
`[diagnostics] explain_analytics_over_ms` (off unless set, 100 to 120000)
has PostgreSQL log the plan of each slower analytical query: the server sets
`session_preload_libraries=auto_explain` and the module's settings on the
`mash_analytics_reader` role in its own database at startup, and removes them
when the setting goes; see "Statement statistics and plans" in
`postgres-service.md`.

## Models and query policy

Install models explicitly with `mash models install`. Dense view generation
needs assets on the service host. Semantic query embedding and the default
reranker need compatible assets on the client.

The same typed inference contracts support configured remote workers. Workers
receive bounded prepared text or query evidence and return validated outputs.
They receive no database credentials.

For ranking weights, retrieval overrides and diagnostics, see
[tuning semantic ranking](search-reference.md#tune-semantic-ranking).
