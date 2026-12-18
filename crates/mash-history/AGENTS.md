# PostgreSQL history

Read the root guide first. Follow the [service](../mash-server/AGENTS.md) and [search](../mash-search/AGENTS.md) guides for changes that cross those boundaries.

- Use SQLx with its PostgreSQL driver on Tokio for canonical storage, pooling
  and migrations. Retire sqlc generation for canonical queries. Keep Rusqlite
  for read-only native agent databases and the local usage log. SQLite history
  migration is a one-off operator tool outside the core product and its
  dependency graph.

- PostgreSQL is the canonical history store for every configured group and
  machine. Scope primary keys and foreign keys accordingly. Search certification
  must match committed history and search recipes, and the index must remain
  replayable through `mash-server --replay-views`.
- The history database is PostgreSQL from its official builds, with no
  database image of our own. The contrib modules those builds ship (and the
  native service's pinned builds include) may be used. Any other extension is a cost-benefit decision for James: its packaging
  and upkeep on every platform Mash runs on (the native service's pinned,
  verified downloads on macOS and Linux, the containers on Windows, each new
  PostgreSQL major) against what it measurably buys; propose one with that
  measurement, never add one silently. Releases through 0.4 kept message
  analytics in a TimescaleDB hypertable; 0.5 made a clean break, because that
  upkeep outweighed about 12% of analytics speed. Its schema is created in
  one step, schema 23 (`crates/mash-history/migrations/`), which is the first
  supported baseline: a database that records an earlier schema is refused
  untouched (`crates/mash-history/src/history/supported.rs`), the Compose stack
  mounts new volumes (`history`, `search`) and leaves the earlier ones alone,
  and history comes back by indexing again or through export and import. Do
  not add code that reads or converts a pre-23 database.
- Model agent history directly as chats, messages, turns, and branch ancestry.
  Turns are derived on the service after every canonical write, never uploaded
  as client-owned canonical records.
  Keep message identity independent of display order and use stable message IDs
  for branch ancestry. Do not introduce a generic object model, external content
  connectors or connector ingress. Slack, Obsidian, and other
  non-agent content are outside the product boundary.

- A project is a repository address in one spelling
  (`mash_model::project::address`) or a folder on one machine. Resolve
  membership at read through the group's `project_aliases`; never store a
  project on a chat or a record. Mash adds an alias by itself only for a
  rename (one folder, a new address that kept the name or owner); every other
  link, and every move of records (previewed, then confirmed against the
  preview's revision), is the person's, through the `projects` MCP tool or
  the dashboard's project screens.
  A chat's project is its address, else its main checkout's or its own
  folder; a project filter on search is resolved by the service into what
  chats recorded, so the search index never carries a project.

- Use SQLx PostgreSQL migrations with monotonic versions and migration locking.
  Reject newer and unsupported schemas untouched. Keep released definitions
  immutable. One-off SQLite migration tooling must explicitly validate the
  inventoried source versions and decode their canonical format. Keep that
  tooling and its packed-text decoder outside the shipped product.
  Coordinate with stale writers and test interrupted upgrades, identity/history
  preservation and newer-schema rejection. Keep portable export/import and
  recoverable source files throughout the database cutover.
